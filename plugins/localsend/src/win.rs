//! What is asked of Windows itself. Only this file has `unsafe`.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use windows::core::{w, Result, BOOL, HRESULT, HSTRING, PCWSTR};
use windows::Win32::Foundation::{
    GlobalFree, LocalFree, HGLOBAL, HLOCAL, HWND, LPARAM, S_OK, WPARAM,
};
use windows::Win32::Globalization::{NormalizationC, NormalizeString};
use windows::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::Controls::{
    TaskDialogIndirect, TASKDIALOGCONFIG, TASKDIALOGCONFIG_0, TASKDIALOG_BUTTON, TASKDIALOG_FLAGS,
    TASKDIALOG_NOTIFICATIONS, TDF_ALLOW_DIALOG_CANCELLATION, TDF_CALLBACK_TIMER,
    TDF_NO_SET_FOREGROUND, TDF_SIZE_TO_CONTENT, TDM_CLICK_BUTTON, TDN_CREATED, TDN_TIMER,
    TD_INFORMATION_ICON,
};
use windows::Win32::UI::HiDpi::{
    SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Shell::{
    FOLDERID_Downloads, FileOpenDialog, IFileOpenDialog, ILCreateFromPathW, ILFree,
    SHGetKnownFolderPath, SHOpenFolderAndSelectItems, FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST,
    FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, KF_FLAG_DEFAULT, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetForegroundWindow, GetWindowRect, SendMessageW, SetWindowPos,
    HWND_TOPMOST, IDCANCEL, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};

use crate::desktop::{Answer, Desktop, Question};
use crate::proto::{clean, size};

const TITLE: PCWSTR = w!("LocalSend 互传");
/// Names in a question.
const NAMED: usize = 5;
/// Characters and lines of a message in its dialog, which does not scroll.
const SHOWN: usize = 800;
const LINES: usize = 20;

/// Encrypts for this Windows account.
pub fn seal(open: &[u8]) -> Option<Vec<u8>> {
    // SAFETY: the two pointers are to blobs that live as long as the call.
    crypt(open, |from, to| unsafe {
        let (none, flags) = (PCWSTR::null(), CRYPTPROTECT_UI_FORBIDDEN);
        CryptProtectData(from, none, None, None, None, flags, to)
    })
}

/// The reverse of [`seal`]; none when it is not from there.
pub fn unseal(sealed: &[u8]) -> Option<Vec<u8>> {
    // SAFETY: as above.
    crypt(sealed, |from, to| unsafe {
        CryptUnprotectData(from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, to)
    })
}

fn crypt(
    from: &[u8],
    call: impl Fn(&CRYPT_INTEGER_BLOB, &mut CRYPT_INTEGER_BLOB) -> Result<()>,
) -> Option<Vec<u8>> {
    let from = CRYPT_INTEGER_BLOB {
        cbData: from.len().try_into().ok()?,
        // Only read.
        pbData: from.as_ptr().cast_mut(),
    };
    let mut to = CRYPT_INTEGER_BLOB::default();
    call(&from, &mut to).ok()?;
    if to.pbData.is_null() {
        return None;
    }
    // SAFETY: on success `to` is a block of that length, allocated for the caller, who frees it once with `LocalFree`.
    unsafe {
        let made = std::slice::from_raw_parts(to.pbData, to.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(to.pbData.cast())));
        Some(made)
    }
}

/// The person's folder for downloads.
pub fn downloads() -> Option<PathBuf> {
    // SAFETY: the text is freed once, after it was copied.
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None).ok()?;
        let copy = OsString::from_wide(path.as_wide());
        CoTaskMemFree(Some(path.0.cast()));
        Some(copy.into())
    }
}

/// The name with each letter and its marks as one character, as Windows' programs write it: a Mac sends them apart.
pub fn composed(name: &str) -> String {
    let wide: Vec<u16> = name.encode_utf16().collect();
    if name.is_ascii() || i32::try_from(wide.len()).is_err() {
        return name.into();
    }
    // Composed it is mostly shorter; a few characters are taken apart, into at most three times as much.
    let mut to = vec![0; 3 * wide.len()];
    // SAFETY: both slices live through the call, which is told their lengths.
    let length = unsafe { NormalizeString(NormalizationC, &wide, Some(&mut to)) };
    match usize::try_from(length) {
        Ok(length) if length > 0 => String::from_utf16_lossy(&to[..length]),
        _ => name.into(),
    }
}

