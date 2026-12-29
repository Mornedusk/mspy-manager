use crate::{
    apply::WindowsLiveIme,
    native::{TaskPath, win_error},
};
use mspy_core::{Error, ErrorKind, LiveIme, Result, Slot};
use std::path::PathBuf;
use windows::{
    Win32::{
        Foundation::HANDLE,
        UI::Shell::{FOLDERID_LocalAppData, FOLDERID_RoamingAppData, KF_FLAG_DEFAULT},
    },
    core::{GUID, HRESULT, PWSTR},
};

// The projected function discards the out pointer on failed HRESULTs.
#[link(name = "shell32")]
unsafe extern "system" {
    fn SHGetKnownFolderPath(
        id: *const GUID,
        flags: u32,
        token: HANDLE,
        path: *mut PWSTR,
    ) -> HRESULT;
}

pub(super) fn known_folder(id: &GUID) -> Result<PathBuf> {
    let mut path = TaskPath::default();
    // SAFETY: valid KNOWNFOLDERID, current user's token, no KF_FLAG_CREATE.
    // The guard owns any task allocation before we inspect the HRESULT.
    unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT.0 as u32, HANDLE::default(), path.out()) }
        .ok()
        .map_err(win_error)?;
    path.to_path()
}

pub fn data_root() -> Result<PathBuf> {
    Ok(known_folder(&FOLDERID_LocalAppData)?.join("MSPYManager"))
}

pub fn discover() -> Result<Box<dyn LiveIme>> {
    let dir = known_folder(&FOLDERID_RoamingAppData)?.join(r"Microsoft\InputMethod\Chs");
    let ime = WindowsLiveIme::profile(dir);
    ime.check_profile().map_err(|e| {
        if matches!(e.os_code, Some(2 | 3)) {
            Error {
                kind: ErrorKind::Unsupported,
                message: "未找到微软拼音用户词库目录，请先安装并使用一次微软拼音。".into(),
                os_code: e.os_code,
            }
        } else {
            e
        }
    })?;
    Ok(Box::new(ime))
}

pub(super) const SLOTS: [Slot; 5] = [
    Slot::Udp,
    Slot::Udl,
    Slot::Pinned,
    Slot::Deleted,
    Slot::History,
];
pub(super) fn filename(slot: Slot) -> &'static str {
    match slot {
        Slot::Udp => "ChsPinyinEUDPv1.lex",
        Slot::Udl => "ChsPinyinUDL.dat",
        Slot::Pinned => "ChsPinyinPinnedCands.dat",
        Slot::Deleted => "ChsPinyinDeletedCands.dat",
        Slot::History => "ChsPinyinIH.dat",
    }
}

#[test]
fn resolves_local_data_root() {
    let dir = data_root().unwrap();
    assert!(dir.is_absolute() && dir.ends_with("MSPYManager"));
}
