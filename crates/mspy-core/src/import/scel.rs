use super::*;
use codec::{part, u16_at, utf16};
pub(super) const MAGIC: [u8; 4] = [0x40, 0x15, 0, 0];

struct Cursor<'a>(&'a [u8]);
impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (s, rest) = self.0.split_at_checked(n).ok_or_else(bad)?;
        self.0 = rest;
        Ok(s)
    }
    fn number(&mut self) -> Result<usize> {
        Ok(usize::from(u16_at(self.take(2)?, 0)?))
    }
    fn text(&mut self) -> Result<String> {
        let len = self.number()?;
        check(len > 0)?;
        let s = utf16(self.take(len)?, false)?;
        check(!s.contains('\0'))?;
        Ok(s)
    }
}

pub(super) fn parse(b: &[u8], batch: &mut Batch) -> Result<()> {
    if !batch.is_pack() {
        return Err(invalid("搜狗细胞词库仅可导入词库"));
    }
    check(b.starts_with(&MAGIC))?;
    // Only the classic 0x2628 layout is supported. Some exporters omit
    // the optional DCS signature and variant number.
    let signature = part(b, 4, 4)?;
    if (signature != b"DCS\x01" && signature != [0; 4]) || codec::u32_at(b, 8)? > 1 {
        return Err(unsupported("暂不支持此搜狗词库版本"));
    }
    let mut py = Cursor(part(b, 0x1540, 0x2628 - 0x1540)?);
    let mut dict = HashMap::new();
    // The table starts with a four-byte descriptor, not a syllable pair.
    py.take(4)?;
    while !py.0.is_empty() {
        if py.0.iter().all(|x| *x == 0) {
            break;
        }
        let index = py.number()?;
        let s = py.text()?;
        check(s.len() <= 16 && dict.insert(index, s).is_none())?;
    }
    check(!dict.is_empty())?;
    let mut groups = Cursor(b.get(0x2628..).ok_or_else(bad)?);
    while !groups.0.is_empty() {
        if groups.0.iter().all(|x| *x == 0) {
            break;
        }
        let count = groups.number()?;
        let size = groups.number()?;
        check(count > 0 && size > 0 && size.is_multiple_of(2))?;
        let mut ids = Cursor(groups.take(size)?);
        let mut syllables = Vec::new();
        while !ids.0.is_empty() {
            let id = ids.number()?;
            syllables.push(dict.get(&id).ok_or_else(bad)?.as_str());
        }
        let code = syllables.join(" ");
        for _ in 0..count {
            batch.count()?;
            let word = groups.text()?;
            let ext = groups.number()?;
            let payload = groups.take(ext)?;
            let weight = if ext >= 2 {
                Some(u32::from(u16_at(payload, 0)?))
            } else {
                None
            };
            batch.word(&word, Some(&code), weight);
        }
    }
    Ok(())
}
