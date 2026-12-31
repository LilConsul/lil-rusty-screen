//! The icon next to the clock, with a menu. It lives in the window of [`session`].

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use lrs_control::{DarkReason, DisplayStatus, Problem, Source, Status};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NIN_BALLOONUSERCLICK, NOTIFY_ICON_MESSAGE, NOTIFYICONDATAW, Shell_NotifyIconW, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, GetSystemMetrics, HICON, IMAGE_ICON,
    KillTimer, LR_DEFAULTCOLOR, LoadImageW, MF_GRAYED, MF_SEPARATOR, MF_STRING, PostMessageW,
    RegisterWindowMessageW, SM_CXSMICON, SW_SHOWNORMAL, SetForegroundWindow, SetTimer,
    TPM_NONOTIFY, TPM_RETURNCMD, TrackPopupMenuEx, WM_APP, WM_LBUTTONDBLCLK, WM_NULL, WM_RBUTTONUP,
    WM_TIMER,
};
use windows::core::{Error, HSTRING, PCWSTR, w};

use crate::updates::{self, Notice, Target};
use crate::{log, session, stop};

/// What Windows sends about the icon, with a mouse message inside.
const WM_TRAY: u32 = WM_APP + 1;
/// Asks the window's thread to add the icon: only that thread can start a timer for the window.
const WM_ADD: u32 = WM_APP + 2;
const TIMER: usize = 1;
const UPDATES_TIMER: usize = 2;
/// Explorer can be too busy to answer, above all right after logging on.
const ATTEMPTS: u32 = 30;
const ATTEMPT_EVERY_MS: u32 = 2000;
const EDITOR: &str = "lil-rusty-screen-editor.exe";

static TRAY: Mutex<Option<Tray>> = Mutex::new(None);

/// Handles are numbers here, because their types cannot leave a thread.
struct Tray {
    window: isize,
    icon: isize,
    tooltip: String,
    /// Windows Explorer has started again and lost the icon.
    taskbar_created: u32,
    attempts: Attempts,
    /// What a click on the last notification opens.
    click: Target,
}

/// The failed ones in a row.
#[derive(Default)]
struct Attempts(u32);

#[derive(Debug, PartialEq)]
enum Added {
    Yes,
    Later,
    Never(Error),
}

