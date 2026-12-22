//! Barra Superior nativa integrada ao Pulse (estilo macOS, ~32px, AppBar `ABE_TOP`).
//!
//! Renderizada com `ID2D1DCRenderTarget` + DIB 32-bit pré-multiplicada + `UpdateLayeredWindow`.

mod bar_layout;
mod events;
mod input;
mod keyboard;
mod layout;
mod menus;
mod render;
mod win32;

use self::events::*;
use self::win32::*;

pub(crate) use self::win32::resolve_host_exe_path;

use super::{
    appbar::{AppBarEdge, AppBarSpace},
    icons::{create_pulse_mark_icon, d2d_bitmap_from_icon},
    power, shell_log,
    telemetry_feed::{self, format_rate_compact, ShellTelemetrySnapshot},
    topbar_icons::{self, VectorIcon},
    tray_proxy::{self, TrayClickButton},
    watchdog::{self, PROXY_PROP},
};
use crate::beta_features::BetaFeaturesConfig;
use chrono::{Datelike, Local, Timelike};
use std::{
    mem::size_of,
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicIsize, Ordering},
        mpsc, Mutex, OnceLock,
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use windows::{
    core::{w, PCWSTR, PWSTR},
    Win32::{
        Foundation::{
            COLORREF, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WAIT_OBJECT_0, WPARAM,
        },
        Graphics::{
            Direct2D::{
                Common::{
                    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_RECT_F,
                },
                D2D1CreateFactory, ID2D1Bitmap, ID2D1DCRenderTarget, ID2D1Factory,
                ID2D1StrokeStyle, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_FACTORY_TYPE_SINGLE_THREADED,
                D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_ROUNDED_RECT,
                D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
            },
            DirectWrite::{
                DWriteCreateFactory, IDWriteFactory, IDWriteFontCollection, IDWriteTextFormat,
                DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_METRICS,
                DWRITE_WORD_WRAPPING_NO_WRAP,
            },
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::{
                CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush,
                GetMonitorInfoW, MonitorFromPoint, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER,
                BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC,
                HGDIOBJ, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
            },
        },
        System::{
            Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED},
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
                TH32CS_SNAPPROCESS,
            },
            LibraryLoader::GetModuleHandleW,
        },
        UI::{
            Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK},
            Controls::{
                TOOLTIPS_CLASSW, TTF_SUBCLASS, TTM_ADDTOOLW, TTM_UPDATETIPTEXTW, TTTOOLINFOW,
            },
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::{
                ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
            },
            Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow},
            WindowsAndMessaging::{
                AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
                DestroyWindow, DispatchMessageW, GetClassNameW, GetForegroundWindow, GetMessageW,
                GetPropW, GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW,
                GetWindowThreadProcessId, KillTimer, LoadCursorW, MsgWaitForMultipleObjectsEx,
                PeekMessageW, PostMessageW, PostQuitMessage, RegisterClassW, ReplyMessage,
                SendMessageW, SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos,
                ShowWindow, TrackPopupMenu, TranslateMessage, UnregisterClassW, CHILDID_SELF,
                CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW, EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_SHOW,
                EVENT_SYSTEM_FOREGROUND, GWLP_USERDATA, HWND_TOPMOST, IDC_ARROW, MF_CHECKED,
                MF_SEPARATOR, MF_STRING, MSG, MWMO_INPUTAVAILABLE, OBJID_WINDOW, PM_NOREMOVE,
                QS_SENDMESSAGE, SWP_NOACTIVATE, SW_HIDE, SW_SHOWNOACTIVATE, TPM_LEFTALIGN,
                TPM_RETURNCMD, TPM_TOPALIGN, ULW_ALPHA, WHEEL_DELTA, WINEVENT_OUTOFCONTEXT,
                WINEVENT_SKIPOWNPROCESS, WM_APP, WM_CAPTURECHANGED, WM_DESTROY, WM_DISPLAYCHANGE,
                WM_DPICHANGED, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE,
                WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_POWERBROADCAST, WM_RBUTTONUP, WM_SETTINGCHANGE,
                WM_TIMECHANGE, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
                WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
            },
        },
    },
};

