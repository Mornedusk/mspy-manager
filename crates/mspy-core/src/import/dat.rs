use super::*;
pub(super) fn detect(b: &[u8]) -> bool {
    b.starts_with(udp::MAGIC) || b.starts_with(&udl::MAGIC.to_le_bytes())
}
pub(super) fn parse(b: &[u8], batch: &mut Batch) -> Result<()> {
    if b.starts_with(udp::MAGIC) && !batch.is_pack() {
        batch.phrases = udp::decode(b)?;
    } else if b.starts_with(&udl::MAGIC.to_le_bytes()) && batch.is_pack() {
        let data = udl::decode(b)?;
        if let Some(reason) = data.reason {
            return Err(unsupported(&reason));
        }
        batch.warn("仅导入有效词条与读音，不移植学习状态");
        for r in data.rows {
            if r.active {
                let w = r.key.word()?;
                batch.word(&w.text, Some(&w.syllables.join(" ")), None)
            } else {
                batch.preview.rejected += 1;
            }
        }
    } else if detect(b) {
        return Err(invalid("微软词库类型与目标不符"));
    } else {
        return Err(bad());
    }
    Ok(())
}