impl Attempts {
    fn add(&mut self, notify: impl Fn(NOTIFY_ICON_MESSAGE) -> windows::core::Result<()>) -> Added {
        // After a late answer the icon can be there already.
        let result = notify(NIM_ADD).or_else(|error| notify(NIM_MODIFY).map_err(|_| error));
        self.0 += 1;
        let added = match result {
            Ok(()) => Added::Yes,
            Err(_) if self.0 < ATTEMPTS => return Added::Later,
            Err(error) => Added::Never(error),
        };
        self.0 = 0;
        added
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Item {
    OpenEditor,
    TurnOff,
    TurnOn,
    Updates(updates::Item),
    Separator,
    Exit,
}

/// Adds the icon to the window, as soon as there is a taskbar that answers.
pub fn show(window: isize) -> windows::core::Result<()> {
    let tray = Tray {
        window,
        icon: load_icon()?.0 as isize,
        tooltip: String::new(),
        // SAFETY: the name is valid.
        taskbar_created: unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
        attempts: Attempts::default(),
        click: Target::Nothing,
    };
    *lock() = Some(tray);
    let window = HWND(window as *mut _);
    // SAFETY: the window lives as long as the process.
    unsafe { PostMessageW(Some(window), WM_ADD, WPARAM(0), LPARAM(0)) }
}

pub fn hide() {
    if let Some(tray) = lock().take() {
        let _ = tray.notify(NIM_DELETE);
    }
}

pub fn set_tooltip(text: &str) {
    if let Some(tray) = &mut *lock()
        && tray.tooltip != text
    {
        text.clone_into(&mut tray.tooltip);
        // Without an icon this fails, and a new icon gets the text.
        let _ = tray.notify(NIM_MODIFY);
    }
}

/// Shows a notification of Windows. `false` if there is no icon that it could belong to.
pub fn tell(notice: &Notice) -> bool {
    let Some(tray) = &mut *lock() else {
        return false;
    };
    let mut data = tray.data();
    data.uFlags |= NIF_INFO;
    data.dwInfoFlags = NIIF_INFO;
    put(&mut data.szInfoTitle, "lil-rusty-screen");
    put(&mut data.szInfo, &notice.text);
    let is_shown = send(NIM_MODIFY, &data).is_ok();
    if is_shown {
        tray.click.clone_from(&notice.click);
    }
    is_shown
}

pub fn open(target: &Target) {
    match target {
        Target::Editor => open_editor(),
        Target::Page(address) => {
            // SAFETY: the texts outlive the call.
            let result = unsafe {
                let address = HSTRING::from(address);
                ShellExecuteW(None, w!("open"), &address, None, None, SW_SHOWNORMAL)
            };
            // Up to 32 it is an error.
            if result.0 as usize <= 32 {
                log::line(&format!("warning: cannot open {address}"));
            }
        }
        Target::Nothing => {}
    }
}

pub fn has_editor() -> bool {
    editor().is_some()
}

/// The state in one line that fits a tooltip. Files are named relative to `root`.
pub fn tooltip(status: &Status, root: &Path) -> String {
    /// In UTF-16 units; Windows needs one more for the end.
    const LIMIT: usize = 127;
    let theme = match &status.source {
        Source::Saved { theme } => theme,
        Source::Draft => "draft",
    };
    let problems: Vec<_> = status.problems.iter().map(Problem::to_string).collect();
    let problem = (!problems.is_empty()).then(|| {
        let root = format!("{}\\", root.display());
        problems.join("; ").replace(&root, "")
    });
    let state = match (problem, &status.display) {
        (Some(problem), _) => problem,
        (None, DisplayStatus::Dark { .. }) => format!("{theme} (display off)"),
        (None, DisplayStatus::Connected { .. } | DisplayStatus::Waiting) => theme.to_owned(),
        (None, problem) => problem.to_string(),
    };
    let words: Vec<_> = state.split_whitespace().collect();
    let mut text = format!("lil-rusty-screen: {}", words.join(" "));
    if text.encode_utf16().count() > LIMIT {
        let mut units = 0;
        let end = text.char_indices().find(|(_, letter)| {
            units += letter.len_utf16();
            units > LIMIT - 1
        });
        text.truncate(end.map_or(text.len(), |(index, _)| index));
        text.push('…');
    }
    text
}

/// Called by the window for messages it does not know.
pub(crate) fn on_message(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) {
    if message == WM_TRAY {
        match lparam.0 as u32 {
            WM_RBUTTONUP => match ask(window) {
                Ok(Some(item)) => run(item),
                Ok(None) => {}
                Err(error) => log::line(&format!("warning: no menu: {error}")),
            },
            WM_LBUTTONDBLCLK if has_editor() => run(Item::OpenEditor),
            NIN_BALLOONUSERCLICK => {
                let click = lock().as_ref().map(|tray| tray.click.clone());
                open(&click.unwrap_or(Target::Nothing));
            }
            _ => {}
        }
        return;
    }
    if (message, wparam.0) == (WM_TIMER, UPDATES_TIMER) {
        look_later(window, updates::LOOK);
        if let Some(updates) = updates::get() {
            updates.look(SystemTime::now());
        }
        return;
    }
    if message == WM_ADD {
        look_later(window, updates::FIRST_LOOK);
    }
    if let Some(tray) = &mut *lock()
        && (message == tray.taskbar_created
            || message == WM_ADD
            || (message, wparam.0) == (WM_TIMER, TIMER))
    {
        tray.add(window);
    }
    // `tell` takes the lock again.
    if message == WM_ADD
        && let Some(updates) = updates::get()
    {
        updates.started();
    }
}

/// Only the thread of the window can do this.
fn look_later(window: HWND, after: Duration) {
    // SAFETY: the window belongs to this thread. A timer that runs is only set again.
    unsafe { SetTimer(Some(window), UPDATES_TIMER, after.as_millis() as u32, None) };
}

fn lock() -> MutexGuard<'static, Option<Tray>> {
    TRAY.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Tray {
    fn add(&mut self, window: HWND) {
        let mut attempts = std::mem::take(&mut self.attempts);
        let added = attempts.add(|message| self.notify(message));
        self.attempts = attempts;
        // SAFETY: the window belongs to this thread. Starting the timer again only resets it.
        unsafe {
            if added == Added::Later {
                SetTimer(Some(window), TIMER, ATTEMPT_EVERY_MS, None);
            } else {
                let _ = KillTimer(Some(window), TIMER);
            }
        }
        if let Added::Never(error) = added {
            log::line(&format!("warning: no tray icon: {error}"));
        }
    }

    fn notify(&self, message: NOTIFY_ICON_MESSAGE) -> windows::core::Result<()> {
        send(message, &self.data())
    }

    fn data(&self) -> NOTIFYICONDATAW {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: HWND(self.window as *mut _),
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_TRAY,
            hIcon: HICON(self.icon as *mut _),
            ..Default::default()
        };
        put(&mut data.szTip, &self.tooltip);
        data
    }
}

/// Writes what fits. The last unit stays zero.
fn put(units: &mut [u16], text: &str) {
    let last = units.len() - 1;
    for (to, unit) in units[..last].iter_mut().zip(text.encode_utf16()) {
        *to = unit;
    }
}

fn send(message: NOTIFY_ICON_MESSAGE, data: &NOTIFYICONDATAW) -> windows::core::Result<()> {
    // SAFETY: `data` is complete, and its window and icon live as long as the process.
    unsafe { Shell_NotifyIconW(message, data) }
        .as_bool()
        .then_some(())
        .ok_or_else(Error::from_thread)
}

/// The program's own icon, in the size for the taskbar. Public for the test of the monitor: the
/// tests of this library have no icon.
#[doc(hidden)]
pub fn load_icon() -> windows::core::Result<HICON> {
    /// Its number in `lrs-program`.
    const ICON: PCWSTR = PCWSTR(1 as _);
    // SAFETY: a number is a valid name of a resource, and the program is loaded while it runs.
    unsafe {
        let size = GetSystemMetrics(SM_CXSMICON);
        let program = GetModuleHandleW(None)?.into();
        let icon = LoadImageW(Some(program), ICON, IMAGE_ICON, size, size, LR_DEFAULTCOLOR)?;
        Ok(HICON(icon.0))
    }
}

fn menu(is_turned_off: bool, has_editor: bool, updates: Option<updates::Item>) -> Vec<Item> {
    let switch = match is_turned_off {
        true => Item::TurnOn,
        false => Item::TurnOff,
    };
    let editor = has_editor.then_some(Item::OpenEditor);
    let updates = updates.map(|item| [Item::Separator, Item::Updates(item)]);
    editor
        .into_iter()
        .chain([switch])
        .chain(updates.into_iter().flatten())
        .chain([Item::Separator, Item::Exit])
        .collect()
}

/// Shows the menu at the mouse and waits for a choice.
fn ask(window: HWND) -> windows::core::Result<Option<Item>> {
    let updates = updates::get().map(|updates| updates.item());
    let items = menu(session::is_turned_off(), has_editor(), updates);
    // SAFETY: the window belongs to this thread, and the menu is destroyed at the end.
    unsafe {
        let popup = CreatePopupMenu()?;
        for (index, item) in items.iter().enumerate() {
            let flags = match item {
                Item::Separator => MF_SEPARATOR,
                Item::Updates(updates::Item::Checking | updates::Item::Downloading(_)) => {
                    MF_STRING | MF_GRAYED
                }
                _ => MF_STRING,
            };
            // Zero means that nothing was chosen.
            AppendMenuW(popup, flags, index + 1, &HSTRING::from(label(*item)))?;
        }
        let mut mouse = POINT::default();
        GetCursorPos(&mut mouse)?;
        // Otherwise the menu stays after a click elsewhere.
        let _ = SetForegroundWindow(window);
        let flags = (TPM_RETURNCMD | TPM_NONOTIFY).0;
        let chosen = TrackPopupMenuEx(popup, flags, mouse.x, mouse.y, window, None).0 as usize;
        // Windows asks for this message, or the next menu may close at once.
        let _ = PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(popup);
        Ok(chosen.checked_sub(1).map(|index| items[index]))
    }
}

fn label(item: Item) -> String {
    match item {
        Item::OpenEditor => "Open editor".into(),
        Item::TurnOff => "Turn display off".into(),
        Item::TurnOn => "Turn display on".into(),
        Item::Updates(updates::Item::Check) => "Check for updates".into(),
        Item::Updates(updates::Item::Checking) => "Checking for updates".into(),
        Item::Updates(updates::Item::Update(version)) => format!("Update to {version}"),
        Item::Updates(updates::Item::Get(version)) => format!("Get {version}"),
        Item::Updates(updates::Item::Downloading(version)) => format!("Downloading {version}"),
        Item::Separator => String::new(),
        Item::Exit => "Exit".into(),
    }
}

fn open_editor() {
    // Both programs know the same arguments, such as `--data`.
    let arguments = std::env::args_os().skip(1);
    let started = editor().map(|editor| Command::new(editor).args(arguments).spawn());
    if let Some(Err(error)) = started {
        log::line(&format!("warning: cannot open the editor: {error}"));
    }
}

fn run(item: Item) {
    match item {
        Item::OpenEditor => open_editor(),
        Item::Updates(item) => {
            // The thread of the errand goes on without us.
            let _ = match (item, updates::get()) {
                (updates::Item::Check, Some(updates)) => updates.check_now(),
                (_, Some(updates)) => updates.update(),
                (_, None) => None,
            };
        }
        Item::Separator => {}
        Item::TurnOff => session::set(DarkReason::TurnedOff, true),
        Item::TurnOn => session::set(DarkReason::TurnedOff, false),
        Item::Exit => stop::request(),
    }
}

/// The editor next to this program.
fn editor() -> Option<PathBuf> {
    let editor = std::env::current_exe().ok()?.with_file_name(EDITOR);
    editor.exists().then_some(editor)
}

#[cfg(test)]
mod tests {
    use lrs_update::Version;

