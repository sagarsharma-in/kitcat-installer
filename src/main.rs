#![windows_subsystem = "windows"]

use std::env;
use std::ffi::c_void;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::mem::{size_of, zeroed};
use std::process::Command;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateFontW, DeleteObject, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, COLOR_WINDOW,
    DEFAULT_CHARSET, DEFAULT_PITCH, FF_DONTCARE, FW_NORMAL, FW_SEMIBOLD, HBRUSH, HFONT,
    OUT_DEFAULT_PRECIS,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{
    InitCommonControlsEx, ICC_PROGRESS_CLASS, INITCOMMONCONTROLSEX, PBM_SETPOS, PBM_SETRANGE32,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRect, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetMessageW, GetSystemMetrics, LoadCursorW, LoadIconW, PostMessageW,
    PostQuitMessage, RegisterClassW, SendMessageW, SetWindowPos, SetWindowTextW, ShowWindow,
    TranslateMessage, BS_PUSHBUTTON, ES_AUTOVSCROLL, ES_MULTILINE, ES_READONLY, HMENU, IDC_ARROW,
    MSG, SM_CXSCREEN, SM_CYSCREEN, SWP_NOMOVE, SWP_NOZORDER, SW_HIDE, SW_SHOW,
    WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_SETFONT, WM_USER, WNDCLASSW, WS_BORDER, WS_CAPTION,
    WS_CHILD, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};

const BASE_URL: &str = "https://www.sagarsharma.in/downloads";
const CLIENT_W: i32 = 460;
const CLIENT_H_COMPACT: i32 = 152;
const CLIENT_H_EXPANDED: i32 = 330;

const ID_BTN_DETAILS: u16 = 101;
const ID_BTN_ACTION: u16 = 102;
const WM_UPDATE_UI: u32 = WM_USER + 1;
const SS_LEFT: u32 = 0x0000;
const SS_RIGHT: u32 = 0x0002;

#[derive(Clone, PartialEq)]
enum AppStatus {
    Waiting,
    Downloading(f32),
    Installing,
    Done,
    Failed(String),
    Cancelled,
}

struct AppItem {
    slug: String,
    status: AppStatus,
}

struct SharedState {
    items: Vec<AppItem>,
    headline: String,
    overall_progress: f32,
    finished: bool,
    had_errors: bool,
}

struct UiContext {
    state: Arc<Mutex<SharedState>>,
    cancel: Arc<AtomicBool>,
    expanded: Mutex<bool>,
    hwnd_headline: isize,
    hwnd_progress: isize,
    hwnd_btn_details: isize,
    hwnd_btn_action: isize,
    hwnd_details: isize,
}

static UI: OnceLock<UiContext> = OnceLock::new();

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn parse_apps_from_exe_name() -> Vec<String> {
    let exe_path = match env::current_exe() {
        Ok(p) => p,
        Err(_) => return vec![],
    };
    let stem = exe_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("");

    let clean = stem.split(" (").next().unwrap_or(stem);
    let Some((_, list_part)) = clean.split_once("--") else {
        return vec![];
    };

    list_part
        .split('+')
        .map(|s| s.trim().to_lowercase())
        .filter(|s| {
            !s.is_empty()
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        })
        .collect()
}

fn notify_ui(hwnd_raw: isize) {
    unsafe {
        PostMessageW(hwnd_raw as HWND, WM_UPDATE_UI, 0, 0);
    }
}

