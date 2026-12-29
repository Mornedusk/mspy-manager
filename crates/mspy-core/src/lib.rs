#![forbid(unsafe_code)]

mod annotate;
mod api;
mod bundle;
mod codec;
mod commit;
mod engine;
mod import;
mod merge;
mod packs;
mod search;
mod store;
#[cfg(test)]
mod tests;

pub use api::*;
pub use engine::Engine;
pub use search::{filter_phrases, filter_word_rows, filter_words};
use std::{path::PathBuf, sync::Arc};

fn invalid(msg: &str) -> Error {
    Error::new(ErrorKind::Invalid, msg)
}
fn unsupported(msg: &str) -> Error {
    Error::new(ErrorKind::Unsupported, msg)
}
fn changed() -> Error {
    Error::new(ErrorKind::Changed, "数据已变化，请重新加载并核对")
}

const _: fn() = || {
    fn assert_send<T: Send>() {}
    assert_send::<Engine>();
    assert_send::<Command>();
    assert_send::<Reply>();
};