    use super::*;

    fn status(theme: &str, display: &DisplayStatus, problem: Option<&str>) -> Status {
        Status {
            display: display.clone(),
            source: Source::Saved {
                theme: theme.into(),
            },
            wanted: 1,
            shown: None,
            problems: problem
                .map(|text| text.to_owned().into())
                .into_iter()
                .collect(),
        }
    }

    #[test]
    fn the_tooltip_is_one_short_line() {
        let connected = DisplayStatus::Connected {
            model: "M".into(),
            port: "COM4".into(),
        };
        let dark = DisplayStatus::Dark {
            reasons: vec![DarkReason::Locked],
        };
        let failed = DisplayStatus::Failed {
            message: "it broke".into(),
        };
        for (display, problem, expected) in [
            (&connected, None, "lil-rusty-screen: mine"),
            (&DisplayStatus::Waiting, None, "lil-rusty-screen: mine"),
            (&dark, None, "lil-rusty-screen: mine (display off)"),
            (&failed, None, "lil-rusty-screen: it broke"),
            (
                &failed,
                Some("C:\\data\\a.toml:2: b"),
                "lil-rusty-screen: a.toml:2: b",
            ),
            (&dark, Some("a\r\n  b"), "lil-rusty-screen: a b"),
        ] {
            assert_eq!(
                tooltip(&status("mine", display, problem), Path::new("C:\\data")),
                expected
            );
        }

        let mut draft = status("", &connected, None);
        draft.source = Source::Draft;
        let root = Path::new("C:\\data");
        assert_eq!(tooltip(&draft, root), "lil-rusty-screen: draft");

        for start in ["", "x"] {
            let long = format!("{start}{}", "Я\n😀".repeat(100));
            let text = tooltip(&status("mine", &connected, Some(&long)), root);
            let units = text.encode_utf16().count();
            assert!((126..=127).contains(&units), "{units}");
            assert!(text.ends_with('…') && !text.contains('\n'), "{text}");
        }
        let exact = "x".repeat(127 - "lil-rusty-screen: ".len());
        assert!(tooltip(&status("mine", &connected, Some(&exact)), root).ends_with("xx"));
    }

