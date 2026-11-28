//! Windows notifications through a notification-area icon (`Shell_NotifyIconW`).
//!
//! A thread owns a never-shown window and the icon; `deliver` hands it a title and body and wakes
//! it with a posted message, and it raises the balloon (shown as a toast and kept in Action Center).
//! No sound is requested: the app plays its own alert sound.

use super::macos_notifications::Notifier;
use crate::model::alert::AlertNotificationPermission;
use crate::model::alert::notification::NotificationContent;
use std::cell::RefCell;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_LARGE_ICON, NIIF_NOSOUND, NIIF_USER, NIM_ADD,
    NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NOTIFYICON_VERSION_4, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, IDI_APPLICATION,
    IMAGE_ICON, LR_DEFAULTSIZE, LoadIconW, LoadImageW, MSG, PostMessageW, PostQuitMessage,
    RegisterClassW, RegisterWindowMessageW, TranslateMessage, WM_APP, WM_CLOSE, WM_DESTROY,
    WNDCLASSW,
};

const WM_DELIVER: u32 = WM_APP + 1;
const WM_TRAY: u32 = WM_APP + 2;
/// `NIN_BALLOONUSERCLICK` (`WM_USER + 5`): the user clicked the balloon's text.
const NIN_BALLOONUSERCLICK: u32 = 0x400 + 5;
const ICON_ID: u32 = 1;
/// Resource id `winresource::set_icon` gives the first icon (`build.rs`).
const APP_ICON_RESOURCE: usize = 1;
const REPLY_TIMEOUT: Duration = Duration::from_secs(2);

struct Request {
    title: String,
    body: String,
    /// The price alert behind the balloon, if any.
    alert_id: Option<String>,
    reply: Sender<Result<(), String>>,
}

/// State the window procedure needs; it lives on the notification thread only.
struct ThreadState {
    requests: Receiver<Request>,
    taskbar_created: u32,
    icon: windows_sys::Win32::UI::WindowsAndMessaging::HICON,
    /// The alert of the balloon shown last; a click on a balloon belongs to it.
    last_alert: Option<String>,
    clicked: Arc<Mutex<Vec<String>>>,
}

thread_local! {
    static STATE: RefCell<Option<ThreadState>> = const { RefCell::new(None) };
}

