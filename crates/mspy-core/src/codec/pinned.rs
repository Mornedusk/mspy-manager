use super::*;

pub(crate) struct Table {
    pub rows: Vec<Candidate>,
    pub reason: Option<String>,
    raw: Vec<u8>,
    stride: usize,
}

pub(crate) fn decode(slot: Slot, b: &[u8]) -> Result<Table> {
    let (magic, stride, tag) = match slot {
        Slot::Pinned => (b"PIN ", 102, 1u64 << 62),
        Slot::Deleted => (b"DEL ", 8, 2u64 << 62),
        _ => return Err(bad()),
    };
    check(b.starts_with(magic) && u32_at(b, 4)? == 2 && u32_at(b, 32)? == COMPLETE)?;
    let count = u32_at(b, 20)? as usize;
    check(count <= LIMIT && total(1024, count, stride, true)? == b.len())?;
    let tuple = [u32_at(b, 8)?, u32_at(b, 12)?, u32_at(b, 16)?];
    let mut reason =
        (tuple != [6, 0, 0x80f86]).then(|| "主词典兼容标识未经验证，无法修改".to_owned());
    let mut rows = Vec::new();
    let mut last = None;
    for i in 0..count {
        let raw = part(b, 1024 + i * stride, stride)?;
        let id = RowId(tag + i as u64 + 1);
        let (key, native, row) = if slot == Slot::Deleted {
            let (native, row) = deleted::parse(raw, id)?;
            (&[][..], native, row)
        } else {
            let native = u64::from_le_bytes(array(raw, 0)?);
            let len = usize::from(byte(raw, 13)?);
            check(len <= 64)?;
            let key = part(raw, 14, len)?;
            let code = if key.is_ascii() && !key.contains(&0) {
                Some(std::str::from_utf8(key).map_err(|_| bad())?.to_owned())
            } else {
                reason = Some("存在未支持的固定项编码，无法修改".into());
                None
            };
            let text = match byte(raw, 12)? {
                0 => format!("MDX {:#010X}", u32_at(raw, 78)?),
                8 | 24..=27 => {
                    let payload = part(raw, 78, 24)?;
                    let units = payload
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .take_while(|u| **u != [0, 0])
                        .count();
                    utf16(part(payload, 0, units * 2)?, false)?
                }
                _ => {
                    reason = Some("包含未知的固定项类型，无法修改".into());
                    format!("ID {native:#018X}")
                }
            };
            (
                key,
                native,
                Candidate {
                    id,
                    slot,
                    text,
                    code,
                    rank: None,
                },
            )
        };
        check(last.is_none_or(|p| p <= (key, native)))?;
        last = Some((key, native));
        rows.push(row)
    }
    Ok(Table {
        rows,
        reason,
        raw: b.to_vec(),
        stride,
    })
}

impl Table {
    pub fn encode(&self, keep: impl Fn(RowId) -> bool, time: Option<u32>) -> Result<Bytes> {
        if let Some(reason) = &self.reason {
            return Err(unsupported(reason));
        }
        let mut out = part(&self.raw, 0, 1024)?.to_vec();
        let mut count = 0;
        for (i, r) in self.rows.iter().enumerate() {
            if keep(r.id) {
                out.extend_from_slice(part(&self.raw, 1024 + i * self.stride, self.stride)?);
                count += 1;
            }
        }
        if count == self.rows.len() {
            out.extend_from_slice(part(&self.raw, out.len(), self.raw.len() - out.len())?);
        } else {
            out.resize(total(1024, count, self.stride, true)?, 0);
        }
        set(&mut out, 20, count as u32)?;
        if let Some(time) = time {
            set(&mut out, 24, time)?;
        }
        Ok(out.into())
    }
}