    #[test]
    fn the_menu_follows_the_state() {
        let labels = |items: Vec<Item>| items.into_iter().map(label).collect::<Vec<_>>();
        assert_eq!(
            labels(menu(true, false, None)),
            ["Turn display on", "", "Exit"]
        );
        let version = Version([0, 2, 0]);
        for (item, text) in [
            (updates::Item::Check, "Check for updates"),
            (updates::Item::Checking, "Checking for updates"),
            (updates::Item::Update(version), "Update to 0.2.0"),
            (updates::Item::Get(version), "Get 0.2.0"),
            (updates::Item::Downloading(version), "Downloading 0.2.0"),
        ] {
            let expected = ["Open editor", "Turn display off", "", text, "", "Exit"];
            assert_eq!(labels(menu(false, true, Some(item))), expected);
        }
    }

    #[test]
    fn a_long_text_keeps_its_end() {
        let mut units = [0; 5];
        put(&mut units, "abcdefg");
        assert_eq!(units, [97, 98, 99, 100, 0]);
    }

    #[test]
    fn a_busy_explorer_is_asked_again() {
        let busy = |_| Err(Error::empty());
        let mut attempts = Attempts::default();
        for _ in 0..3 {
            assert_eq!(attempts.add(busy), Added::Later);
        }
        assert_eq!(attempts.add(|_| Ok(())), Added::Yes);

        // Explorer can add the icon and still answer too late.
        let only_modify = |message| match message {
            NIM_MODIFY => Ok(()),
            _ => Err(Error::empty()),
        };
        assert_eq!(attempts.add(only_modify), Added::Yes);

        for _ in 1..ATTEMPTS {
            assert_eq!(attempts.add(busy), Added::Later);
        }
        assert!(matches!(attempts.add(busy), Added::Never(_)));
        // A new taskbar gets as many attempts.
        assert_eq!(attempts.add(busy), Added::Later);
    }
}
