use super::*;
use std::collections::HashMap;

pub(crate) const MAGIC: &[u8; 8] = b"mschxudp";
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Row {
    pub id: RowId,
    pub value: Phrase,
    pub hidden: bool,
    pub first: Option<String>,
    raw: Bytes,
}
#[derive(Clone, Default)]
pub(crate) struct Table {
    header: Option<[u8; 64]>,
    pub rows: Vec<Row>,
}
fn terminated(bytes: &[u8]) -> Result<String> {
    let text = utf16(bytes.strip_suffix(&[0, 0]).ok_or_else(bad)?, false)?;
    check(!text.contains('\0'))?;
    Ok(text)
}
fn parse(raw: &[u8], id: RowId) -> Result<Row> {
    let a = usize::from(u16_at(raw, 0)?);
    let k = usize::from(u16_at(raw, 2)?);
    let f = usize::from(u16_at(raw, 4)?);
    check(
        raw.len() <= 0xc00 && a >= 16 && a <= k && k < f && f < raw.len() && (a | k | f) & 1 == 0,
    )?;
    let first = if a < k {
        Some(terminated(part(raw, a, k - a)?)?)
    } else {
        None
    };
    let code = terminated(part(raw, k, f - k)?)?;
    let text = terminated(part(raw, f, raw.len() - f)?)?;
    let rank = u16::from(byte(raw, 6)?);
    Ok(Row {
        id,
        value: Phrase { code, text, rank },
        first,
        hidden: byte(raw, 9)? != 0,
        raw: raw.into(),
    })
}

pub(crate) fn decode(b: &[u8]) -> Result<Table> {
    check(b.starts_with(MAGIC) && u32_at(b, 8)? == FORMAT)?;
    let t = u32_at(b, 16)? as usize;
    let base = u32_at(b, 20)? as usize;
    let end = u32_at(b, 24)? as usize;
    let n = u32_at(b, 28)? as usize;
    check(
        t == 64
            && (1..=LIMIT).contains(&n)
            && total(t, n, 4, false)? == base
            && end == b.len()
            && end <= i32::MAX as usize
            && total(base, n, 20, false)? <= end,
    )?;
    let mut rows = Vec::new();
    let mut prev = 0;
    check(u32_at(b, t)? == 0)?;
    for i in 1..=n {
        let next = if i == n {
            end - base
        } else {
            u32_at(b, t + 4 * i)? as usize
        };
        check(next > prev && next <= end - base && next & 1 == 0)?;
        let row = parse(part(b, base + prev, next - prev)?, RowId(i as u64))?;
        if let Some(last) = rows.last() {
            check(compare(last, &row).is_le())?;
        }
        rows.push(row);
        prev = next;
    }
    Ok(Table {
        header: Some(array(b, 0)?),
        rows,
    })
}
fn compare(a: &Row, b: &Row) -> std::cmp::Ordering {
    a.value.code.encode_utf16().cmp(b.value.code.encode_utf16())
}
pub(crate) fn normalize(mut p: Phrase) -> Result<Phrase> {
    p.code = p.code.trim().to_ascii_lowercase();
    if p.code.is_empty()
        || p.code.len() > 64
        || p.code.starts_with(['u', 'v'])
        || !p.code.bytes().all(|x| x.is_ascii_lowercase())
    {
        return Err(invalid("编码须为 1–64 个英文字母，不能以 u 或 v 开头"));
    }
    if !(1..=9).contains(&p.rank) {
        return Err(invalid("候选位置须为 1–9"));
    }
    if p.text.is_empty()
        || p.text.contains('\0')
        || p.text.encode_utf16().count() > (0xc00 - 20) / 2 - p.code.len()
    {
        return Err(invalid("短语为空、含空字符或超出记录长度"));
    }
    Ok(p)
}
pub(crate) fn create(id: RowId, p: Phrase, old: Option<&Row>, time: u32) -> Result<Row> {
    let p = normalize(p)?;
    // Preserve the separate first key, reserved bytes and the complete state of an edited row.
    let mut raw = if let Some(r) = old {
        part(&r.raw, 0, usize::from(u16_at(&r.raw, 2)?))?.to_vec()
    } else {
        vec![16, 0, 16, 0, 0, 0, 1, 6, 0, 0, 0, 0, 0, 0, 0, 0]
    };
    let f = raw.len() + 2 * (p.code.len() + 1);
    put(&mut raw, 4, &(f as u16).to_le_bytes())?;
    put(&mut raw, 6, &[p.rank as u8])?;
    set(&mut raw, 12, time)?;
    for s in [&p.code, &p.text] {
        raw.extend(s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
    }
    parse(&raw, id)
}

impl Table {
    pub fn inherit_header(&mut self, source: &Self) {
        if self.header.is_none() {
            self.header = source.header;
        }
    }
    pub fn sort(&mut self) {
        self.rows.sort_by(compare)
    }
    pub fn encode(&self, unix: Option<u64>) -> Result<Option<Bytes>> {
        let n = self.rows.len();
        if n == 0 {
            return Ok(None);
        }
        check(n <= LIMIT)?;
        let base = total(64, n, 4, false)?;
        let end = self
            .rows
            .iter()
            .try_fold(base, |a, r| a.checked_add(r.raw.len()).ok_or_else(bad))?;
        check(end <= i32::MAX as usize)?;
        let mut out = Vec::with_capacity(end);
        let mut header = self.header.unwrap_or([0; 64]);
        if self.header.is_none() {
            put(&mut header, 0, MAGIC)?;
            set(&mut header, 8, FORMAT)?;
            set(&mut header, 12, 1)?;
            set(&mut header, 16, 64)?;
        }
        set(&mut header, 20, base as u32)?;
        set(&mut header, 24, end as u32)?;
        set(&mut header, 28, n as u32)?;
        if let Some(time) = unix {
            put(
                &mut header,
                32,
                &i64::try_from(time).map_err(|_| bad())?.to_le_bytes(),
            )?;
        }
        out.extend(header);
        let mut offset = 0u32;
        for r in &self.rows {
            out.extend(offset.to_le_bytes());
            offset = offset.checked_add(r.raw.len() as u32).ok_or_else(bad)?;
        }
        for r in &self.rows {
            out.extend_from_slice(&r.raw);
        }
        Ok(Some(out.into()))
    }
    pub fn view(&self) -> Arc<[PhraseRow]> {
        let mut counts = HashMap::new();
        for r in &self.rows {
            *counts
                .entry((&r.value.code, r.value.rank))
                .or_insert(0usize) += 1;
        }
        self.rows
            .iter()
            .filter(|r| !r.hidden)
            .map(|r| PhraseRow {
                id: r.id,
                phrase: r.value.clone(),
                conflict: counts
                    .get(&(&r.value.code, r.value.rank))
                    .is_some_and(|n| *n > 1),
            })
            .collect()
    }
}
