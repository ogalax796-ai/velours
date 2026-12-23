//! The small icon next to the clock. Closing the window only hides it: the sound carries on, and
//! this icon brings the window back or really quits.
use crate::engine::Res;
use eframe::egui::{Context, Id, ViewportCommand};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering::Relaxed};
use std::sync::OnceLock;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_NONE, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

/// Set once the user, or an update, really wants to leave.
pub static LEAVING: AtomicBool = AtomicBool::new(false);
static WINDOW: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
static CONTEXT: OnceLock<Context> = OnceLock::new();

const FROM_ICON: u32 = WM_APP + 1;
/// Sent by a second copy of the app: the user is looking for the window.
const SHOW: u32 = WM_APP + 2;
const OPEN: usize = 1;
const QUIT: usize = 2;

fn class() -> HSTRING {
    crate::instance().into()
}

/// Whether the window is out of sight, with only the icon left.
pub fn hidden(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp(Id::unique("hidden"))).unwrap_or(false)
}
pub fn hide(ctx: &Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(Id::unique("hidden"), on));
}

pub fn show() {
    if let Some(ctx) = CONTEXT.get() {
        hide(ctx, false);
        for command in [ViewportCommand::Visible(true), ViewportCommand::Minimized(false), ViewportCommand::Focus] {
            ctx.send_viewport_cmd(command);
        }
        ctx.request_repaint();
    }
}

pub fn quit(ctx: &Context) {
    LEAVING.store(true, Relaxed);
    ctx.send_viewport_cmd(ViewportCommand::Close);
    ctx.request_repaint();
}

/// The window may only hide if there is an icon to bring it back.
pub fn ready() -> bool {
    WINDOW.load(Relaxed) != 0
}

fn icon(window: HWND) -> NOTIFYICONDATAW {
    let mut data = NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: window, uID: 1, ..Default::default() };
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    data.uCallbackMessage = FROM_ICON;
    write(&mut data.szTip, "Velours est en route");
    // The icon embedded in the .exe, drawn for this size.
    data.hIcon = unsafe {
        let [w, h] = [SM_CXSMICON, SM_CYSMICON].map(|m| GetSystemMetrics(m));
        GetModuleHandleW(None).and_then(|m| LoadImageW(Some(m.into()), PCWSTR(1 as _), IMAGE_ICON, w, h, LR_SHARED)).map(|i| HICON(i.0)).unwrap_or_default()
    };
    data
}
fn write(to: &mut [u16], text: &str) {
    let room = to.len() - 1;
    to.iter_mut().zip(text.encode_utf16().take(room)).for_each(|(a, b)| *a = b);
}

/// Told once: a window that vanishes on closing is otherwise a mystery.
pub fn explain() {
    let mut data = icon(HWND(WINDOW.load(Relaxed) as _));
    data.uFlags |= NIF_INFO;
    data.dwInfoFlags = NIIF_NONE;
    write(&mut data.szInfoTitle, "Velours reste en route");
    write(&mut data.szInfo, "Ta voix et ton casque restent réglés. Clique sur l'icône près de l'heure pour le rouvrir, clic droit pour quitter.");
    let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
}

extern "system" fn on_message(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match (message, l.0 as u32, w.0) {
        (FROM_ICON, WM_LBUTTONUP | NIN_BALLOONUSERCLICK, _) | (SHOW, ..) | (WM_COMMAND, _, OPEN) => show(),
        (FROM_ICON, WM_RBUTTONUP, _) => menu(window),
        (WM_COMMAND, _, QUIT) => {
            if let Some(ctx) = CONTEXT.get() {
                quit(ctx);
            }
        }
        (WM_CLOSE, ..) => unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &icon(window));
            PostQuitMessage(0);
        },
        (WM_TIMER, ..) => add(window),
        // Explorer restarted: every icon has to be put back.
        (m, ..) if m != 0 && m == TASKBAR_CREATED.load(Relaxed) => add(window),
        _ => return unsafe { DefWindowProcW(window, message, w, l) },
    }
    LRESULT(0)
}
const NIN_BALLOONUSERCLICK: u32 = WM_USER + 5;

