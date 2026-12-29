use crate::{
    Dialog,
    native::{hwnd, take_path, win_error},
};
use mspy_core::{Error, ErrorKind, Result};
use raw_window_handle::WindowHandle;
use std::{path::PathBuf, sync::Mutex, thread};
use windows::{
    Win32::{
        Foundation::{ERROR_CANCELLED, HWND},
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoGetApartmentType,
            CoInitializeEx, CoUninitialize,
        },
        UI::{
            Shell::{Common::COMDLG_FILTERSPEC, *},
            WindowsAndMessaging::{GetWindowThreadProcessId, MB_ICONERROR, MB_OK, MessageBoxW},
        },
    },
    core::{HSTRING, PCWSTR, w},
};

struct Apartment;
impl Apartment {
    fn sta() -> Result<Self> {
        // SAFETY: the guard balances both S_OK and S_FALSE on this thread.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
            .ok()
            .map_err(win_error)?;
        Ok(Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: constructed only after our own successful CoInitializeEx
        // and dropped on this thread after all dialog interfaces.
        unsafe { CoUninitialize() }
    }
}

fn filter(name: PCWSTR, spec: PCWSTR) -> COMDLG_FILTERSPEC {
    COMDLG_FILTERSPEC {
        pszName: name,
        pszSpec: spec,
    }
}

pub fn choose_file(owner: WindowHandle<'_>, dialog: Dialog) -> Result<Option<PathBuf>> {
    let window = hwnd(owner)?;
    // SAFETY: query the caller's apartment with two valid out parameters.
    let initialized =
        unsafe { CoGetApartmentType(&mut Default::default(), &mut Default::default()) }.is_ok();
    let _apartment = (!initialized).then(Apartment::sta).transpose()?;
    show_dialog(window, dialog)
}

/// Keep the owner alive until the result arrives. Only the numeric HWND
/// crosses threads, and the shell's modal loop runs entirely on the STA.
pub fn choose_file_async(
    owner: WindowHandle<'_>,
    dialog: Dialog,
) -> async_channel::Receiver<Result<Option<PathBuf>>> {
    let (tx, rx) = async_channel::bounded(1);
    let window = match hwnd(owner) {
        Ok(window) => window.0 as usize,
        Err(e) => {
            let _ = tx.try_send(Err(e));
            return rx;
        }
    };
    let worker = tx.clone();
    if let Err(e) = thread::Builder::new()
        .name("mspy-file-dialog".into())
        .spawn(move || {
            if worker.is_closed() {
                return;
            }
            let result =
                Apartment::sta().and_then(|_apartment| show_dialog(HWND(window as _), dialog));
            let _ = worker.try_send(result);
        })
    {
        let _ = tx.try_send(Err(e.into()));
    }
    rx
}

fn show_dialog(window: HWND, dialog: Dialog) -> Result<Option<PathBuf>> {
    static ACTIVE: Mutex<()> = Mutex::new(());
    let _active = ACTIVE
        .try_lock()
        .map_err(|_| Error::new(ErrorKind::Busy, "文件选择窗口已打开，请先完成当前操作。"))?;
    let open = matches!(
        dialog,
        Dialog::ImportPhrases | Dialog::ImportPack | Dialog::ImportBundle
    );
    let dat = filter(w!("微软拼音 (*.dat)"), w!("*.dat"));
    let txt = filter(w!("文本文件 (*.txt)"), w!("*.txt"));
    let rime = filter(w!("小狼毫 / Rime (*.yaml)"), w!("*.yaml"));
    let (title, ext, filters) = match dialog {
        Dialog::ImportPhrases | Dialog::ImportPack => {
            let pack = matches!(dialog, Dialog::ImportPack);
            let title = if pack {
                w!("导入词库包")
            } else {
                w!("导入自定义短语")
            };
            let mut filters = vec![
                filter(w!("支持的词库文件"), w!("*.dat;*.scel;*.yaml;*.txt;*.tsv")),
                dat,
                filter(w!("搜狗细胞词库 (*.scel)"), w!("*.scel")),
                rime,
                txt,
                filter(w!("制表符文本 (*.tsv)"), w!("*.tsv")),
                filter(w!("所有文件"), w!("*.*")),
            ];
            if !pack {
                filters[0] = filter(w!("支持的短语文件"), w!("*.dat;*.yaml;*.txt;*.tsv"));
                filters.remove(2);
            }
            (title, if pack { w!("scel") } else { w!("dat") }, filters)
        }
        Dialog::ExportDat => (w!("导出微软拼音短语"), w!("dat"), vec![dat]),
        Dialog::ExportText => (w!("导出纯文本短语"), w!("txt"), vec![txt]),
        Dialog::ExportSogou => (w!("导出搜狗自定义短语"), w!("txt"), vec![txt]),
        Dialog::ExportRime => (
            w!("导出 Rime 短语表"),
            w!("tsv"),
            vec![
                filter(w!("Rime 短语表 (*.tsv)"), w!("*.tsv")),
                filter(w!("Rime 短语表 (*.txt)"), w!("*.txt")),
            ],
        ),
        Dialog::ExportUdlDat => (w!("导出微软拼音用户词库"), w!("dat"), vec![dat]),
        Dialog::ExportUdlText => (w!("导出词库纯文本"), w!("txt"), vec![txt]),
        Dialog::ExportUdlRime => (
            w!("导出 Rime 词库表"),
            w!("tsv"),
            vec![
                filter(w!("Rime 词库表 (*.tsv)"), w!("*.tsv")),
                filter(w!("Rime 词库表 (*.txt)"), w!("*.txt")),
            ],
        ),
        Dialog::ExportBundle => (
            w!("导出完整迁移包"),
            w!("mspy.json"),
            vec![filter(
                w!("MSPY 迁移包 (*.mspy.json;*.json)"),
                w!("*.mspy.json;*.json"),
            )],
        ),
        Dialog::ImportBundle => (
            w!("导入完整迁移包"),
            w!("mspy.json"),
            vec![
                filter(
                    w!("MSPY 迁移包 (*.mspy.json;*.json)"),
                    w!("*.mspy.json;*.json"),
                ),
                filter(w!("所有文件"), w!("*.*")),
            ],
        ),
    };

    // SAFETY: COM is initialized. Both coclasses implement IFileDialog.
    // Filter strings have static storage, the array lives through Show,
    // and the shell transfers its result buffer to take_path.
    unsafe {
        let class = if open {
            &FileOpenDialog
        } else {
            &FileSaveDialog
        };
        let picker: IFileDialog =
            CoCreateInstance(class, None, CLSCTX_INPROC_SERVER).map_err(win_error)?;
        let flags = picker.GetOptions().map_err(win_error)?
            | FOS_FORCEFILESYSTEM
            | FOS_PATHMUSTEXIST
            | FOS_NOCHANGEDIR
            | FOS_DONTADDTORECENT
            | if open {
                FOS_FILEMUSTEXIST
            } else {
                FOS_OVERWRITEPROMPT | FOS_NOTESTFILECREATE
            };
        picker.SetOptions(flags).map_err(win_error)?;
        picker.SetTitle(title).map_err(win_error)?;
        picker.SetFileTypes(&filters).map_err(win_error)?;
        picker.SetDefaultExtension(ext).map_err(win_error)?;
        // The owner may have closed during STA or shell initialization.
        let mut pid = 0;
        if GetWindowThreadProcessId(window, Some(&mut pid)) == 0 || pid != std::process::id() {
            return Ok(None);
        }
        match picker.Show(Some(window)) {
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => Ok(None),
            Err(e) => Err(win_error(e)),
            Ok(()) => {
                let item = picker.GetResult().map_err(win_error)?;
                let path = take_path(item.GetDisplayName(SIGDN_FILESYSPATH).map_err(win_error)?)?;
                Ok(Some(path))
            }
        }
    }
}

pub fn show_error(message: &str) {
    let message = HSTRING::from(message);
    // SAFETY: both terminated strings remain valid until the modal call returns.
    unsafe {
        let _ = MessageBoxW(
            None,
            &message,
            w!("微软拼音词库管理器"),
            MB_OK | MB_ICONERROR,
        );
    }
}