fn run_worker(state: Arc<Mutex<SharedState>>, cancel: Arc<AtomicBool>, hwnd_raw: isize) {
    let total = {
        let s = state.lock().unwrap();
        s.items.len()
    };

    if total == 0 {
        let mut s = state.lock().unwrap();
        s.headline = "No apps found in installer filename.".into();
        s.finished = true;
        s.had_errors = true;
        drop(s);
        notify_ui(hwnd_raw);
        return;
    }

    let temp_dir = env::temp_dir().join(format!("kitcat_setup_{}", std::process::id()));
    if let Err(e) = fs::create_dir_all(&temp_dir) {
        let mut s = state.lock().unwrap();
        s.headline = format!("Failed to create temp folder: {}", e);
        s.finished = true;
        s.had_errors = true;
        drop(s);
        notify_ui(hwnd_raw);
        return;
    }

    for i in 0..total {
        if cancel.load(Ordering::Relaxed) {
            let mut s = state.lock().unwrap();
            for j in i..total {
                s.items[j].status = AppStatus::Cancelled;
            }
            s.headline = "Installation stopped by user.".into();
            s.finished = true;
            drop(s);
            notify_ui(hwnd_raw);
            let _ = fs::remove_dir_all(&temp_dir);
            return;
        }

        let slug = {
            let mut s = state.lock().unwrap();
            let slug = s.items[i].slug.clone();
            s.items[i].status = AppStatus::Downloading(0.0);
            s.headline = format!("Downloading {} ({}/{})...", slug, i + 1, total);
            s.overall_progress = i as f32 / total as f32;
            slug
        };
        notify_ui(hwnd_raw);

        let url = format!("{}/{}/exe", BASE_URL, slug);
        let out_path = temp_dir.join(format!("{}-setup.exe", slug));

        let dl_result: Result<(), String> = (|| {
            let resp = ureq::get(&url)
                .set("User-Agent", "Kitcat-Suites-Installer/0.3")
                .call()
                .map_err(|e| format!("Download failed: {}", e))?;

            let content_len = resp
                .header("Content-Length")
                .and_then(|v| v.parse::<u64>().ok());

            let mut reader = resp.into_reader();
            let mut file =
                File::create(&out_path).map_err(|e| format!("Failed to create file: {}", e))?;

            let mut buf = [0u8; 32 * 1024];
            let mut downloaded: u64 = 0;
            let mut last_pct: i32 = -1;

            loop {
                if cancel.load(Ordering::Relaxed) {
                    return Err("__CANCELLED__".into());
                }
                let n = reader
                    .read(&mut buf)
                    .map_err(|e| format!("Network read error: {}", e))?;
                if n == 0 {
                    break;
                }
                file.write_all(&buf[..n])
                    .map_err(|e| format!("Disk write error: {}", e))?;
                downloaded += n as u64;

                if let Some(total_bytes) = content_len {
                    if total_bytes > 0 {
                        let frac = (downloaded as f32 / total_bytes as f32).min(1.0);
                        let pct = (frac * 100.0) as i32;
                        if pct != last_pct {
                            last_pct = pct;
                            let mut s = state.lock().unwrap();
                            s.items[i].status = AppStatus::Downloading(frac);
                            s.overall_progress = (i as f32 + frac * 0.7) / total as f32;
                            drop(s);
                            notify_ui(hwnd_raw);
                        }
                    }
                }
            }
            Ok(())
        })();

        match dl_result {
            Err(ref e) if e == "__CANCELLED__" => {
                let mut s = state.lock().unwrap();
                for j in i..total {
                    s.items[j].status = AppStatus::Cancelled;
                }
                s.headline = "Installation stopped by user.".into();
                s.finished = true;
                drop(s);
                notify_ui(hwnd_raw);
                let _ = fs::remove_dir_all(&temp_dir);
                return;
            }
            Err(err_msg) => {
                let mut s = state.lock().unwrap();
                s.items[i].status = AppStatus::Failed(err_msg);
                s.had_errors = true;
                drop(s);
                notify_ui(hwnd_raw);
                continue;
            }
            Ok(()) => {}
        }

        {
            let mut s = state.lock().unwrap();
            s.items[i].status = AppStatus::Installing;
            s.headline = format!("Installing {} ({}/{})...", slug, i + 1, total);
            s.overall_progress = (i as f32 + 0.75) / total as f32;
        }
        notify_ui(hwnd_raw);

        let install_res = Command::new(&out_path).arg("/S").status();
        {
            let mut s = state.lock().unwrap();
            match install_res {
                Ok(status) if status.success() => {
                    s.items[i].status = AppStatus::Done;
                }
                Ok(status) => {
                    s.items[i].status =
                        AppStatus::Failed(format!("Installer exited with {}", status));
                    s.had_errors = true;
                }
                Err(e) => {
                    s.items[i].status = AppStatus::Failed(format!("Failed to launch: {}", e));
                    s.had_errors = true;
                }
            }
            s.overall_progress = (i + 1) as f32 / total as f32;
        }
        notify_ui(hwnd_raw);
    }

    let _ = fs::remove_dir_all(&temp_dir);

    {
        let mut s = state.lock().unwrap();
        s.overall_progress = 1.0;
        s.finished = true;
        s.headline = if s.had_errors {
            "Finished with errors — click Show details to view.".into()
        } else {
            "All selected apps installed successfully!".into()
        };
    }
    notify_ui(hwnd_raw);
}

