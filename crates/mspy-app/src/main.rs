#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use mspy_core::Engine;
use mspy_win::{Desktop, Launch};

fn parse_launch() -> mspy_core::Result<Launch> {
    let mut launch: Option<Launch> = None;
    for arg in std::env::args_os().skip(1) {
        let flag = arg.to_string_lossy();
        let next = match flag.as_ref() {
            "--quick-add" => Launch::QuickAdd,
            "--tray" => Launch::Tray,
            other => {
                return Err(mspy_core::Error::new(
                    mspy_core::ErrorKind::Invalid,
                    format!("不支持的启动参数：{other}"),
                ));
            }
        };
        if launch.replace(next).is_some() {
            return Err(mspy_core::Error::new(
                mspy_core::ErrorKind::Invalid,
                "启动参数冲突：--quick-add 与 --tray 不能同时指定",
            ));
        }
    }
    Ok(launch.unwrap_or(Launch::Main))
}

fn run_app() -> mspy_core::Result<()> {
    let launch = parse_launch()?;
    let Some(desktop) = Desktop::acquire(launch)? else {
        return Ok(());
    };
    let root = mspy_win::data_root()?;
    let ime = mspy_win::discover()?;
    let engine = Engine::new(root, ime);
    mspy_ui::run(engine, desktop, launch)
}

fn main() {
    if let Err(err) = run_app() {
        mspy_win::show_error(&err.to_string());
        std::process::exit(1);
    }
}