const WM_MOUSELEAVE: u32 = 0x02A3;
const MA_NOACTIVATE: isize = 3;

const WM_APP_APPLY_CONFIG: u32 = WM_APP + 11;
const WM_APP_ENFORCE_TASKBAR_HIDE: u32 = WM_APP + 12;
const WM_APP_TRAY_UPDATED: u32 = WM_APP + 61;
const WM_APP_TELEMETRY_UPDATED: u32 = WM_APP + 62;
const WM_APP_FOREGROUND_CHANGED: u32 = WM_APP + 63;
const WM_APP_SHUTDOWN: u32 = WM_APP + 64;

const TIMER_CLOCK_ID: usize = 1;
const TIMER_RECONCILE_ID: usize = 2;
const TIMER_WIDGET_CLICK_ID: usize = 3;
/// Janela de espera para distinguir um clique de um duplo clique. Curta o
/// bastante para o painel parecer imediato; o duplo clique típico acontece
/// dentro dela, e aí o painel nem chega a piscar.
const WIDGET_CLICK_DELAY_MS: u32 = 220;
const RECONCILE_MS: u32 = 1500;

const MENU_OPEN_PULSE: u32 = 2001;
const MENU_OPEN_PERF: u32 = 2002;
const MENU_OPEN_FILES: u32 = 2003;
const MENU_OPEN_STORAGE: u32 = 2004;
const MENU_OPEN_QUOTAS: u32 = 2005;
const MENU_OPEN_BETA: u32 = 2006;
const MENU_OPEN_RUNNER: u32 = 2007;
const MENU_TOGGLE_AUTOHIDE: u32 = 2008;
const MENU_LOCK: u32 = 2010;
const MENU_SLEEP: u32 = 2011;
const MENU_RESTART: u32 = 2012;
const MENU_SHUTDOWN: u32 = 2013;
const MENU_RESTORE_TASKBAR: u32 = 2020;
const MENU_EXIT_PULSE: u32 = 2021;
const MENU_NET_PANEL: u32 = 2030;
const MENU_NET_WIFI: u32 = 2031;
const MENU_NET_ETHERNET: u32 = 2032;
const MENU_NET_ADAPTER: u32 = 2033;
const MENU_NET_STATUS: u32 = 2034;

const BASE_HEIGHT_DIP: f32 = 32.0;
const MAX_TRAY_ICONS_BAR: usize = 10;

/// PKEY_AppUserModel_ID (`{9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3}`, 5)
const PKEY_AUMID: windows::Win32::Foundation::PROPERTYKEY =
    windows::Win32::Foundation::PROPERTYKEY {
        fmtid: windows::core::GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
        pid: 5,
    };

static TOPBAR_HWND: AtomicIsize = AtomicIsize::new(0);
static TOPBAR_RUNNING: AtomicBool = AtomicBool::new(false);
static TOPBAR_THREAD: OnceLock<Mutex<Option<JoinHandle<()>>>> = OnceLock::new();
static TOPBAR_CONFIG: OnceLock<Mutex<BetaFeaturesConfig>> = OnceLock::new();

fn thread_slot() -> &'static Mutex<Option<JoinHandle<()>>> {
    TOPBAR_THREAD.get_or_init(|| Mutex::new(None))
}

fn config_slot() -> &'static Mutex<BetaFeaturesConfig> {
    TOPBAR_CONFIG.get_or_init(|| Mutex::new(BetaFeaturesConfig::default()))
}

pub fn hwnd_raw() -> isize {
    TOPBAR_HWND.load(Ordering::Relaxed)
}

pub fn is_running() -> bool {
    TOPBAR_RUNNING.load(Ordering::SeqCst)
}

