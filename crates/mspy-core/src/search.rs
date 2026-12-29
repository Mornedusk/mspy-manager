use crate::{PhraseRow, Word};

fn matches(text: &str, needle: &str) -> bool {
    if needle.is_ascii() {
        return text
            .as_bytes()
            .windows(needle.len())
            .any(|s| s.eq_ignore_ascii_case(needle.as_bytes()));
    }
    text.contains(needle) || text.to_lowercase().contains(needle)
}

pub fn filter_phrases(rows: &[PhraseRow], query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return (0..rows.len()).collect();
    }
    rows.iter()
        .enumerate()
        .filter_map(|(idx, row)| {
            if matches(&row.phrase.code, &q) || matches(&row.phrase.text, &q) {
                Some(idx)
            } else {
                None
            }
        })
        .collect()
}

pub fn filter_words(rows: &[Word], query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return (0..rows.len()).collect();
    }
    let mut code = String::new();
    let spaced = q.contains(' ');
    rows.iter()
        .enumerate()
        .filter_map(|(idx, row)| {
            if matches(&row.text, &q) {
                return Some(idx);
            }
            code.clear();
            for syllable in &row.syllables {
                if !code.is_empty() && spaced {
                    code.push(' ')
                }
                code.push_str(syllable);
            }
            matches(&code, &q).then_some(idx)
        })
        .collect()
}
