use crate::{
    codec::{self, ih, pinned, udl, udp},
    *,
};
use std::{
    collections::BTreeMap,
    fs,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

mod edge;
mod workflow;
const UDP: &str = "0000  6d 73 63 68 78 75 64 70 02 00 60 00 01 00 00 00
0010  40 00 00 00 44 00 00 00 76 00 00 00 01 00 00 00
0020  80 43 6d 68 00 00 00 00
0040  00 00 00 00 10 00 10 00 20 00 01 06 00 00 00 00
0050  00 00 00 30 7a 00 74 00 65 00 73 00 74 00 6d 00
0060  73 00 00 00 ae 5f 6f 8f fc 62 f3 97 4b 6d d5 8b
0070  ed 77 ed 8b 00 00";
const UDL: &str = "0000  55 aa 88 81 02 00 60 00 55 aa 55 aa 00 00 00 00
0010  00 00 00 00 00 00 00 30";
const ONE: &str = "000c  01 00 00 00
058c  01 00 00 00
2400  00 00 00 30 63 73 00 00 00 04 02 5a 4b 6d d5 8b
2410  1a 00 2c 01";
const PIN: &str = "0000  50 49 4e 20 02 00 00 00 06 00 00 00 00 00 00 00
0010  86 0f 08 00 00 00 00 00 00 00 00 30 00 00 00 00
0020  55 aa 55 aa";
const DEL: &str = "0000  44 45 4c 20";

fn fixture(len: usize, runs: &[&str]) -> Vec<u8> {
    let mut bytes = vec![0; len];
    for run in runs {
        for line in run.lines() {
            let mut data = line.split_ascii_whitespace();
            let offset = usize::from_str_radix(data.next().unwrap(), 16).unwrap();
            for (i, h) in data.enumerate() {
                bytes[offset + i] = u8::from_str_radix(h, 16).unwrap()
            }
        }
    }
    bytes
}
fn udp_bytes() -> Vec<u8> {
    fixture(118, &[UDP])
}
fn one() -> Vec<u8> {
    fixture(10240, &[UDL, ONE])
}
fn phrase(code: &str, text: &str, rank: u16) -> Phrase {
    Phrase {
        code: code.into(),
        text: text.into(),
        rank,
    }
}
fn set(bytes: &mut [u8], at: usize, n: u32) {
    bytes[at..at + 4].copy_from_slice(&n.to_le_bytes())
}
fn history() -> Vec<u8> {
    let mut b = vec![0; 0x1400 + 60];
    set(&mut b, 0, 0x8088aa55);
    set(&mut b, 4, 0x00600002);
    set(&mut b, 8, 0xaa55aa55);
    set(&mut b, 12, 1);
    b[1024] = 1;
    b[0x1400] = 1;
    b[0x140d] = 0x4e;
    b
}
#[test]
fn udp_native_and_authored_match() {
    let bytes = udp_bytes();
    let table = udp::decode(&bytes).unwrap();
    let p = phrase("ztestms", "微软拼音测试短语", 1);
    assert_eq!(table.rows[0].value, p);
    assert_eq!(&*table.encode(None).unwrap().unwrap(), bytes);
    let mut new = udp::Table::default();
    assert!(new.encode(None).unwrap().is_none());
    new.rows
        .push(udp::create(RowId(1), p, None, 0x30000000).unwrap());
    assert_eq!(&*new.encode(Some(0x686d4380)).unwrap().unwrap(), bytes);
}
#[test]
fn empty_udl_native_and_authored_match() {
    let b = fixture(9216, &[UDL]);
    let table = udl::decode(&b).unwrap();
    assert!(table.rows.is_empty());
    assert_eq!(&*table.encode(None).unwrap(), b);
    assert_eq!(&*udl::Table::default().encode(Some(0x30000000)).unwrap(), b);
}
#[test]
fn populated_udl_exact_ids_and_bucket() {
    let b = one();
    let table = udl::decode(&b).unwrap();
    let r = &table.rows[0];
    assert_eq!(r.key.text, "测试");
    assert_eq!(r.key.ids, [26, 300]);
    assert_eq!(r.bucket, 99);
    assert_eq!(&*table.encode(None).unwrap(), b);
    assert!(udl::SYLLABLES.is_sorted());
    for (i, s) in udl::SYLLABLES.iter().enumerate() {
        assert_eq!(udl::syllable_id(s).unwrap() as usize, i)
    }
}
#[test]
fn pin_native_round_trip() {
    let b = fixture(1024, &[PIN]);
    let t = pinned::decode(Slot::Pinned, &b).unwrap();
    assert!(t.rows.is_empty());
    assert_eq!(&*t.encode(|_| true, None).unwrap(), b);
}
#[test]
fn del_native_round_trip() {
    let b = fixture(1024, &[PIN, DEL]);
    let t = pinned::decode(Slot::Deleted, &b).unwrap();
    assert!(t.rows.is_empty());
    assert_eq!(&*t.encode(|_| true, None).unwrap(), b);
}
#[test]
fn truncation_all_formats() {
    for (slot, b) in [
        (Slot::Udp, udp_bytes()),
        (Slot::Udl, one()),
        (Slot::Pinned, fixture(1024, &[PIN])),
        (Slot::Deleted, fixture(1024, &[PIN, DEL])),
        (Slot::History, history()),
    ] {
        for n in 0..b.len() {
            assert!(!codec::capability(slot, Some(&b[..n])).writable)
        }
    }
}
#[test]
fn malformed_udp() {
    for (at, value) in [
        (8, 1),
        (16, 63),
        (20, 0),
        (24, u32::MAX),
        (28, u32::MAX),
        (28, 0),
        (64, 2),
    ] {
        let mut b = udp_bytes();
        set(&mut b, at, value);
        assert!(udp::decode(&b).is_err());
    }
    for (at, value) in [
        (68, 15),
        (70, 17),
        (72, 31),
        (72, 60),
        (101, 0xd8),
        (116, 1),
        (99, 1),
    ] {
        let mut b = udp_bytes();
        b[at] = value;
        assert!(udp::decode(&b).is_err());
    }
    let mut table = udp::decode(&udp_bytes()).unwrap();
    table.rows.push(table.rows[0].clone());
    let mut b = table.encode(None).unwrap().unwrap().to_vec();
    set(&mut b, 68, 0);
    assert!(udp::decode(&b).is_err());
}
#[test]
fn authored_udp_rules() {
    for code in ["", "uv", "v", "az1", "汉", "a b", &"z".repeat(65)] {
        assert!(udp::normalize(phrase(code, "好", 1)).is_err())
    }
    for rank in [0, 10, 256] {
        assert!(udp::normalize(phrase("a", "好", rank)).is_err())
    }
    assert_eq!(
        udp::normalize(phrase("  AbZ ", "  ", 1)).unwrap().code,
        "abz"
    );
    assert!(udp::normalize(phrase("a", "", 1)).is_err());
    assert!(udp::normalize(phrase("a", "x\0y", 1)).is_err());
    assert!(udp::normalize(phrase("a", &"x".repeat(1526), 1)).is_err());
    let p = phrase(&"a".repeat(64), &"😀".repeat(65), 9);
    assert_eq!(udp::create(RowId(1), p.clone(), None, 0).unwrap().value, p);
}
#[test]
fn hidden_double_key_rank_and_metadata_preserved() {
    let mut b = udp_bytes();
    b[12] = 47;
    b[40] = 99;
    b[74] = 231;
    b[77] = 2;
    b[78] = 9;
    b.splice(84..84, [97, 0, 0, 0]);
    b[70] = 20;
    b[72] = 36;
    b[24] = 122;
    let t = udp::decode(&b).unwrap();
    assert!(t.rows[0].preserved());
    assert_eq!(t.rows[0].first.as_deref(), Some("a"));
    assert_eq!(t.rows[0].value.rank, 231);
    assert_eq!(&*t.encode(None).unwrap().unwrap(), b);
}
#[test]
fn invalid_udl() {
    for (at, value) in [
        (4, 0),
        (8, 0),
        (12, 20001),
        (16, 2049),
        (0x58c, 0),
        (0x400, 1),
    ] {
        let mut b = one();
        set(&mut b, at, value);
        assert!(udl::decode(&b).is_err())
    }
    for (at, value) in [
        (0x2404, 0),
        (0x240a, 1),
        (0x240a, 13),
        (0x2410, 413),
        (0x240c, 0xd800),
    ] {
        let mut b = one();
        b[at..at + 2].copy_from_slice(&(value as u16).to_le_bytes());
        assert!(udl::decode(&b).is_err())
    }
}
#[test]
fn unknown_sections_read_only() {
    for pos in [16, 1024 + 4 * 728] {
        let mut b = one();
        set(&mut b, pos, 1);
        let cap = codec::capability(Slot::Udl, Some(&b));
        assert!(cap.readable && !cap.writable && cap.reason.is_some());
        assert!(udl::decode(&b).unwrap().encode(None).is_err());
    }
    let mut b = fixture(1024, &[PIN]);
    b[8] += 1;
    assert!(!codec::capability(Slot::Pinned, Some(&b)).writable);
}
#[test]
fn tombstone_and_tail_preserved() {
    let mut b = one();
    b[0x240b] = 0xaa;
    b[0x243b] = 0xee;
    b[0x3ff] = 0x19;
    b[10239] = 0xfc;
    let t = udl::decode(&b).unwrap();
    assert!(!t.rows[0].active);
    assert_eq!(&*t.encode(None).unwrap(), b);
}
#[test]
fn history_bitmap_and_clear() {
    let mut h = history();
    let empty = ih::clear(&h).unwrap();
    assert_eq!(
        &*empty,
        fixture(5120, &["0000  55 aa 88 80 02 00 60 00 55 aa 55 aa"])
    );
    ih::validate(&empty).unwrap();
    assert!(empty[12..].iter().all(|b| *b == 0));
    h[1024] = 0;
    assert!(ih::clear(&h).is_err());
    h[1024] = 1;
    set(&mut h, 12, 8193);
    assert!(ih::validate(&h).is_err());
}
#[test]
fn folded_initials_and_unused_tail() {
    for (s, expected) in [("fa wang ren", b"hhl\0"), ("na ri wu", b"llh\0")] {
        let w = annotate::annotate("发财日", Some(s), None).unwrap().0;
        let r = udl::Row::new(udl::Key::from_word(&w).unwrap(), 1).unwrap();
        assert_eq!(&r.raw[4..8], expected);
        assert!(r.raw[24..].iter().all(|b| *b == 0));
    }
}
#[test]
fn annotation_override_and_polyphones() {
    for (text, code) in [
        ("重庆市", "chong qing shi"),
        ("银行行长", "yin hang hang zhang"),
        ("音乐", "yin yue"),
        ("成长", "cheng zhang"),
        ("重复", "chong fu"),
        ("角色", "jue se"),
    ] {
        let (w, a) = annotate::annotate(text, None, None).unwrap();
        assert!(!a);
        assert_eq!(w.syllables.join(" "), code);
    }
    for (s, expected) in [
        ("lü", "lv"),
        ("nü", "nv"),
        ("lüe", "lue"),
        ("nve", "nue"),
        ("xve", "xue"),
    ] {
        assert_eq!(annotate::normalize(s).unwrap(), expected)
    }
    assert!(annotate::annotate("行重", None, None).unwrap().1);
    assert!(
        !annotate::annotate("行重", Some("hang chong"), None)
            .unwrap()
            .1
    );
    assert!(annotate::annotate("行😀", Some("hang a"), None).is_err());
    assert!(annotate::annotate("测试", Some("ce invalid"), None).is_err());
}
