use windows::{
    Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
    core::{PCWSTR, w},
};

pub(super) fn personalize(name: PCWSTR, default: u32) -> u32 {
    let mut value = 0u32;
    let mut len = size_of::<u32>() as u32;
    // SAFETY: both names are NUL-terminated constants. RRF_RT_REG_DWORD
    // restricts writes to a DWORD and len describes exactly that storage.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            name,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut len),
        )
    };
    if status.is_ok() && len == 4 {
        value
    } else {
        default
    }
}
