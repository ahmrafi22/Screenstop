//! Windows shell services: folders, dialogs, recycle bin, login item, sound,
//! logging, and dragging a file out to other apps.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use screenstop_core::{app_dir, Settings};
use windows::core::{w, Interface, PCWSTR, PWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, IBindCtx, IDataObject, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Ole::{DROPEFFECT, DROPEFFECT_COPY};
use windows::Win32::System::Registry::{RegDeleteKeyValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    BHID_DataObject, FileOpenDialog, FileSaveDialog, IFileOpenDialog, IFileSaveDialog, IShellItem, SHCreateItemFromParsingName,
    SHDoDragDrop, SHFileOperationW, SHGetKnownFolderPath, ShellExecuteW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI,
    FOF_SILENT, FOLDERID_Pictures, FOS_PICKFOLDERS, FO_DELETE, KF_FLAG_DEFAULT, SHFILEOPSTRUCTW, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::win::wide;

pub fn log(message: &str) {
    use std::io::Write;
    let _ = std::fs::create_dir_all(app_dir());
    let path = app_dir().join("screenstop.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 512 * 1024) {
        let _ = std::fs::remove_file(&path);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let stamp = screenstop_core::expand("{timestamp}", &screenstop_core::local_stamp(), "");
        let _ = writeln!(file, "{stamp} {message}");
    }
}

pub fn pictures_dir() -> PathBuf {
    unsafe {
        if let Ok(path) = SHGetKnownFolderPath(&FOLDERID_Pictures, KF_FLAG_DEFAULT, None) {
            let text = take_string(path);
            if !text.is_empty() {
                return PathBuf::from(text).join("Screenstop");
            }
        }
    }
    PathBuf::from(std::env::var("USERPROFILE").unwrap_or_else(|_| ".".into())).join("Pictures").join("Screenstop")
}

pub fn export_dir(settings: &Settings) -> PathBuf {
    if settings.export_directory_path.trim().is_empty() {
        pictures_dir()
    } else {
        PathBuf::from(&settings.export_directory_path)
    }
}

pub fn staging_dir() -> PathBuf {
    std::env::temp_dir().join("Screenstop-rs")
}

unsafe fn take_string(value: PWSTR) -> String {
    let text = value.to_string().unwrap_or_default();
    CoTaskMemFree(Some(value.as_ptr().cast()));
    text
}

pub fn open_path(path: &Path) {
    let target = wide(&path.to_string_lossy());
    unsafe {
        ShellExecuteW(None, w!("open"), PCWSTR(target.as_ptr()), None, None, SW_SHOWNORMAL);
    }
}

pub fn open_folder(path: &Path) {
    let _ = std::fs::create_dir_all(path);
    open_path(path);
}

pub fn reveal(path: &Path) {
    let args = wide(&format!("/select,\"{}\"", path.display()));
    unsafe {
        ShellExecuteW(None, w!("open"), w!("explorer.exe"), PCWSTR(args.as_ptr()), None, SW_SHOWNORMAL);
    }
}

pub fn recycle(path: &Path) -> bool {
    // The list is double-null terminated.
    let mut from = wide(&path.to_string_lossy());
    from.push(0);
    let mut operation = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT).0 as u16,
        ..Default::default()
    };
    unsafe { SHFileOperationW(&mut operation) == 0 }
}

unsafe fn dialog_result(item: IShellItem) -> Option<PathBuf> {
    let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
    Some(PathBuf::from(take_string(name)))
}

const IMAGE_PATTERN: PCWSTR = w!("*.png;*.jpg;*.jpeg;*.bmp;*.gif;*.tif;*.tiff;*.webp");

/// Modal; call only from a queued `Later` command.
pub fn pick_image(owner: Option<HWND>) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let filters = [COMDLG_FILTERSPEC { pszName: w!("Images"), pszSpec: IMAGE_PATTERN }];
        let _ = dialog.SetFileTypes(&filters);
        dialog.Show(owner).ok()?;
        dialog_result(dialog.GetResult().ok()?)
    }
}

