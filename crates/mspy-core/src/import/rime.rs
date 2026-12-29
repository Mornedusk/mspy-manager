use super::*;
use std::iter::Peekable;

pub(super) fn parse<'a>(
    mut lines: Peekable<impl Iterator<Item = &'a str>>,
    batch: &mut Batch,
) -> Result<()> {
    let mut cols = Vec::new();
    let header = lines.peek().is_some_and(|s| s.trim() == "---");
    if header {
        lines.next();
        let mut closed = false;
        let mut column_list = false;
        let mut size = 0;
        for line in lines.by_ref() {
            size += line.len() + 1;
            check(size <= LINE_LIMIT)?;
            let s = line.split('#').next().unwrap_or("").trim();
            if s == "..." {
                closed = true;
                break;
            }
            if s.contains(['!', '&', '*']) {
                return Err(unsupported("不支持 YAML 标签或别名"));
            }
            if column_list && let Some(name) = s.strip_prefix('-') {
                cols.push(name.trim());
                continue;
            }
            column_list = false;
            if s.starts_with("import_tables:") {
                batch.warn("未加载 import_tables 引用的外部词库")
            }
            if let Some(value) = s.strip_prefix("columns:") {
                if !cols.is_empty() {
                    return Err(bad());
                }
                if value.trim().is_empty() {
                    column_list = true
                } else {
                    let list = value
                        .trim()
                        .strip_prefix('[')
                        .and_then(|s| s.strip_suffix(']'))
                        .ok_or_else(bad)?;
                    cols.extend(list.split(',').map(str::trim));
                }
            }
        }
        check(closed)?;
    }
    if cols.is_empty() {
        cols = vec!["text", "code", "weight"];
    }
    if !cols.contains(&"text")
        || cols
            .iter()
            .any(|s| !matches!(*s, "text" | "code" | "weight" | "stem"))
        || cols.iter().collect::<HashSet<_>>().len() != cols.len()
    {
        return Err(unsupported("不支持此 Rime 列定义"));
    }
    let mut ranked = Vec::new();
    let mut weights = header;
    for line in lines {
        batch.count()?;
        let mut fields = line.split('\t');
        let (mut text, mut code, mut weight) = ("", "", "");
        for col in &cols {
            let value = fields.next().unwrap_or("");
            match *col {
                "text" => text = value,
                "code" => code = value,
                "weight" => weight = value.trim(),
                "stem" => {}
                _ => return Err(bad()),
            }
        }
        if fields.next().is_some() {
            batch.reject(invalid("Rime 列数不匹配"));
            continue;
        }
        let weight = if weight.is_empty() {
            None
        } else if let Ok(n) = weight.parse::<u32>() {
            Some(n)
        } else if let Some(pct) = weight.strip_suffix('%')
            && pct.parse::<f64>().is_ok_and(|v| v.is_finite() && v >= 0.0)
        {
            batch.warn("已忽略 Rime 百分比权重");
            None
        } else {
            batch.reject(invalid("Rime 权重须为非负整数"));
            continue;
        };
        if batch.is_pack() {
            batch.word(text, Some(code), weight)
        } else {
            let compact: String = code.split_whitespace().collect();
            if compact != code {
                batch.warn("短语编码已合并音节边界")
            }
            weights |= weight.is_some_and(|w| w > 9);
            ranked.push((compact.to_ascii_lowercase(), text, weight));
        }
    }
    if !weights {
        for (code, text, rank) in ranked {
            batch.phrase(&code, text, rank.unwrap_or(1) as u16)
        }
    } else if !ranked.is_empty() {
        batch.warn("已按权重从高到低转换为候选位置，最多 9 个位置");
        ranked.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.2.cmp(&a.2)));
        let mut previous = None;
        let mut rank = 0;
        for (code, text, _) in &ranked {
            if previous != Some(code) {
                rank = 0;
                previous = Some(code)
            }
            rank = (rank + 1).min(9);
            batch.phrase(code, text, rank);
        }
    }
    Ok(())
}