pub struct WindowsNotifier {
    clicked: Arc<Mutex<Vec<String>>>,
    requests: Mutex<Sender<Request>>,
    window: usize,
    thread: Mutex<Option<JoinHandle<()>>>,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// `text` as UTF-16 cut to at most `max_units` units on a character boundary, ending in an
/// ellipsis when cut, NUL-terminated (at most `max_units + 1` units).
pub(crate) fn clip_utf16(text: &str, max_units: usize) -> Vec<u16> {
    let all: Vec<u16> = text.encode_utf16().collect();
    let mut out: Vec<u16> = if all.len() <= max_units {
        all
    } else {
        let budget = max_units.saturating_sub(1);
        let mut used = 0;
        let mut kept = Vec::new();
        for ch in text.chars() {
            let len = ch.len_utf16();
            if used + len > budget {
                break;
            }
            used += len;
            let mut buf = [0u16; 2];
            kept.extend_from_slice(ch.encode_utf16(&mut buf));
        }
        kept.push(0x2026);
        kept
    };
    out.push(0);
    out
}

fn copy_into(dest: &mut [u16], text: &str) {
    let clipped = clip_utf16(text, dest.len() - 1);
    dest[..clipped.len()].copy_from_slice(&clipped);
}

fn os_error(step: &str) -> String {
    format!("{step}: {}", std::io::Error::last_os_error())
}

fn base_data(hwnd: HWND) -> NOTIFYICONDATAW {
    // SAFETY: NOTIFYICONDATAW is plain data; all-zero is a valid empty value.
    let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd;
    data.uID = ICON_ID;
    data
}

fn add_icon(
    hwnd: HWND,
    icon: windows_sys::Win32::UI::WindowsAndMessaging::HICON,
) -> Result<(), String> {
    let mut data = base_data(hwnd);
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    data.uCallbackMessage = WM_TRAY;
    data.hIcon = icon;
    copy_into(&mut data.szTip, "DegenView");
    // SAFETY: `data` is fully initialised and outlives the call.
    if unsafe { Shell_NotifyIconW(NIM_ADD, &data) } == 0 {
        return Err(os_error("Adding the notification icon failed"));
    }
    let mut version = base_data(hwnd);
    version.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    // SAFETY: as above.
    unsafe { Shell_NotifyIconW(NIM_SETVERSION, &version) };
    Ok(())
}

fn raise_balloon(
    hwnd: HWND,
    icon: windows_sys::Win32::UI::WindowsAndMessaging::HICON,
    title: &str,
    body: &str,
) -> Result<(), String> {
    let mut data = base_data(hwnd);
    data.uFlags = NIF_INFO;
    data.dwInfoFlags = NIIF_USER | NIIF_LARGE_ICON | NIIF_NOSOUND;
    data.hBalloonIcon = icon;
    copy_into(&mut data.szInfoTitle, title);
    copy_into(&mut data.szInfo, body);
    // SAFETY: `data` is fully initialised and outlives the call.
    if unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) } == 0 {
        Err(os_error("Windows refused the notification"))
    } else {
        Ok(())
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_DELIVER => {
            STATE.with(|state| {
                if let Some(state) = state.borrow_mut().as_mut() {
                    while let Ok(request) = state.requests.try_recv() {
                        let outcome =
                            raise_balloon(hwnd, state.icon, &request.title, &request.body);
                        if outcome.is_ok() {
                            state.last_alert = request.alert_id;
                        }
                        let _ = request.reply.send(outcome);
                    }
                }
            });
            0
        }
        WM_TRAY => {
            if (lparam as u32 & 0xFFFF) == NIN_BALLOONUSERCLICK {
                STATE.with(|state| {
                    if let Some(state) = state.borrow().as_ref()
                        && let Some(id) = &state.last_alert
                        && let Ok(mut clicked) = state.clicked.lock()
                    {
                        clicked.push(id.clone());
                    }
                });
            }
            0
        }
        WM_CLOSE => {
            let data = base_data(hwnd);
            // SAFETY: valid data for our own icon.
            unsafe {
                Shell_NotifyIconW(NIM_DELETE, &data);
                DestroyWindow(hwnd);
            }
            0
        }
        WM_DESTROY => {
            // SAFETY: ends this thread's message loop.
            unsafe { PostQuitMessage(0) };
            0
        }
        other => {
            let rebuilt = STATE.with(|state| {
                state
                    .borrow()
                    .as_ref()
                    .filter(|state| state.taskbar_created != 0 && other == state.taskbar_created)
                    .map(|state| state.icon)
            });
            if let Some(icon) = rebuilt {
                // Explorer restarted: its notification area is empty again.
                let _ = add_icon(hwnd, icon);
                return 0;
            }
            // SAFETY: forwards the arguments this procedure received.
            unsafe { DefWindowProcW(hwnd, other, wparam, lparam) }
        }
    }
}

fn run_thread(
    requests: Receiver<Request>,
    clicked: Arc<Mutex<Vec<String>>>,
    ready: Sender<Result<usize, String>>,
) {
    // SAFETY: plain Win32 calls on this thread; every pointer outlives its call.
    unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        let class_name = wide("DegenViewNotify");
        let class = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(window_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: module,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class_name.as_ptr(),
        };
        // A class that already exists (a second notifier) is fine: the procedure is the same.
        RegisterClassW(&class);
        let title = wide("DegenView notifications");
        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            module,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            let _ = ready.send(Err(os_error("Creating the notification window failed")));
            return;
        }
        let mut icon = LoadImageW(
            module,
            APP_ICON_RESOURCE as *const u16,
            IMAGE_ICON,
            0,
            0,
            LR_DEFAULTSIZE,
        );
        if icon.is_null() {
            icon = LoadIconW(std::ptr::null_mut(), IDI_APPLICATION);
        }
        let taskbar_created = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
        STATE.with(|state| {
            *state.borrow_mut() = Some(ThreadState {
                requests,
                taskbar_created,
                icon,
                last_alert: None,
                clicked,
            });
        });
        if let Err(error) = add_icon(hwnd, icon) {
            DestroyWindow(hwnd);
            let _ = ready.send(Err(error));
            return;
        }
        let _ = ready.send(Ok(hwnd as usize));
        let mut message: MSG = std::mem::zeroed();
        while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