fn sync_ui() {
    let Some(ui) = UI.get() else { return };
    let (headline, pct, finished, details_text) = {
        let s = ui.state.lock().unwrap();
        let mut lines = Vec::with_capacity(s.items.len());
        for it in &s.items {
            let status_str = match &it.status {
                AppStatus::Waiting => "Waiting".to_string(),
                AppStatus::Downloading(p) => format!("Downloading {:.0}%", p * 100.0),
                AppStatus::Installing => "Installing...".to_string(),
                AppStatus::Done => "Installed".to_string(),
                AppStatus::Cancelled => "Cancelled".to_string(),
                AppStatus::Failed(err) => format!("Error: {}", err),
            };
            lines.push(format!("{} — {}", it.slug, status_str));
        }
        (
            s.headline.clone(),
            (s.overall_progress * 100.0).round() as usize,
            s.finished,
            lines.join("\r\n"),
        )
    };

    unsafe {
        let h_text = to_wide(&headline);
        SetWindowTextW(ui.hwnd_headline as HWND, h_text.as_ptr());

        SendMessageW(ui.hwnd_progress as HWND, PBM_SETPOS, pct, 0);

        let d_text = to_wide(&details_text);
        SetWindowTextW(ui.hwnd_details as HWND, d_text.as_ptr());

        if finished {
            let close_lbl = to_wide("Close");
            SetWindowTextW(ui.hwnd_btn_action as HWND, close_lbl.as_ptr());
            EnableWindow(ui.hwnd_btn_action as HWND, 1);
        } else if ui.cancel.load(Ordering::Relaxed) {
            let stop_lbl = to_wide("Stopping...");
            SetWindowTextW(ui.hwnd_btn_action as HWND, stop_lbl.as_ptr());
            EnableWindow(ui.hwnd_btn_action as HWND, 0);
        }
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_UPDATE_UI => {
            sync_ui();
            0
        }
        WM_COMMAND => {
            let id = (wparam & 0xFFFF) as u16;
            if let Some(ui) = UI.get() {
                if id == ID_BTN_DETAILS {
                    let mut exp = ui.expanded.lock().unwrap();
                    *exp = !*exp;
                    let is_expanded = *exp;
                    drop(exp);

                    let lbl = to_wide(if is_expanded {
                        "Hide details (-)"
                    } else {
                        "Show details (+)"
                    });
                    SetWindowTextW(ui.hwnd_btn_details as HWND, lbl.as_ptr());
                    ShowWindow(
                        ui.hwnd_details as HWND,
                        if is_expanded { SW_SHOW } else { SW_HIDE },
                    );

                    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
                    let mut rc = RECT {
                        left: 0,
                        top: 0,
                        right: CLIENT_W,
                        bottom: if is_expanded {
                            CLIENT_H_EXPANDED
                        } else {
                            CLIENT_H_COMPACT
                        },
                    };
                    AdjustWindowRect(&mut rc, style, 0);
                    SetWindowPos(
                        hwnd,
                        null_mut(),
                        0,
                        0,
                        rc.right - rc.left,
                        rc.bottom - rc.top,
                        SWP_NOMOVE | SWP_NOZORDER,
                    );
                } else if id == ID_BTN_ACTION {
                    let finished = ui.state.lock().unwrap().finished;
                    if finished {
                        DestroyWindow(hwnd);
                    } else {
                        ui.cancel.store(true, Ordering::Relaxed);
                        sync_ui();
                    }
                }
            }
            0
        }
        WM_CLOSE => {
            if let Some(ui) = UI.get() {
                ui.cancel.store(true, Ordering::Relaxed);
            }
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn set_font(hwnd: HWND, font: HFONT) {
    SendMessageW(hwnd, WM_SETFONT, font as WPARAM, 1);
}

fn main() {
    unsafe {
        let icc = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_PROGRESS_CLASS,
        };
        InitCommonControlsEx(&icc);

        let hinstance = GetModuleHandleW(null());
        let class_name = to_wide("KitcatSuitesInstallerWin32");
        let title = to_wide("Kitcat Suites Installer");

        let icon = LoadIconW(hinstance, 1 as *const u16);
        let cursor = LoadCursorW(null_mut(), IDC_ARROW);

        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: icon,
            hCursor: cursor,
            hbrBackground: (COLOR_WINDOW + 1) as HBRUSH,
            lpszMenuName: null(),
            lpszClassName: class_name.as_ptr(),
        };
        RegisterClassW(&wc);

        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let mut rc = RECT {
            left: 0,
            top: 0,
            right: CLIENT_W,
            bottom: CLIENT_H_COMPACT,
        };
        AdjustWindowRect(&mut rc, style, 0);
        let win_w = rc.right - rc.left;
        let win_h = rc.bottom - rc.top;
        let x = (GetSystemMetrics(SM_CXSCREEN) - win_w) / 2;
        let y = (GetSystemMetrics(SM_CYSCREEN) - win_h) / 2;

        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            style,
            x,
            y,
            win_w,
            win_h,
            null_mut(),
            null_mut(),
            hinstance,
            null(),
        );

        let font_face = to_wide("Segoe UI");
        let font_regular = CreateFontW(
            -14,
            0,
            0,
            0,
            FW_NORMAL as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32,
            (DEFAULT_PITCH | FF_DONTCARE) as u32,
            font_face.as_ptr(),
        );
        let font_bold = CreateFontW(
            -15,
            0,
            0,
            0,
            FW_SEMIBOLD as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32,
            (DEFAULT_PITCH | FF_DONTCARE) as u32,
            font_face.as_ptr(),
        );

        let cls_static = to_wide("STATIC");
        let cls_button = to_wide("BUTTON");
        let cls_edit = to_wide("EDIT");
        let cls_progress = to_wide("msctls_progress32");

        let lbl_brand = CreateWindowExW(
            0,
            cls_static.as_ptr(),
            to_wide("Kitcat Suites").as_ptr(),
            WS_CHILD | WS_VISIBLE | SS_LEFT,
            18,
            14,
            200,
            22,
            hwnd,
            null_mut(),
            hinstance,
            null(),
        );
        set_font(lbl_brand, font_bold);

        let lbl_url = CreateWindowExW(
            0,
            cls_static.as_ptr(),
            to_wide("sagarsharma.in/apps").as_ptr(),
            WS_CHILD | WS_VISIBLE | SS_RIGHT,
            240,
            16,
            202,
            20,
            hwnd,
            null_mut(),
            hinstance,
            null(),
        );
        set_font(lbl_url, font_regular);

        let hwnd_headline = CreateWindowExW(
            0,
            cls_static.as_ptr(),
            to_wide("Preparing installation...").as_ptr(),
            WS_CHILD | WS_VISIBLE | SS_LEFT,
            18,
            46,
            424,
            20,
            hwnd,
            null_mut(),
            hinstance,
            null(),
        );
        set_font(hwnd_headline, font_regular);

        let hwnd_progress = CreateWindowExW(
            0,
            cls_progress.as_ptr(),
            null(),
            WS_CHILD | WS_VISIBLE,
            18,
            74,
            424,
            22,
            hwnd,
            null_mut(),
            hinstance,
            null(),
        );
        SendMessageW(hwnd_progress, PBM_SETRANGE32, 0, 100);

        let hwnd_btn_details = CreateWindowExW(
            0,
            cls_button.as_ptr(),
            to_wide("Show details (+)").as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32,
            18,
            108,
            130,
            28,
            hwnd,
            ID_BTN_DETAILS as usize as *mut c_void as HMENU,
            hinstance,
            null(),
        );
        set_font(hwnd_btn_details, font_regular);

        let hwnd_btn_action = CreateWindowExW(
            0,
            cls_button.as_ptr(),
            to_wide("Stop").as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32,
            352,
            108,
            90,
            28,
            hwnd,
            ID_BTN_ACTION as usize as *mut c_void as HMENU,
            hinstance,
            null(),
        );
        set_font(hwnd_btn_action, font_regular);

        let hwnd_details = CreateWindowExW(
            0,
            cls_edit.as_ptr(),
            null(),
            WS_CHILD
                | WS_BORDER
                | WS_VSCROLL
                | (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32,
            18,
            150,
            424,
            162,
            hwnd,
            null_mut(),
            hinstance,
            null(),
        );
        set_font(hwnd_details, font_regular);

        let slugs = parse_apps_from_exe_name();
        let items = slugs
            .into_iter()
            .map(|slug| AppItem {
                slug,
                status: AppStatus::Waiting,
            })
            .collect();

        let state = Arc::new(Mutex::new(SharedState {
            items,
            headline: "Preparing installation...".into(),
            overall_progress: 0.0,
            finished: false,
            had_errors: false,
        }));
        let cancel = Arc::new(AtomicBool::new(false));

        let _ = UI.set(UiContext {
            state: Arc::clone(&state),
            cancel: Arc::clone(&cancel),
            expanded: Mutex::new(false),
            hwnd_headline: hwnd_headline as isize,
            hwnd_progress: hwnd_progress as isize,
            hwnd_btn_details: hwnd_btn_details as isize,
            hwnd_btn_action: hwnd_btn_action as isize,
            hwnd_details: hwnd_details as isize,
        });

        ShowWindow(hwnd, SW_SHOW);

        let hwnd_raw = hwnd as isize;
        thread::spawn(move || run_worker(state, cancel, hwnd_raw));

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        DeleteObject(font_regular as *mut c_void);
        DeleteObject(font_bold as *mut c_void);
    }
}