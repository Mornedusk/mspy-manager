use super::*;

pub(crate) fn validate(b: &[u8]) -> Result<()> {
    check(u32_at(b, 0)? == 0x8088aa55 && u32_at(b, 4)? == FORMAT && u32_at(b, 8)? == COMPLETE)?;
    let n = u32_at(b, 12)? as usize;
    check(n <= 8192 && total(0x1400, n, 60, false)? == b.len())?;
    let mut bitmap = [0u8; 4096];
    for i in 0..n {
        let row = part(b, 0x1400 + i * 60, 60)?;
        let len = usize::from(u16_at(row, 0)?);
        check((1..=12).contains(&len))?;
        utf16(part(row, 12, 2 * len)?, false)?;
        if len == 1 {
            let c = u16_at(row, 12)?;
            if (0x4e00..=0x9fa5).contains(&c) {
                let j = usize::from(c - 0x4e00);
                *bitmap.get_mut(j >> 3).ok_or_else(bad)? |= 1 << (j & 7);
            }
        }
    }
    check(part(b, 1024, 4096)? == bitmap)
}
pub(crate) fn clear(b: &[u8]) -> Result<Bytes> {
    validate(b)?;
    let mut out = vec![0; 0x1400];
    put(&mut out, 0, part(b, 0, 1024)?)?;
    set(&mut out, 12, 0)?;
    Ok(out.into())
}
