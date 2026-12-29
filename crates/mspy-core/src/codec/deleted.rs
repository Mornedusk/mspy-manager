use super::*;

pub(super) fn parse(raw: &[u8], id: RowId) -> Result<(u64, Candidate)> {
    let native = u32_at(raw, 0)?;
    Ok((
        u64::from(native),
        Candidate {
            id,
            slot: Slot::Deleted,
            text: format!("ID {native:#010X}"),
            code: None,
            rank: None,
        },
    ))
}