fn menu(window: HWND) {
    let open = || -> windows::core::Result<()> {
        unsafe {
            let menu = CreatePopupMenu()?;
            AppendMenuW(menu, MF_STRING, OPEN, w!("Ouvrir Velours"))?;
            AppendMenuW(menu, MF_STRING, QUIT, w!("Quitter"))?;
            let mut at = POINT::default();
            GetCursorPos(&mut at)?;
            // Without this the menu stays open when clicking elsewhere.
            let _ = SetForegroundWindow(window);
            let _ = TrackPopupMenu(menu, TPM_RIGHTBUTTON, at.x, at.y, None, window, None);
            DestroyMenu(menu)
        }
    };
    let _ = open();
}

/// When the session opens, the taskbar may not be there yet: this tries again every second.
fn add(window: HWND) {
    unsafe {
        if Shell_NotifyIconW(NIM_ADD, &icon(window)).as_bool() {
            WINDOW.store(window.0 as isize, Relaxed);
            let _ = KillTimer(Some(window), 1);
        } else {
            SetTimer(Some(window), 1, 1000, None);
        }
    }
}

/// Starts the icon, on its own thread since it needs its own message loop.
pub fn start(ctx: &Context) {
    let _ = CONTEXT.set(ctx.clone());
    std::thread::spawn(|| {
        let run = || -> Res<()> {
            unsafe {
                let class = class();
                let module = GetModuleHandleW(None)?;
                let kind = WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: module.into(), lpszClassName: PCWSTR(class.as_ptr()), ..Default::default() };
                RegisterClassW(&kind);
                TASKBAR_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")), Relaxed);
                let window = CreateWindowExW(WINDOW_EX_STYLE(0), &class, &HSTRING::from(crate::update::VERSION), WINDOW_STYLE(0), 0, 0, 0, 0, None, None, Some(module.into()), None)?;
                add(window);
                let mut message = MSG::default();
                while GetMessageW(&mut message, None, 0, 0).as_bool() {
                    DispatchMessageW(&message);
                }
            }
            Ok(())
        };
        let _ = run();
        WINDOW.store(0, Relaxed);
    });
}

/// Where Windows keeps the programs it starts with the session.
const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
/// Starts without its window.
pub const DISCREET: &str = "--discret";

fn start_command() -> Vec<u16> {
    let exe = std::env::current_exe().unwrap_or_default();
    format!("\"{}\" {DISCREET}\0", exe.display()).encode_utf16().collect()
}

/// Whether this very file starts with Windows.
pub fn starts_with_windows() -> bool {
    let (mut kept, mut size) = ([0u16; 1024], 2048);
    let read = unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, w!("Velours"), RRF_RT_REG_SZ, None, Some(kept.as_mut_ptr() as _), Some(&mut size)) };
    read.is_ok() && kept.starts_with(&start_command())
}
pub fn start_with_windows(on: bool) {
    let command = start_command();
    let _ = unsafe {
        if on {
            RegSetKeyValueW(HKEY_CURRENT_USER, RUN, w!("Velours"), REG_SZ.0, Some(command.as_ptr() as _), command.len() as u32 * 2)
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, w!("Velours"))
        }
    };
}

pub fn remove() {
    let window = HWND(WINDOW.load(Relaxed) as _);
    if ready() {
        unsafe { SendMessageW(window, WM_CLOSE, None, None) };
    }
}

/// Asks the copy that is already running to leave if it is another version: the one just opened
/// is the one wanted. Copies before 0.5.1 do not carry their version, so they leave too.
pub fn replace_the_other() -> bool {
    unsafe {
        let Ok(window) = FindWindowW(&class(), None) else { return false };
        let mut title = [0; 32];
        let n = GetWindowTextW(window, &mut title) as usize;
        String::from_utf16_lossy(&title[..n]) != crate::update::VERSION
            && PostMessageW(Some(window), WM_COMMAND, WPARAM(QUIT), LPARAM(0)).is_ok()
    }
}

/// Asks the copy that is already running to show its window.
pub fn wake_the_other() {
    unsafe {
        if let Ok(window) = FindWindowW(&class(), None) {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            let _ = PostMessageW(Some(window), SHOW, WPARAM(0), LPARAM(0));
        }
    }
}
