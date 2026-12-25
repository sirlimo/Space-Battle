//! The launcher's window: a title, a line of text and a progress bar, drawn with GDI.

use std::ptr::{null, null_mut};
use std::sync::Mutex;
use std::time::Duration;

use launcher::Step;
use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WIDTH: i32 = 480;
const HEIGHT: i32 = 240;

const NIGHT: COLORREF = rgb(9, 13, 26);
const TROUGH: COLORREF = rgb(30, 40, 66);
const CYAN: COLORREF = rgb(90, 200, 255);
const WHITE: COLORREF = rgb(235, 242, 255);
const GREY: COLORREF = rgb(150, 165, 195);

const fn rgb(r: u32, g: u32, b: u32) -> COLORREF {
    r | g << 8 | b << 16
}

struct View {
    text: String,
    detail: String,
    progress: f32,
    /// Nothing is running: a click tries again.
    failed: bool,
    done: bool,
}

static VIEW: Mutex<View> =
    Mutex::new(View { text: String::new(), detail: String::new(), progress: 0.0, failed: false, done: false });

fn show(text: impl Into<String>, detail: impl Into<String>, progress: f32) {
    let mut view = VIEW.lock().unwrap();
    (view.text, view.detail, view.progress) = (text.into(), detail.into(), progress);
}

fn show_step(step: Step) {
    let mb = |bytes: u64| format!("{:.1}", bytes as f64 / 1e6).replace('.', ",");
    match step {
        Step::Checking => show("Recherche d'une nouvelle version…", "", 0.0),
        Step::Downloading(version, received, total) => show(
            format!("Téléchargement de la version {version}"),
            format!("{} sur {} Mo", mb(received), mb(total)),
            received as f32 / total.max(1) as f32,
        ),
        Step::Installing(version) => show(format!("Installation de la version {version}…"), "", 1.0),
    }
}