/// Runs `work` on a thread with an apartment of its own, as the shell's objects want it, and sharp on every screen.
fn on_a_thread<T: Send>(work: impl FnOnce() -> T + Send) -> Option<T> {
    std::thread::scope(|scope| {
        let thread = scope.spawn(|| {
            // SAFETY: paired with `CoUninitialize` on the same thread, after everything made in between is gone.
            let entered = unsafe {
                SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            };
            let out = work();
            if entered.is_ok() {
                unsafe { CoUninitialize() };
            }
            out
        });
        thread.join().ok()
    })
}

/// An unseen window for a dialog to belong to. It is topmost, as the panel is, so that the dialog is not behind the panel;
/// and it is this process's own, so that no window of FinalTools is left disabled when the plug-in ends.
struct Owner(HWND);

impl Owner {
    fn new() -> Result<Owner> {
        let style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
        // SAFETY: plain calls; the class is the system's.
        unsafe {
            let mut at = Default::default();
            // The dialog opens on the panel's screen.
            let _ = GetWindowRect(GetForegroundWindow(), &mut at);
            let (width, height) = (at.right - at.left, at.bottom - at.top);
            let (class, look) = (w!("STATIC"), WS_POPUP);
            CreateWindowExW(
                style, class, TITLE, look, at.left, at.top, width, height, None, None, None, None,
            )
            .map(Owner)
        }
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        // SAFETY: made on this thread by `new`.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

fn choose(title: &str, folder: bool) -> Result<Vec<PathBuf>> {
    let owner = Owner::new()?;
    let kind = if folder {
        FOS_PICKFOLDERS
    } else {
        FOS_ALLOWMULTISELECT | FOS_FILEMUSTEXIST
    };
    // SAFETY: COM is there on this thread, and every string given lives through its call.
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetTitle(&HSTRING::from(title))?;
        dialog.SetOptions(dialog.GetOptions()? | kind | FOS_FORCEFILESYSTEM)?;
        dialog.Show(Some(owner.0))?;
        let chosen = dialog.GetResults()?;
        let mut out = Vec::new();
        for i in 0..chosen.GetCount()? {
            let name = chosen.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?;
            out.push(OsString::from_wide(name.as_wide()).into());
            CoTaskMemFree(Some(name.0.cast()));
        }
        Ok(out)
    }
}

/// A dialog's words.
struct Words {
    head: String,
    text: String,
    /// The first is what the person is asked to do, the second does nothing.
    buttons: [&'static str; 2],
    /// Something to tick.
    check: Option<&'static str>,
}

const DO: i32 = 100;

type Gone<'a> = &'a mut dyn FnMut() -> bool;

/// Whether the first button was pressed, and whether the box was ticked.
fn dialog(words: &Words, mut gone: Gone) -> Option<(bool, bool)> {
    // SAFETY: no pointers.
    let sharp = |context| unsafe { SetThreadDpiAwarenessContext(context) };
    let before = sharp(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    let wide = |text: &str| HSTRING::from(text);
    let (head, text) = (wide(&words.head), wide(&words.text));
    let (first, second) = (wide(words.buttons[0]), wide(words.buttons[1]));
    let check = words.check.map(wide);
    let button = |id, text: &HSTRING| TASKDIALOG_BUTTON {
        nButtonID: id,
        pszButtonText: PCWSTR(text.as_ptr()),
    };
    let buttons = [button(DO, &first), button(IDCANCEL.0, &second)];
    let flags: TASKDIALOG_FLAGS = TDF_ALLOW_DIALOG_CANCELLATION
        | TDF_CALLBACK_TIMER
        | TDF_NO_SET_FOREGROUND
        | TDF_SIZE_TO_CONTENT;
    let config = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        dwFlags: flags,
        pszWindowTitle: TITLE,
        Anonymous1: TASKDIALOGCONFIG_0 {
            pszMainIcon: TD_INFORMATION_ICON,
        },
        pszMainInstruction: PCWSTR(head.as_ptr()),
        pszContent: PCWSTR(text.as_ptr()),
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        // It comes up while the person may be typing: that must not say yes.
        nDefaultButton: IDCANCEL.0,
        pszVerificationText: check
            .as_ref()
            .map_or(PCWSTR::null(), |c| PCWSTR(c.as_ptr())),
        pfCallback: Some(told),
        lpCallbackData: (&raw mut gone) as isize,
        ..Default::default()
    };
    let (mut pressed, mut ticked) = (0, BOOL(0));
    // SAFETY: all that the configuration points to lives through the call, which returns when the dialog is closed.
    let shown = unsafe { TaskDialogIndirect(&config, Some(&mut pressed), None, Some(&mut ticked)) };
    sharp(before);
    shown.ok()?;
    Some((pressed == DO, ticked.as_bool()))
}

/// # Safety
/// Windows calls it from within `TaskDialogIndirect`, with the pointer that `dialog` gave.
unsafe extern "system" fn told(
    window: HWND,
    what: u32,
    _: WPARAM,
    _: LPARAM,
    gone: isize,
) -> HRESULT {
    match TASKDIALOG_NOTIFICATIONS(what as i32) {
        TDN_CREATED => {
            // Over everything, the panel too, and without taking the keyboard from where it is.
            let still = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
            let _ = SetWindowPos(window, Some(HWND_TOPMOST), 0, 0, 0, 0, still);
        }
        TDN_TIMER => {
            let gone = &mut *(gone as *mut Gone);
            if gone() {
                let (message, button) = (TDM_CLICK_BUTTON.0 as u32, WPARAM(IDCANCEL.0 as usize));
                SendMessageW(window, message, Some(button), None);
            }
        }
        _ => {}
    }
    S_OK
}

fn question(question: &Question) -> Words {
    let Question { who, files, .. } = question;
    let what = format!("{} 个文件", files.len());
    let mut lines: Vec<String> = files.iter().take(NAMED).map(|n| clean(n, 60)).collect();
    if files.len() > NAMED {
        lines.push(format!("……还有 {} 个", files.len() - NAMED));
    }
    lines.push(String::new());
    lines.push(format!("地址：{}", question.ip));
    Words {
        head: format!("「{who}」想发送 {what}（{}）", size(question.size)),
        text: lines.join("\n"),
        buttons: ["接收", "拒绝"],
        check: question
            .known
            .then_some("以后直接接收这台设备发来的文件，不再询问"),
    }
}

fn message(who: &str, text: &str) -> Words {
    let fit = |c: &char| !c.is_control() || matches!(c, '\n' | '\t');
    let some = text.split_inclusive('\n').take(LINES).flat_map(str::chars);
    let mut shown: String = some.filter(fit).take(SHOWN).collect();
    if text.chars().count() > SHOWN || text.lines().count() > LINES {
        shown.push_str("……\n\n（太长，这里没有显示完；复制的是全文）");
    }
    Words {
        head: format!("「{who}」发来文字"),
        text: shown,
        buttons: ["复制", "关闭"],
        check: None,
    }
}

/// Memory the clipboard takes over; freed here when it did not.
struct Block(HGLOBAL);

impl Block {
    fn of(text: &str) -> Option<Block> {
        // Who reads it stops at the first NUL.
        let text = text.replace('\0', "").replace("\r\n", "\n");
        let text = text.replace('\n', "\r\n");
        let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
        // SAFETY: the block is as long as what is written to it, and is locked while it is written.
        unsafe {
            let block = Block(GlobalAlloc(GMEM_MOVEABLE, 2 * wide.len()).ok()?);
            let at = GlobalLock(block.0).cast::<u16>();
            if at.is_null() {
                return None;
            }
            at.copy_from_nonoverlapping(wide.as_ptr(), wide.len());
            let _ = GlobalUnlock(block.0);
            Some(block)
        }
    }
}

impl Drop for Block {
    fn drop(&mut self) {
        // SAFETY: it is still this one's: what the clipboard took is forgotten, not dropped.
        let _ = unsafe { GlobalFree(Some(self.0)) };
    }
}

fn copy(text: &str) -> Option<()> {
    let block = Block::of(text)?;
    let owner = Owner::new().ok()?;
    for _ in 0..10 {
        // SAFETY: opened and closed on this thread; the block is the clipboard's once it took it.
        unsafe {
            // Another program may have it open for a moment.
            if OpenClipboard(Some(owner.0)).is_ok() {
                let kind = u32::from(CF_UNICODETEXT.0);
                let set = EmptyClipboard().and_then(|()| {
                    SetClipboardData(kind, Some(windows::Win32::Foundation::HANDLE(block.0 .0)))
                });
                let _ = CloseClipboard();
                return set.is_ok().then(|| std::mem::forget(block));
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    None
}

pub struct Windows;

impl Desktop for Windows {
    fn files(&self) -> Vec<PathBuf> {
        on_a_thread(|| choose("选择要发送的文件", false).unwrap_or_default()).unwrap_or_default()
    }

    fn folder(&self, title: &str) -> Option<PathBuf> {
        let chosen = on_a_thread(|| choose(title, true).unwrap_or_default());
        chosen.unwrap_or_default().pop()
    }

    fn ask(&self, asked: &Question, gone: &mut dyn FnMut() -> bool) -> Answer {
        // On this thread, whose connection `gone` looks at.
        let answer = dialog(&question(asked), gone);
        match answer {
            Some((true, true)) => Answer::Always,
            Some((true, false)) => Answer::Yes,
            _ => Answer::No,
        }
    }

    fn message(&self, who: &str, text: &str) -> bool {
        let words = message(who, text);
        dialog(&words, &mut || false).is_some_and(|(copy, _)| copy)
    }

    fn arrived(&self, who: &str, what: &str, gone: &mut dyn FnMut() -> bool) -> bool {
        let words = Words {
            head: format!("收到「{who}」发来的{what}"),
            text: String::new(),
            buttons: ["打开所在文件夹", "关闭"],
            check: None,
        };
        dialog(&words, gone).is_some_and(|(open, _)| open)
    }

    fn copy(&self, text: &str) -> bool {
        on_a_thread(|| copy(text)).flatten().is_some()
    }

    fn reveal(&self, path: &Path) {
        let path = HSTRING::from(path);
        on_a_thread(move || {
            // SAFETY: the list is this thread's own, freed once after its use.
            unsafe {
                let item = ILCreateFromPathW(&path);
                if !item.is_null() {
                    let _ = SHOpenFolderAndSelectItems(item, None, 0);
                    ILFree(Some(item));
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_sealed_opens_again() {
        let sealed = seal(b"token").unwrap();
        assert!(!sealed.windows(5).any(|w| w == b"token"));
        assert_eq!(unseal(&sealed).unwrap(), b"token");
        assert_eq!(unseal(b"something else"), None);
    }

    #[test]
    fn a_macs_name_is_composed() {
        assert_eq!(composed("e\u{301}.txt"), "é.txt");
        assert_eq!(composed("\u{1112}\u{1161}\u{11ab}"), "한");
        assert_eq!(composed("照片 1.jpg"), "照片 1.jpg");
        assert_eq!(composed(""), "");
    }

    #[test]
    fn there_is_a_folder_for_downloads() {
        assert!(downloads().unwrap().is_absolute());
    }

    #[test]
    fn a_question_names_a_few_files_and_the_rest_by_number() {
        let files: Vec<String> = (1..=7).map(|n| format!("{n}.jpg")).collect();
        let mut asked = Question {
            who: "iPhone".into(),
            ip: "10.0.0.7".into(),
            files,
            size: 1536,
            known: true,
        };
        let words = question(&asked);
        assert_eq!(words.head, "「iPhone」想发送 7 个文件（1.5 KB）");
        let text = "1.jpg\n2.jpg\n3.jpg\n4.jpg\n5.jpg\n……还有 2 个\n\n地址：10.0.0.7";
        assert_eq!(words.text, text);
        assert!(words.check.is_some());
        asked.known = false;
        assert!(question(&asked).check.is_none());
        assert_eq!(message("A", "x\ny\0").text, "x\ny");
        assert!(message("A", &"长".repeat(SHOWN + 1)).text.contains("全文"));
    }

    /// The dialog itself comes up for a moment and closes since nobody waits for it.
    #[test]
    fn a_long_message_is_cut_to_fit_the_screen() {
        assert_eq!(message("a", "1\r\n2").text, "1\n2");
        for long in ["\n".repeat(LINES + 1), "x".repeat(SHOWN + 1)] {
            let text = message("a", &long).text;
            assert!(text.ends_with("复制的是全文）"));
            assert!(text.lines().count() <= LINES + 3 && text.chars().count() < SHOWN + 40);
        }
    }

    #[test]
    #[ignore = "opens a dialog on the screen"]
    fn a_question_nobody_waits_for_closes_itself() {
        let asked = Question {
            who: "iPhone".into(),
            ip: "10.0.0.7".into(),
            files: vec!["照片.jpg".into(), "视频.mp4".into()],
            size: 12_900_000,
            known: true,
        };
        let mut looks = 0;
        let answer = Windows.ask(&asked, &mut || {
            looks += 1;
            looks > 10
        });
        assert_eq!(answer, Answer::No);
        assert!(looks > 10);
    }
}
