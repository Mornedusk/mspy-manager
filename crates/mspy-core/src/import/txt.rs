use super::*;

fn rime_row(line: &str) -> bool {
    let Some((text, rest)) = line.split_once('\t') else {
        return false;
    };
    let mut fields = rest.split('\t');
    let code = fields.next().unwrap_or_default().trim();
    !text.is_empty()
        && !code.is_empty()
        && code.bytes().all(|b| b.is_ascii_alphabetic() || b == b' ')
        && fields.count() <= 1
}

pub(super) fn parse(b: &[u8], format: Format, batch: &mut Batch) -> Result<()> {
    let decoded;
    let wide = b.starts_with(&[0xff, 0xfe]) || b.starts_with(&[0xfe, 0xff]);
    let text = if wide {
        decoded = codec::utf16(b.get(2..).ok_or_else(bad)?, b.first() == Some(&0xfe))?;
        decoded.as_str()
    } else {
        std::str::from_utf8(b.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(b))
            .map_err(|_| invalid("请使用 UTF-8 或带 BOM 的 UTF-16"))?
    };
    if text.contains('\0')
        || text.lines().any(|l| {
            l.len() > LINE_LIMIT
                || wide && l.encode_utf16().count() > LINE_LIMIT / 2
                || l.contains('\r')
        })
    {
        return Err(invalid("行超出 1 MiB 或包含无效控制字符"));
    }
    let mut lines = text
        .lines()
        .filter(|s| !s.trim().is_empty() && !s.trim_start().starts_with('#'))
        .peekable();
    if format == Format::Rime
        || format == Format::Auto
            && lines.peek().is_some_and(|s| {
                s.trim() == "---" || rime_row(s) || s.contains('\t') && !s.contains('=')
            })
    {
        batch.source = SourceKind::Rime;
        return rime::parse(lines, batch);
    }
    for line in lines {
        if line.trim_start().starts_with(';') {
            continue;
        }
        batch.count()?;
        if batch.is_pack() {
            if line.contains('=') {
                batch.reject(invalid("词库需为单独词条或带读音的表格"))
            } else {
                batch.word(line.trim(), None, None)
            }
        } else if let Some((key, text)) = line.split_once('=') {
            if format == Format::Auto && key.contains(',') {
                batch.source = SourceKind::Sogou;
            }
            let (code, rank) = key.split_once(',').map_or((key, 1), |(code, rank)| {
                (code, rank.trim().parse().unwrap_or(0))
            });
            batch.phrase(code, text, rank)
        } else {
            batch.reject(invalid("短语缺少编码或等号"))
        }
    }
    Ok(())
}