impl WindowsNotifier {
    pub fn start() -> Result<Self, String> {
        let (sender, requests) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let clicked = Arc::new(Mutex::new(Vec::new()));
        let thread_clicked = Arc::clone(&clicked);
        let thread = std::thread::Builder::new()
            .name("degenview-notify".into())
            .spawn(move || run_thread(requests, thread_clicked, ready_tx))
            .map_err(|error| format!("Starting the notification thread failed: {error}"))?;
        let window = match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(window)) => window,
            Ok(Err(error)) => {
                let _ = thread.join();
                return Err(error);
            }
            Err(_) => return Err("Windows did not set up the notification icon".to_owned()),
        };
        Ok(Self {
            clicked,
            requests: Mutex::new(sender),
            window,
            thread: Mutex::new(Some(thread)),
        })
    }
}

impl Notifier for WindowsNotifier {
    fn deliver(&self, content: &NotificationContent) -> Result<(), String> {
        let (reply, answer) = mpsc::channel();
        {
            let requests = self
                .requests
                .lock()
                .map_err(|_| "Notifier is gone".to_owned())?;
            requests
                .send(Request {
                    title: content.title.clone(),
                    body: content.body.clone(),
                    alert_id: content
                        .user_info
                        .iter()
                        .find(|(key, _)| key == "alertID")
                        .map(|(_, id)| id.clone()),
                    reply,
                })
                .map_err(|_| "Notifier is gone".to_owned())?;
        }
        // SAFETY: posts a plain message to our own window; a dead window just fails.
        if unsafe { PostMessageW(self.window as HWND, WM_DELIVER, 0, 0) } == 0 {
            return Err(os_error("Waking the notification thread failed"));
        }
        answer
            .recv_timeout(REPLY_TIMEOUT)
            .map_err(|_| "Windows did not answer".to_owned())?
    }

    fn permission(&self) -> AlertNotificationPermission {
        AlertNotificationPermission::Authorized
    }

    fn take_clicked(&self) -> Vec<String> {
        self.clicked
            .lock()
            .map(|mut clicked| std::mem::take(&mut *clicked))
            .unwrap_or_default()
    }
}

impl Drop for WindowsNotifier {
    fn drop(&mut self) {
        // SAFETY: asks our own window to remove the icon and quit.
        unsafe { PostMessageW(self.window as HWND, WM_CLOSE, 0, 0) };
        if let Some(thread) = self.thread.lock().ok().and_then(|mut thread| thread.take()) {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(units: &[u16]) -> String {
        String::from_utf16_lossy(&units[..units.len() - 1])
    }

    #[test]
    fn short_text_is_unchanged_and_terminated() {
        let units = clip_utf16("Reached $70,000", 255);
        assert_eq!(text(&units), "Reached $70,000");
        assert_eq!(units.last(), Some(&0));
    }

    #[test]
    fn long_text_is_cut_with_an_ellipsis() {
        let units = clip_utf16(&"x".repeat(300), 255);
        assert!(units.len() <= 256);
        assert_eq!(units[units.len() - 2], 0x2026);
        assert_eq!(units.last(), Some(&0));
    }

    #[test]
    fn a_surrogate_pair_is_not_split() {
        let source = format!("{}{}", "a".repeat(253), "😀😀");
        let units = clip_utf16(&source, 255);
        assert!(units.len() <= 256);
        let decoded = String::from_utf16(&units[..units.len() - 1]).expect("valid UTF-16");
        assert!(decoded.ends_with('\u{2026}'));
    }

    #[test]
    #[ignore = "raises a real Windows toast"]
    fn posts_one_balloon() {
        let notifier = WindowsNotifier::start().expect("icon added");
        let content = NotificationContent {
            title: "DegenView test".into(),
            body: "Reached $70,000.00".into(),
            identifier: "1".into(),
            sound: false,
            user_info: Vec::new(),
        };
        assert_eq!(notifier.deliver(&content), Ok(()));
        std::thread::sleep(Duration::from_secs(2));
    }
}
