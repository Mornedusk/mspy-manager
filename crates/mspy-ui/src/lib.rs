#![forbid(unsafe_code)]

mod chrome;
mod components;
mod driver;
mod shell;
mod theme;

pub fn run(
    engine: mspy_core::Engine,
    desktop: mspy_win::Desktop,
    launch: mspy_win::Launch,
) -> mspy_core::Result<()> {
    driver::run(engine, desktop, launch)
}