pub fn pick_folder(owner: Option<HWND>) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let options = dialog.GetOptions().ok()?;
        dialog.SetOptions(options | FOS_PICKFOLDERS).ok()?;
        dialog.Show(owner).ok()?;
        dialog_result(dialog.GetResult().ok()?)
    }
}

pub fn save_image_as(owner: Option<HWND>, folder: &Path, name: &str) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let filters = [
            COMDLG_FILTERSPEC { pszName: w!("PNG image"), pszSpec: w!("*.png") },
            COMDLG_FILTERSPEC { pszName: w!("JPEG image"), pszSpec: w!("*.jpg;*.jpeg") },
        ];
        let _ = dialog.SetFileTypes(&filters);
        let jpeg = name.to_ascii_lowercase().ends_with(".jpg");
        let _ = dialog.SetFileTypeIndex(if jpeg { 2 } else { 1 });
        let _ = dialog.SetDefaultExtension(if jpeg { w!("jpg") } else { w!("png") });
        let wide_name = wide(name);
        let _ = dialog.SetFileName(PCWSTR(wide_name.as_ptr()));
        let _ = std::fs::create_dir_all(folder);
        let folder_name = wide(&folder.to_string_lossy());
        if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(folder_name.as_ptr()), None::<&IBindCtx>) {
            let _ = dialog.SetFolder(&item);
        }
        dialog.Show(owner).ok()?;
        dialog_result(dialog.GetResult().ok()?)
    }
}

/// Runs an OLE drag of `path`. Blocks until dropped; returns true if accepted.
pub fn drag_file(owner: HWND, path: &Path) -> bool {
    let name = wide(&path.to_string_lossy());
    unsafe {
        let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(name.as_ptr()), None::<&IBindCtx>) else { return false };
        let Ok(data) = item.BindToHandler::<_, IDataObject>(None::<&IBindCtx>, &BHID_DataObject) else { return false };
        let data: IDataObject = match data.cast() {
            Ok(data) => data,
            Err(_) => return false,
        };
        SHDoDragDrop(Some(owner), &data, None, DROPEFFECT_COPY).is_ok_and(|effect| effect != DROPEFFECT(0))
    }
}

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_VALUE: PCWSTR = w!("Screenstop Rust");

pub fn set_launch_at_login(enable: bool) -> Result<(), String> {
    unsafe {
        if enable {
            let exe = std::env::current_exe().map_err(|err| err.to_string())?;
            let value = wide(&format!("\"{}\"", exe.display()));
            let status = RegSetKeyValueW(
                HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE, REG_SZ.0, Some(value.as_ptr().cast()), (value.len() * 2) as u32,
            );
            status.ok().map_err(|err| err.to_string())
        } else {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE);
            Ok(())
        }
    }
}

pub fn play_shutter() {
    static WAV: OnceLock<Vec<u8>> = OnceLock::new();
    let wav = WAV.get_or_init(shutter_wav);
    unsafe {
        let _ = PlaySoundW(PCWSTR(wav.as_ptr().cast()), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
    }
}

fn shutter_wav() -> Vec<u8> {
    let rate = 22050u32;
    let samples = rate / 12;
    let mut data = Vec::with_capacity(44 + samples as usize * 2);
    data.extend_from_slice(b"RIFF");
    data.extend_from_slice(&(36 + samples * 2).to_le_bytes());
    data.extend_from_slice(b"WAVEfmt ");
    data.extend_from_slice(&16u32.to_le_bytes());
    data.extend_from_slice(&1u16.to_le_bytes());
    data.extend_from_slice(&1u16.to_le_bytes());
    data.extend_from_slice(&rate.to_le_bytes());
    data.extend_from_slice(&(rate * 2).to_le_bytes());
    data.extend_from_slice(&2u16.to_le_bytes());
    data.extend_from_slice(&16u16.to_le_bytes());
    data.extend_from_slice(b"data");
    data.extend_from_slice(&(samples * 2).to_le_bytes());
    for i in 0..samples {
        let t = i as f32 / rate as f32;
        let sample = ((t * 1400.0 * std::f32::consts::TAU).sin() * (-t * 28.0).exp() * 0.35 * i16::MAX as f32) as i16;
        data.extend_from_slice(&sample.to_le_bytes());
    }
    data
}
