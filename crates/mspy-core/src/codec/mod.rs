use crate::*;
pub(crate) mod deleted;
pub(crate) mod ih;
pub(crate) mod pinned;
pub(crate) mod udl;
pub(crate) mod udp;

const FORMAT: u32 = 0x00600002;
const COMPLETE: u32 = 0xaa55aa55;
pub(crate) const LIMIT: usize = 1_000_000;

pub(crate) fn bad() -> Error {
    Error::new(ErrorKind::BadFormat, "文件格式、长度或索引无效")
}
pub(crate) fn check(ok: bool) -> Result<()> {
    if ok { Ok(()) } else { Err(bad()) }
}
pub(crate) fn part(b: &[u8], p: usize, len: usize) -> Result<&[u8]> {
    b.get(p..p.checked_add(len).ok_or_else(bad)?)
        .ok_or_else(bad)
}
pub(crate) fn array<const N: usize>(b: &[u8], p: usize) -> Result<[u8; N]> {
    part(b, p, N)?.try_into().map_err(|_| bad())
}
fn byte(b: &[u8], p: usize) -> Result<u8> {
    b.get(p).copied().ok_or_else(bad)
}
pub(crate) fn u16_at(b: &[u8], p: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(array(b, p)?))
}
pub(crate) fn u32_at(b: &[u8], p: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(array(b, p)?))
}
fn put(b: &mut [u8], p: usize, data: &[u8]) -> Result<()> {
    b.get_mut(p..p.checked_add(data.len()).ok_or_else(bad)?)
        .ok_or_else(bad)?
        .copy_from_slice(data);
    Ok(())
}
fn set(b: &mut [u8], p: usize, n: u32) -> Result<()> {
    put(b, p, &n.to_le_bytes())
}
fn total(base: usize, n: usize, stride: usize, align: bool) -> Result<usize> {
    let size = n.checked_mul(stride).ok_or_else(bad)?;
    let size = if align {
        size.checked_add(1023).ok_or_else(bad)? & !1023
    } else {
        size
    };
    base.checked_add(size).ok_or_else(bad)
}
pub(crate) fn utf16(bytes: &[u8], be: bool) -> Result<String> {
    let (pairs, tail) = bytes.as_chunks::<2>();
    check(tail.is_empty())?;
    let units = pairs
        .iter()
        .map(|&v| {
            if be {
                u16::from_be_bytes(v)
            } else {
                u16::from_le_bytes(v)
            }
        })
        .collect::<Vec<_>>();
    String::from_utf16(&units).map_err(|_| bad())
}
fn timestamp(unix: u64) -> Result<u32> {
    unix.checked_sub(946_684_800)
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(|| invalid("系统时间超出词库时间范围"))
}
pub(crate) fn now() -> Result<u32> {
    timestamp(store::millis()? / 1000)
}

pub(crate) fn capability(slot: Slot, data: Option<&[u8]>) -> Capability {
    let result = match (slot, data) {
        (Slot::Udp, None) | (Slot::Udl, None) => Ok(None),
        (_, None) => Ok(Some("未找到兼容的原始文件，无法创建".to_owned())),
        (Slot::Udp, Some(b)) => udp::decode(b).map(|_| None),
        (Slot::Udl, Some(b)) => udl::decode(b).map(|d| d.reason),
        (Slot::Pinned | Slot::Deleted, Some(b)) => pinned::decode(slot, b).map(|d| d.reason),
        (Slot::History, Some(b)) => ih::validate(b).map(|_| None),
    };
    match result {
        Ok(reason) => Capability {
            readable: true,
            writable: reason.is_none(),
            reason: reason.or_else(|| match slot {
                Slot::Pinned => Some("仅支持取消已有固定项，无法推导新标识符".into()),
                Slot::Deleted => Some("仅支持解除已有屏蔽，无法推导新标识符".into()),
                _ => None,
            }),
        },
        Err(e) => Capability {
            readable: false,
            writable: false,
            reason: Some(e.message),
        },
    }
}