fn work() {
    let result = (|| {
        let launcher = crate::launcher().ok_or("Le dossier des applications de Windows est introuvable.")?;
        let lock = launcher.lock().map_err(|e| format!("Écriture impossible sur le disque : {e}"))?;
        let _lock = lock.ok_or("Le lanceur est déjà ouvert dans une autre fenêtre.")?;
        let ready = launcher.prepare(show_step)?;
        show(format!("Démarrage de la version {}…", ready.version), ready.warning.as_deref().unwrap_or(""), 1.0);
        if ready.warning.is_some() {
            std::thread::sleep(Duration::from_secs(4));
        }
        crate::start(&ready)
    })();
    match result {
        Ok(()) => VIEW.lock().unwrap().done = true,
        Err(message) => {
            show(message, "Clique ici pour réessayer.", 0.0);
            VIEW.lock().unwrap().failed = true;
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub fn run() {
    std::thread::spawn(work);
    // SAFETY: plain Win32 calls on one thread; the strings outlive the calls that read them.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let (name, title) = (wide("SpaceBattleLauncher"), wide("Space Battle"));
        let instance = GetModuleHandleW(null());
        // winresource gives the icon the number 1.
        let icon = LoadIconW(instance, 1 as *const u16);
        let class = WNDCLASSW {
            lpfnWndProc: Some(message),
            hInstance: instance,
            hIcon: icon,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: name.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassW(&class);
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let dpi = GetDpiForSystem();
        let mut area = RECT { left: 0, top: 0, right: scale(WIDTH, dpi), bottom: scale(HEIGHT, dpi) };
        AdjustWindowRectExForDpi(&mut area, style, 0, 0, dpi);
        let (w, h) = (area.right - area.left, area.bottom - area.top);
        let (x, y) = ((GetSystemMetrics(SM_CXSCREEN) - w) / 2, (GetSystemMetrics(SM_CYSCREEN) - h) / 2);
        let window = CreateWindowExW(0, name.as_ptr(), title.as_ptr(), style | WS_VISIBLE, x, y, w, h, null_mut(), null_mut(), instance, null());
        SetTimer(window, 1, 50, None);
        let mut event = std::mem::zeroed();
        while GetMessageW(&mut event, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&event);
        }
    }
}

fn scale(length: i32, dpi: u32) -> i32 {
    length * dpi as i32 / 96
}

unsafe extern "system" fn message(window: HWND, kind: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match kind {
            WM_TIMER => {
                if VIEW.lock().unwrap().done {
                    DestroyWindow(window);
                } else {
                    InvalidateRect(window, null(), 0);
                }
            }
            WM_LBUTTONUP => {
                if std::mem::take(&mut VIEW.lock().unwrap().failed) {
                    std::thread::spawn(work);
                }
            }
            WM_PAINT => paint(window),
            WM_ERASEBKGND => return 1,
            WM_DESTROY => PostQuitMessage(0),
            _ => return DefWindowProcW(window, kind, w, l),
        }
        0
    }
}

unsafe fn paint(window: HWND) {
    unsafe {
        let mut state = std::mem::zeroed();
        let screen = BeginPaint(window, &mut state);
        let mut area = std::mem::zeroed();
        GetClientRect(window, &mut area);
        // Drawn aside then copied at once, so that it does not flicker.
        let canvas = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, area.right, area.bottom);
        let before = SelectObject(canvas, bitmap);
        let px = |length| scale(length, GetDpiForWindow(window));
        let (left, right) = (px(32), area.right - px(32));

        fill(canvas, area, NIGHT);
        for i in 0..70 {
            // Scattered but always the same.
            let (x, y) = (i * i * 7919 % 1009 * area.right / 1009, i * i * i * 6271 % 997 * area.bottom / 997);
            let light = 45 + (i as u32 * 37) % 90;
            let size = px(1 + (i % 9 == 0) as i32);
            fill(canvas, RECT { left: x, top: y, right: x + size, bottom: y + size }, rgb(light, light, light + 30));
        }
        SetBkMode(canvas, TRANSPARENT as i32);
        let view = VIEW.lock().unwrap();
        let line = |top, bottom| RECT { left, top: px(top), right, bottom: px(bottom) };
        write(canvas, "SPACE BATTLE", line(26, 70), px(34), true, WHITE);
        // An error can be long; it takes the place of the bar.
        let bottom = if view.failed { 198 } else { 128 };
        write(canvas, &view.text, line(84, bottom), px(17), false, WHITE);
        if !view.failed {
            fill(canvas, line(134, 142), TROUGH);
            let end = left + ((right - left) as f32 * view.progress.clamp(0.0, 1.0)) as i32;
            fill(canvas, RECT { right: end, ..line(134, 142) }, CYAN);
        }
        write(canvas, &view.detail, if view.failed { line(204, 230) } else { line(152, 230) }, px(15), false, if view.failed { CYAN } else { GREY });

        BitBlt(screen, 0, 0, area.right, area.bottom, canvas, 0, 0, SRCCOPY);
        SelectObject(canvas, before);
        DeleteObject(bitmap);
        DeleteDC(canvas);
        EndPaint(window, &state);
    }
}

unsafe fn fill(canvas: HDC, area: RECT, color: COLORREF) {
    unsafe {
        let brush = CreateSolidBrush(color);
        FillRect(canvas, &area, brush);
        DeleteObject(brush);
    }
}

unsafe fn write(canvas: HDC, text: &str, mut area: RECT, height: i32, bold: bool, color: COLORREF) {
    unsafe {
        let weight = if bold { FW_BOLD } else { FW_NORMAL } as i32;
        let face = wide("Segoe UI");
        let (charset, quality) = (DEFAULT_CHARSET as u32, CLEARTYPE_QUALITY as u32);
        let font = CreateFontW(-height, 0, 0, 0, weight, 0, 0, 0, charset, 0, 0, quality, 0, face.as_ptr());
        let before = SelectObject(canvas, font);
        SetTextColor(canvas, color);
        let text = wide(text);
        DrawTextW(canvas, text.as_ptr(), -1, &mut area, DT_LEFT | DT_WORDBREAK | DT_NOPREFIX);
        SelectObject(canvas, before);
        DeleteObject(font);
    }
}