pub fn start(config: &BetaFeaturesConfig) -> Result<(), String> {
    if let Ok(mut cfg) = config_slot().lock() {
        *cfg = config.clone();
    }
    let mut guard = thread_slot().lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_some() && TOPBAR_RUNNING.load(Ordering::SeqCst) {
        let raw = TOPBAR_HWND.load(Ordering::SeqCst);
        if raw != 0 {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(raw as *mut _)),
                    WM_APP_APPLY_CONFIG,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
        return Ok(());
    }
    if let Some(old) = guard.take() {
        let _ = old.join();
    }

    let (ready_tx, ready_rx) = mpsc::channel();
    let initial = config.clone();
    let handle = thread::Builder::new()
        .name("pulse-top-bar".to_owned())
        .spawn(move || run_topbar_thread(initial, ready_tx))
        .map_err(|e| format!("Falha ao iniciar a Barra Superior: {e}"))?;

    match ready_rx.recv() {
        Ok(Ok(())) => {
            *guard = Some(handle);
            Ok(())
        }
        Ok(Err(err)) => {
            let _ = handle.join();
            Err(err)
        }
        Err(_) => {
            let _ = handle.join();
            Err("A thread da Barra Superior encerrou antes da inicialização.".to_owned())
        }
    }
}

pub fn stop() {
    let taken = thread_slot().lock().ok().and_then(|mut g| g.take());
    let raw = TOPBAR_HWND.load(Ordering::SeqCst);
    if raw != 0 {
        unsafe {
            let _ = PostMessageW(
                Some(HWND(raw as *mut _)),
                WM_APP_SHUTDOWN,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
    if let Some(handle) = taken {
        wait_thread_pumping_messages(handle);
    }
    TOPBAR_RUNNING.store(false, Ordering::SeqCst);
    TOPBAR_HWND.store(0, Ordering::SeqCst);
}

fn wait_thread_pumping_messages(handle: JoinHandle<()>) {
    use std::os::windows::io::AsRawHandle;
    let raw_handle = [HANDLE(handle.as_raw_handle())];
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    loop {
        let left = deadline
            .saturating_duration_since(std::time::Instant::now())
            .as_millis() as u32;
        if left == 0 {
            break;
        }
        let wait = unsafe {
            MsgWaitForMultipleObjectsEx(
                Some(&raw_handle),
                left,
                QS_SENDMESSAGE,
                MWMO_INPUTAVAILABLE,
            )
        };
        if wait.0 != WAIT_OBJECT_0.0 + 1 {
            break;
        }
        unsafe {
            let mut msg = MSG::default();
            let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        }
    }
    if handle.is_finished() {
        let _ = handle.join();
    }
}

#[derive(Clone, PartialEq, Eq)]
enum HitAction {
    PulseMenu,
    ActiveApp,
    FilesButton,
    TranscriptsButton,
    Widget(String),
    TrayIcon(String),
    Volume,
    Battery,
    Keyboard,
    Clock,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WidgetIcon {
    Vector(VectorIcon),
    Glyph(u16),
}

struct HitItem {
    action: HitAction,
    left: f32,
    right: f32,
    tooltip: String,
    alert: u8,
    icon: Option<WidgetIcon>,
}

struct DibSurface {
    memdc: HDC,
    dib: HBITMAP,
    bits: *mut u8,
    width: i32,
    height: i32,
}

impl DibSurface {
    fn new(width: i32, height: i32) -> Result<Self, String> {
        let w = width.max(1);
        let h = height.max(1);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        unsafe {
            let dib = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
                .map_err(|e| format!("CreateDIBSection (TopBar) falhou: {e}"))?;
            let memdc = CreateCompatibleDC(None);
            SelectObject(memdc, HGDIOBJ(dib.0));
            Ok(Self {
                memdc,
                dib,
                bits: bits.cast(),
                width: w,
                height: h,
            })
        }
    }

    fn clear_bits(&mut self) {
        let len = (self.width * self.height * 4) as usize;
        unsafe {
            std::slice::from_raw_parts_mut(self.bits, len).fill(0);
        }
    }
}

impl Drop for DibSurface {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.memdc);
            let _ = DeleteObject(HGDIOBJ(self.dib.0));
        }
    }
}

struct TopBarState {
    hwnd: HWND,
    tooltip_hwnd: Option<HWND>,
    config: BetaFeaturesConfig,
    scale: f32,
    monitor: RECT,
    bar_rect: RECT,
    appbar_space: Option<AppBarSpace>,
    surface: DibSurface,
    d2d_factory: ID2D1Factory,
    stroke_style: Option<ID2D1StrokeStyle>,
    dc_target: ID2D1DCRenderTarget,
    dwrite: IDWriteFactory,
    font_bold: IDWriteTextFormat,
    font_medium: IDWriteTextFormat,
    font_glyph: IDWriteTextFormat,
    pulse_logo_light: Option<ID2D1Bitmap>,
    pulse_logo_dark: Option<ID2D1Bitmap>,
    tray_bitmaps: Vec<(String, Option<ID2D1Bitmap>)>,
    tray_views: Vec<tray_proxy::TrayIconView>,
    telemetry: ShellTelemetrySnapshot,
    active_app_name: String,
    keyboard: keyboard::KeyboardState,
    clock_text: String,
    items: Vec<HitItem>,
    hovered: Option<HitAction>,
    last_tooltip: String,
    tracking_mouse: bool,
    fullscreen: bool,
    first_render_logged: bool,
    drag_source: Option<(HitAction, f32)>,
    dragging: bool,
    drag_x: f32,
    /// Clique pendente em widget de recurso: só vira painel se não virar
    /// duplo clique antes do timer.
    pending_widget_click: Option<(String, i32, i32)>,
    /// O WM_LBUTTONUP que fecha um duplo clique não deve reabrir o painel.
    suppress_next_click: bool,
}

fn run_topbar_thread(initial_config: BetaFeaturesConfig, ready: mpsc::Sender<Result<(), String>>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let res = run_topbar_loop(initial_config, &ready);
    if let Err(err) = res {
        let _ = ready.send(Err(err));
    }
    TOPBAR_RUNNING.store(false, Ordering::SeqCst);
    TOPBAR_HWND.store(0, Ordering::SeqCst);
    unsafe {
        CoUninitialize();
    }
}

fn run_topbar_loop(
    initial_config: BetaFeaturesConfig,
    ready: &mpsc::Sender<Result<(), String>>,
) -> Result<(), String> {
    let d2d_factory: ID2D1Factory = unsafe {
        D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
            .map_err(|e| format!("D2D1CreateFactory (TopBar) falhou: {e}"))?
    };
    let props = D2D1_RENDER_TARGET_PROPERTIES {
        r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        ..Default::default()
    };
    let dc_target = unsafe {
        d2d_factory
            .CreateDCRenderTarget(&props)
            .map_err(|e| format!("CreateDCRenderTarget (TopBar) falhou: {e}"))?
    };
    unsafe {
        dc_target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
    }

    let dwrite: IDWriteFactory = unsafe {
        DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
            .map_err(|e| format!("DWriteCreateFactory (TopBar) falhou: {e}"))?
    };

    let hinstance =
        unsafe { GetModuleHandleW(None).map_err(|e| format!("GetModuleHandleW falhou: {e}"))? };
    let class_name = w!("PulseTopBarClass");
    let wc = WNDCLASSW {
        style: CS_DBLCLKS | CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(topbar_wndproc),
        hInstance: hinstance.into(),
        lpszClassName: class_name,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() },
        ..Default::default()
    };
    unsafe {
        let _ = RegisterClassW(&wc);
    }

    let mon = primary_monitor_rect();
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
            class_name,
            w!("Pulse Top Bar"),
            WS_POPUP,
            mon.left,
            mon.top,
            (mon.right - mon.left).max(1),
            32,
            None,
            None,
            Some(hinstance.into()),
            None,
        )
        .map_err(|e| format!("CreateWindowExW (TopBar) falhou: {e}"))?
    };

    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
    let w = (mon.right - mon.left).max(1);
    let h = (BASE_HEIGHT_DIP * scale).round().max(24.0) as i32;
    let surface = DibSurface::new(w, h)?;
    let (font_bold, font_medium, font_glyph) = create_text_formats(&dwrite, scale)?;

    let tooltip_hwnd = create_tooltip_window(hwnd, hinstance.into());
    let (clock_text, ms_next) = format_clock_pt_br();
    let stroke_style = topbar_icons::create_round_stroke_style(&d2d_factory);

    let mut state = Box::new(TopBarState {
        hwnd,
        tooltip_hwnd,
        config: initial_config,
        scale,
        monitor: mon,
        bar_rect: RECT {
            left: mon.left,
            top: mon.top,
            right: mon.left + w,
            bottom: mon.top + h,
        },
        appbar_space: None,
        surface,
        d2d_factory,
        stroke_style,
        dc_target,
        dwrite,
        font_bold,
        font_medium,
        font_glyph,
        pulse_logo_light: None,
        pulse_logo_dark: None,
        tray_bitmaps: Vec::new(),
        tray_views: Vec::new(),
        telemetry: telemetry_feed::latest_snapshot(),
        active_app_name: "Pulse".to_owned(),
        keyboard: Default::default(),
        clock_text,
        items: Vec::new(),
        hovered: None,
        last_tooltip: String::new(),
        tracking_mouse: false,
        fullscreen: false,
        first_render_logged: false,
        drag_source: None,
        dragging: false,
        drag_x: 0.0,
        pending_widget_click: None,
        suppress_next_click: false,
    });

    state.update_fonts();
    state.sync_geometry();
    state.refresh_tray_views();
    state.refresh_foreground_app();
    state.refresh_keyboard();
    state.build_layout_and_render();

    // Inicia reserva de WorkArea superior em thread dedicada (não bloqueia nem aqui nem no UI thread).
    match AppBarSpace::start(AppBarEdge::Top, h) {
        Ok(space) => state.appbar_space = Some(space),
        Err(err) => shell_log::error("topbar_appbar", "Falha ao iniciar AppBarSpace(top)", &err),
    }

    let state_ptr = Box::into_raw(state);
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
        let _ = SetTimer(Some(hwnd), TIMER_CLOCK_ID, ms_next, None);
        let _ = SetTimer(Some(hwnd), TIMER_RECONCILE_ID, RECONCILE_MS, None);
    }

    TOPBAR_HWND.store(hwnd.0 as isize, Ordering::SeqCst);
    TOPBAR_RUNNING.store(true, Ordering::SeqCst);
    telemetry_feed::bind_topbar(hwnd, WM_APP_TELEMETRY_UPDATED);

    let hooks = install_foreground_hooks();
    let _ = ready.send(Ok(()));

    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    for hook in hooks {
        if !hook.is_invalid() {
            unsafe {
                let _ = UnhookWinEvent(hook);
            }
        }
    }

    unsafe {
        let _ = KillTimer(Some(hwnd), TIMER_CLOCK_ID);
        let _ = KillTimer(Some(hwnd), TIMER_RECONCILE_ID);
        let _ = KillTimer(Some(hwnd), TIMER_WIDGET_CLICK_ID);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        let mut boxed = Box::from_raw(state_ptr);
        if let Some(space) = boxed.appbar_space.take() {
            space.close();
        }
        if let Some(tt) = boxed.tooltip_hwnd.take() {
            let _ = DestroyWindow(tt);
        }
        let _ = DestroyWindow(hwnd);
        let _ = UnregisterClassW(class_name, Some(hinstance.into()));
    }

    Ok(())
}

fn install_foreground_hooks() -> Vec<HWINEVENTHOOK> {
    let mut hooks = Vec::new();
    for (min, max) in [
        (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
        (EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_NAMECHANGE),
        (EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW),
    ] {
        let hook = unsafe {
            SetWinEventHook(
                min,
                max,
                None,
                Some(fg_event_proc),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        if !hook.is_invalid() {
            hooks.push(hook);
        }
    }
    hooks
}
