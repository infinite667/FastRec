//! FastRec as the app Windows opens for screenshots. Win+Shift+S and Print
//! Screen open whichever app is the default for `ms-screenclip`. An app can
//! only offer itself for that; the user chooses it in the Windows settings.

use std::path::Path;

use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::UI::Shell::{
    AssocQueryStringW, SHChangeNotify, ASSOCF_NONE, ASSOCSTR, ASSOCSTR_PROGID, SHCNE_ASSOCCHANGED, SHCNF_IDLIST,
};
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};

use crate::ipc::{self, Request};
use crate::log;
use crate::win_ffi::{open_windows_settings, reg_set_string, reg_string};

const LINK: &str = "ms-screenclip:";
/// Windows only shows a hint with this one.
const HINT: &str = "ms-screenclip://discover";
const ID: &str = "FastRec.Screenshot";
const APP: &str = r"Software\FastRec";
const APPS: &str = r"Software\RegisteredApplications";
const CHOICE: &str = "ms-settings:defaultapps?registeredAppUser=FastRec";

fn command(recorder: &Path) -> String {
    format!("\"{}\" \"%1\"", recorder.display())
}

/// Whether Windows would start this very recorder, and not that of another
/// FastRec on the PC, as a portable one. Setup takes all of it back when it
/// removes FastRec.
fn is_offered(recorder: &Path) -> bool {
    let now = reg_string(HKEY_CURRENT_USER, &format!(r"Software\Classes\{ID}\shell\open\command"), "");
    now.is_some_and(|now| now.eq_ignore_ascii_case(&command(recorder)))
}

/// Puts FastRec on the list in the Windows settings. Only when
/// the user asks for it. `recorder` is the program Windows is to start.
fn offer(recorder: &Path) {
    if is_offered(recorder) && reg_string(HKEY_CURRENT_USER, APPS, "FastRec").is_some() {
        return;
    }
    let command = command(recorder);
    let class = format!(r"Software\Classes\{ID}");
    let open = format!(r"{class}\shell\open\command");
    let icon = format!("{},0", recorder.with_file_name("fastrec.exe").display());
    let about = format!(r"{APP}\Capabilities");
    let all = [
        (class.clone(), "", "FastRec"),
        (class.clone(), "URL Protocol", ""),
        (format!(r"{class}\DefaultIcon"), "", &icon),
        (format!(r"{class}\Application"), "ApplicationName", "FastRec"),
        (format!(r"{class}\Application"), "ApplicationIcon", &icon),
        (open, "", &command),
        (about.clone(), "ApplicationName", "FastRec"),
        (about.clone(), "ApplicationDescription", "Screenshots and clips"),
        (about.clone(), "ApplicationIcon", &icon),
        (format!(r"{about}\UrlAssociations"), LINK.trim_end_matches(':'), ID),
        (APPS.to_owned(), "FastRec", &about),
    ];
    if !all.iter().all(|(key, name, text)| reg_set_string(HKEY_CURRENT_USER, key, name, text)) {
        log::warn("screenshot", "Windows does not take FastRec as an app for screenshots");
    }
    // SAFETY: this notice comes without data.
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

/// Whether the user chose FastRec.
pub fn is_chosen() -> bool {
    current(ASSOCSTR_PROGID).is_some_and(|id| id == ID)
}

/// What Windows says about the app it opens now.
fn current(what: ASSOCSTR) -> Option<String> {
    // Without COM on this thread the answer may come from a part of Windows
    // that another thread is just putting away.
    let _com = crate::mf::Com::start();
    let mut text = [0_u16; 512];
    let mut length = text.len() as u32;
    // SAFETY: `length` is the room in `text`.
    let found = unsafe { AssocQueryStringW(ASSOCF_NONE, what, w!("ms-screenclip"), PCWSTR::null(), PWSTR(text.as_mut_ptr()), &mut length) };
    let text = text.get(..(length as usize).saturating_sub(1))?;
    found.is_ok().then(|| String::from_utf16_lossy(text))
}

/// The page of the Windows settings where the user chooses.
pub fn open_choice() {
    std::thread::spawn(|| {
        if let Ok(me) = std::env::current_exe() {
            offer(&me.with_file_name(ipc::RECORDER_EXE));
        }
        open_windows_settings(CHOICE);
    });
}

/// Whether Windows started this program to take a screenshot.
pub fn is_asked(mut args: impl Iterator<Item = String>) -> bool {
    args.any(|arg| arg.get(..LINK.len()).is_some_and(|start| start.eq_ignore_ascii_case(LINK)))
}

/// Has the recorder open the screenshot bar; starts it if there is none. Any
/// page on the web can open such a link, so nothing else in it counts.
pub fn pass_on(mut args: impl Iterator<Item = String>) {
    if args.any(|arg| arg.to_ascii_lowercase().starts_with(HINT)) {
        return;
    }
    let ask = || {
        // SAFETY: lets the recorder put its window in front, as we now could.
        let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        ipc::send_request(&Request::Screenshot)
    };
    if ask().is_ok() {
        return;
    }
    ipc::ensure_daemon_running();
    if let Err(e) = ask() {
        log::warn("screenshot", &format!("the recorder does not open the screenshot tool: {e}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::win_ffi::{reg_delete_key, reg_delete_value};

    fn asked(arg: &str) -> bool {
        is_asked(["--x", arg].map(str::to_owned).into_iter())
    }

    #[test]
    fn only_the_link_of_windows_counts() {
        assert!(asked("ms-screenclip:") && asked("MS-ScreenClip:?source=HotKey") && asked("ms-screenclip://capture/image"));
        assert!(!asked("--restart") && !asked("ms-screen") && !asked("ms-settings:") && !asked("größe größe größe"));
    }

    #[test]
    fn windows_names_an_app() {
        assert_ne!(current(ASSOCSTR_PROGID).as_deref(), Some(""));
        assert!(is_chosen() || current(ASSOCSTR_PROGID).as_deref() != Some(ID));
    }

    /// Changes what Windows knows about FastRec on this PC, and takes it back.
    #[test]
    #[ignore = "registers an app for the user"]
    fn it_comes_and_goes() {
        let (one, other) = (Path::new(r"C:\Nowhere\fastrec-recorder.exe"), Path::new(r"D:\Nowhere\fastrec-recorder.exe"));
        assert!(reg_string(HKEY_CURRENT_USER, APPS, "FastRec").is_none(), "FastRec is offered already");
        offer(one);
        assert!(is_offered(one) && !is_offered(other) && !is_chosen());
        let about = reg_string(HKEY_CURRENT_USER, APPS, "FastRec").unwrap();
        assert_eq!(reg_string(HKEY_CURRENT_USER, &(about + r"\UrlAssociations"), "ms-screenclip").as_deref(), Some(ID));
        // As Setup does.
        reg_delete_value(HKEY_CURRENT_USER, APPS, "FastRec");
        reg_delete_key(HKEY_CURRENT_USER, APP);
        reg_delete_key(HKEY_CURRENT_USER, &format!(r"Software\Classes\{ID}"));
        assert!(!is_offered(one) && reg_string(HKEY_CURRENT_USER, APPS, "FastRec").is_none());
    }
}
