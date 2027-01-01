//! Dock inferior redesenhada estilo macOS (Win32 + `ID2D1DCRenderTarget` + `UpdateLayeredWindow`).
//!
//! Melhorias arquiteturais:
//! - Alfa por pixel (`ULW_ALPHA` / `AC_SRC_ALPHA`): ZERO faixa cinza opaca no topo;
//!   acima da pílula só os ícones ampliados e a pílula flutuante de tooltip têm pixels
//!   opacos — o resto é `alpha = 0` 100% invisível e click-through!
//! - Pílula justa e simétrica em torno dos ícones (Porcelain / Obsidian), com borda
//!   interna luminosa de 1px e sombra suave embaixo.
//! - Escalamento real por DPI (`GetDpiForWindow(hwnd)` / 96.0).
//! - Agrupamento de múltiplas janelas por app + badge + ciclo no clique +
//!   `SwitchToThisWindow(hwnd, true)` (corrige tela branca em apps WinUI 3).
//! - Botão integrado "Arquivos" na ponta esquerda para abrir o módulo `"Arquivos"` do Pulse.
//! - Reserva WorkArea inferior (`ABE_BOTTOM`) quando `dock_auto_hide == false`, e
//!   libera imediatamente (`ABM_REMOVE`) quando `dock_auto_hide == true`.

use super::{
    appbar::{AppBarEdge, AppBarSpace},
    icons::{
        create_pulse_files_icon, d2d_bitmap_from_icon, decode_art_data_url, load_high_res_icon,
        load_shell_item_icon, IconImage,
    },
    shell_log,
    topbar::resolve_host_exe_path,
    DockAppCandidate,
};
use crate::beta_features::BetaFeaturesConfig;
use std::{
    collections::{HashMap, HashSet},
    ffi::OsStr,
    mem::size_of,
    os::windows::ffi::OsStrExt,
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicUsize, Ordering},
        mpsc, Mutex, OnceLock,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows::{
    core::{w, HSTRING, PCWSTR, PWSTR},
    Win32::{
        Foundation::{
            COLORREF, ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, HANDLE, HWND, LPARAM, LRESULT,
            POINT, RECT, SIZE, WAIT_OBJECT_0, WPARAM,
        },
        Graphics::{
            Direct2D::{
                Common::{
                    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_RECT_F,
                },
                D2D1CreateFactory, ID2D1Bitmap, ID2D1DCRenderTarget, ID2D1Factory,
                ID2D1SolidColorBrush, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_FACTORY_TYPE_SINGLE_THREADED,
                D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_ROUNDED_RECT,
                D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
            },
            DirectWrite::{
                DWriteCreateFactory, IDWriteFactory, IDWriteFontCollection, IDWriteTextFormat,
                DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS, DWRITE_WORD_WRAPPING_NO_WRAP,
            },
            Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED},
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::{
                CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush,
                GetMonitorInfoW, MonitorFromPoint, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER,
                BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC,
                HGDIOBJ, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
            },
        },
        Storage::Packaging::Appx::{
            FindPackagesByPackageFamily, GetPackagePathByFullName, PACKAGE_FILTER_HEAD,
        },
        System::{
            Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED},
            LibraryLoader::GetModuleHandleW,
            Threading::{AttachThreadInput, GetCurrentThreadId},
        },
        UI::{
            Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK},
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::{
                GetCapture, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
            },
            Shell::{
                PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow},
                ShellExecuteW,
            },
            WindowsAndMessaging::{
                AppendMenuW, BringWindowToTop, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
                DestroyMenu, DestroyWindow, DispatchMessageW, EnumWindows, GetClassNameW,
                GetCursorPos, GetForegroundWindow, GetMessageW, GetWindow, GetWindowLongPtrW,
                GetWindowRect, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
                IsIconic, IsWindow, IsWindowVisible, KillTimer, LoadCursorW,
                MsgWaitForMultipleObjectsEx, PeekMessageW, PostMessageW, PostQuitMessage,
                RegisterClassW, ReplyMessage, SetForegroundWindow, SetTimer, SetWindowLongPtrW,
                SetWindowPos, ShowWindow, SwitchToThisWindow, TrackPopupMenu, TranslateMessage,
                UnregisterClassW, CS_HREDRAW, CS_VREDRAW, EVENT_OBJECT_CREATE,
                EVENT_OBJECT_DESTROY, EVENT_OBJECT_NAMECHANGE, EVENT_SYSTEM_FOREGROUND,
                GWLP_USERDATA, GWL_EXSTYLE, GW_OWNER, HMENU, HWND_TOPMOST, IDC_ARROW, MF_CHECKED,
                MF_SEPARATOR, MF_STRING, MSG, MWMO_INPUTAVAILABLE, PM_NOREMOVE, QS_SENDMESSAGE,
                SC_MINIMIZE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER,
                SWP_NOSIZE, SW_HIDE, SW_MINIMIZE, SW_SHOWNA, SW_SHOWNORMAL, TPM_BOTTOMALIGN,
                TPM_LEFTALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON, ULW_ALPHA, WINEVENT_OUTOFCONTEXT,
                WINEVENT_SKIPOWNPROCESS, WM_APP, WM_CAPTURECHANGED, WM_CLOSE, WM_DESTROY,
                WM_DISPLAYCHANGE, WM_DPICHANGED, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE,
                WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONUP, WM_SETTINGCHANGE, WM_SYSCOMMAND,
                WM_TIMER, WNDCLASSW, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
                WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
            },
        },
    },
};

const WM_MOUSELEAVE: u32 = 0x02A3;
const MA_NOACTIVATE: isize = 3;

const WM_APP_APPLY_CONFIG: u32 = WM_APP + 21;
const WM_APP_REFRESH_ITEMS: u32 = WM_APP + 22;
const WM_APP_SHUTDOWN: u32 = WM_APP + 23;
const WM_APP_RECHECK_APPBAR: u32 = WM_APP + 24;
const WM_APP_REVEAL: u32 = WM_APP + 25;
const WM_APP_HOLD: u32 = WM_APP + 26;

/// Tempo em que a Dock permanece visível após um toque na tecla Windows,
/// mesmo com auto-hide ligado ou com um jogo em tela cheia.
const HOTKEY_REVEAL_MS: u64 = 2500;
/// Tempo extra visível quando o Iniciar fecha com o cursor sobre a Dock (clique em curso).
const START_CLOSE_GRACE_MS: u64 = 1500;

const TIMER_RECONCILE_ID: usize = 1;
const TIMER_RECONCILE_MS: u32 = 1100;
const TIMER_AUTOHIDE_ID: usize = 2;
const TIMER_AUTOHIDE_MS: u32 = 120;
/// Saída do hot corner fica mais lenta que a entrada: o cursor costuma encostar
/// na borda de passagem e a Dock sumia de imediato no meio da interação.
const TIMER_AUTOHIDE_HIDDEN_MS: u32 = 60;
const TIMER_ANIM_ID: usize = 3;
const TIMER_ANIM_MS: u32 = 16;
/// Espera antes de abrir a lista de janelas do ícone sob o cursor.
const TIMER_PREVIEW_ID: usize = 4;
const TIMER_PREVIEW_MS: u32 = 400;
/// Espera antes de abrir a prévia quando a Dock acabou de ser revelada e o
/// cursor já está sobre o ícone (evita abrir sozinho ao só passar pela borda).
const PREVIEW_AFTER_REVEAL_DELAY_MS: u32 = 650;

/// Folga do hot corner: entrada só na última linha de pixels da tela (o cursor
/// "encostado" no fundo); saída para fora da faixa da Dock. A entrada não usa a
/// faixa da Dock: oculta, a janela continua no lugar e a faixa revelava a Dock
/// com o cursor dezenas de pixels acima da borda.
const HOT_CORNER_ENTER_PX: i32 = 1;
const HOT_CORNER_EXIT_PX: i32 = 26;

/// O timer de reconciliação (1,1 s) varre todas as janelas top-level e reconstrói
/// os itens da Dock. Com a Dock oculta por auto-hide (ou em tela cheia) não há
/// desenho para atualizar: `render` já retorna cedo e a varredura só serviria à
/// próxima revelação, que reconstrói os itens antes de posicionar
/// (`update_visibility_state`).
fn reconcile_tick_deve_reconstruir(hidden_by_autohide: bool) -> bool {
    !hidden_by_autohide
}

/// `WM_APP_REFRESH_ITEMS` é postado por cada evento de janela do sistema que os
/// hooks da Dock recebem (`EVENT_OBJECT_NAMECHANGE`, `CREATE`, `DESTROY`): na
/// máquina medida são ~12,6 por segundo (10,4 de nome, 2,0 de criação, 0,15 de
/// destruição), cada um custando uma `enumerate_top_windows` (0,56 ms com 5
/// janelas). Oculta por auto-hide ou tela cheia não há desenho, e a revelação
/// reconstrói os itens (`update_visibility_state`), então o evento some.
fn refresh_items_deve_reconstruir(hidden_by_autohide: bool) -> bool {
    !hidden_by_autohide
}

/// Intervalo mínimo entre reconstruções disparadas por evento de janela. Os
/// hooks postam `WM_APP_REFRESH_ITEMS` ~12,6 vezes por segundo e cada
/// reconstrução com desenho custa ~2,2 ms na thread da Dock (`0,56 ms` de
/// `enumerate_top_windows` + o `render` completo): sob o cursor parado sobre a
/// Dock a thread ficava em 2,9% de um núcleo. Com o cooldown o teto é 4
/// reconstruções por segundo; o pedido que chega dentro do intervalo fica
/// pendente (`refresh_pending`) e roda no tick do auto-hide (120 ms).
pub(super) const REFRESH_MIN_INTERVAL_MS: u64 = 250;

pub(super) fn refresh_items_pode_reconstruir(elapsed_ms: Option<u64>) -> bool {
    match elapsed_ms {
        None => true,
        Some(ms) => ms >= REFRESH_MIN_INTERVAL_MS,
    }
}

/// Medidas do painel de janelas (hover), em pixels lógicos.
const PREVIEW_WIDTH: f32 = 236.0;
const PREVIEW_ROW_H: f32 = 24.0;
const PREVIEW_PAD: f32 = 6.0;
const PREVIEW_GAP: f32 = 8.0;
const PREVIEW_MAX_ROWS: usize = 8;

const MENU_NEW_WINDOW: u32 = 1001;
const MENU_PIN_TOGGLE: u32 = 1002;
const MENU_CLOSE_WINDOWS: u32 = 1003;
const MENU_OPEN_FILES: u32 = 1004;
const MENU_OPEN_OVERVIEW: u32 = 1005;
const MENU_OPEN_SETTINGS: u32 = 1006;
const MENU_RESTORE_TASKBAR: u32 = 1007;
const MENU_FOCUS_WINDOW_BASE: u32 = 1100;

const APPS_FOLDER: &str = "shell:AppsFolder\\";
const PULSE_FILES_KEY: &str = "pulse://files";

/// PKEY_AppUserModel_ID (`{9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3}`, 5)
const PKEY_AUMID: windows::Win32::Foundation::PROPERTYKEY =
    windows::Win32::Foundation::PROPERTYKEY {
        fmtid: windows::core::GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
        pid: 5,
    };

static DOCK_HWND: AtomicIsize = AtomicIsize::new(0);
/// Faixa VISÍVEL da Dock (pílula), em coordenadas de cliente da janela da Dock.
/// A janela reserva altura extra para o painel de janelas; usar o rect inteiro
/// jogava qualquer janela ancorada "acima da Dock" para muito longe.
static DOCK_PILL_TOP: AtomicI32 = AtomicI32::new(0);
/// Topo da área que a Dock usa ao passar o mouse: ícones ampliados + rótulo.
static DOCK_HOVER_TOP: AtomicI32 = AtomicI32::new(0);
/// Topo da zona do painel de janelas (só conta enquanto ele está aberto).
static DOCK_ZONE_TOP: AtomicI32 = AtomicI32::new(0);
static DOCK_PREVIEW_OPEN: AtomicBool = AtomicBool::new(false);
static DOCK_PILL_BOTTOM: AtomicI32 = AtomicI32::new(0);
static DOCK_RUNNING: AtomicBool = AtomicBool::new(false);
static ITEM_COUNT: AtomicUsize = AtomicUsize::new(0);
static DOCK_THREAD: OnceLock<Mutex<Option<JoinHandle<()>>>> = OnceLock::new();
static DOCK_CONFIG: OnceLock<Mutex<BetaFeaturesConfig>> = OnceLock::new();

fn thread_slot() -> &'static Mutex<Option<JoinHandle<()>>> {
    DOCK_THREAD.get_or_init(|| Mutex::new(None))
}

fn config_slot() -> &'static Mutex<BetaFeaturesConfig> {
    DOCK_CONFIG.get_or_init(|| Mutex::new(BetaFeaturesConfig::default()))
}

pub fn is_running() -> bool {
    DOCK_RUNNING.load(Ordering::SeqCst)
}

pub fn item_count() -> usize {
    ITEM_COUNT.load(Ordering::SeqCst)
}

/// Retângulo físico (left, top, right, bottom) da janela da Dock quando ela
/// está visível na tela. Outras janelas "sempre por cima" do Pulse (overlay do
/// assistente) usam isso para não se sobrepor: duas janelas topmost no mesmo
/// lugar trocam de ordem a cada reafirmação e piscam juntas.
pub fn visible_rect() -> Option<(i32, i32, i32, i32)> {
    let raw = DOCK_HWND.load(Ordering::SeqCst);
    if raw == 0 || !is_running() {
        return None;
    }
    let hwnd = HWND(raw as *mut _);
    let mut rect = RECT::default();
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || GetWindowRect(hwnd, &mut rect).is_err() {
            return None;
        }
    }
    (rect.right > rect.left && rect.bottom > rect.top).then_some((
        rect.left,
        rect.top,
        rect.right,
        rect.bottom,
    ))
}

/// Área ocupada pela Dock mesmo quando ela está auto-oculta (pílula). É a
/// referência estável para janelas que devem ficar "acima da Dock": usar o rect
/// visível fazia o overlay pular toda vez que a Dock aparecia/sumia.
pub fn occupied_rect() -> Option<(i32, i32, i32, i32)> {
    let raw = DOCK_HWND.load(Ordering::SeqCst);
    if raw == 0 || !is_running() {
        return None;
    }
    let hwnd = HWND(raw as *mut _);
    let mut rect = RECT::default();
    unsafe {
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return None;
        }
    }
    let rel_top = anchor_rel_top(
        DOCK_PILL_TOP.load(Ordering::SeqCst),
        DOCK_HOVER_TOP.load(Ordering::SeqCst),
        DOCK_ZONE_TOP.load(Ordering::SeqCst),
        DOCK_PREVIEW_OPEN.load(Ordering::SeqCst),
    );
    let top = rect.top + rel_top;
    let bottom = rect.top + DOCK_PILL_BOTTOM.load(Ordering::SeqCst);
    (bottom > top && rect.right > rect.left).then_some((rect.left, top, rect.right, bottom))
}

/// Topo (relativo à janela da Dock) acima do qual janelas ancoradas devem
/// ficar. Em repouso é a área de hover (ícone ampliado + rótulo): o overlay
/// fica colado na Dock sem disputar espaço com a lupa. A zona reservada do
/// painel de janelas (8 linhas, transparente) só conta com o painel aberto —
/// contá-la sempre jogava o toast do ditado ~300 px acima da pílula.
fn anchor_rel_top(pill_top: i32, hover_top: i32, zone_top: i32, preview_open: bool) -> i32 {
    let mut top = if hover_top > 0 && hover_top < pill_top {
        hover_top
    } else {
        pill_top
    };
    if preview_open && zone_top > 0 && zone_top < top {
        top = zone_top;
    }
    top
}

/// Re-alinha a AppBar inferior após a barra nativa do Windows ser ocultada
/// (elimina o deslocamento residual de 48px no primeiro boot do Pulse Shell).
pub fn recheck_appbar() {
    let raw = DOCK_HWND.load(Ordering::SeqCst);
    if raw != 0 {
        unsafe {
            let _ = PostMessageW(
                Some(HWND(raw as *mut _)),
                WM_APP_RECHECK_APPBAR,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
}

/// Revela a Dock por alguns segundos quando o Pulse Runner é aberto pela tecla
/// Windows. Não bloqueia: apenas posta uma mensagem na thread da Dock.
pub fn reveal_from_shortcut() {
    let raw = DOCK_HWND.load(Ordering::SeqCst);
    if raw != 0 {
        unsafe {
            let _ = PostMessageW(
                Some(HWND(raw as *mut _)),
                WM_APP_REVEAL,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
}

/// Mantém a Dock visível enquanto o Pulse Runner estiver aberto.
pub fn hold_from_shortcut(hold: bool) {
    let raw = DOCK_HWND.load(Ordering::SeqCst);
    if raw != 0 {
        unsafe {
            let _ = PostMessageW(
                Some(HWND(raw as *mut _)),
                WM_APP_HOLD,
                WPARAM(usize::from(hold)),
                LPARAM(0),
            );
        }
    }
}

pub fn start(config: &BetaFeaturesConfig) -> Result<(), String> {
    if let Ok(mut cfg) = config_slot().lock() {
        *cfg = config.clone();
    }
    let mut guard = thread_slot().lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_some() && DOCK_RUNNING.load(Ordering::SeqCst) {
        let raw = DOCK_HWND.load(Ordering::SeqCst);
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
        .name("pulse-custom-dock".to_owned())
        .spawn(move || run_dock_thread(initial, ready_tx))
        .map_err(|e| format!("Falha ao iniciar a thread da Dock: {e}"))?;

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
            Err("A thread da Dock encerrou antes de inicializar.".to_owned())
        }
    }
}

pub fn stop() {
    let taken = thread_slot().lock().ok().and_then(|mut g| g.take());
    let raw = DOCK_HWND.load(Ordering::SeqCst);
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
    DOCK_RUNNING.store(false, Ordering::SeqCst);
    DOCK_HWND.store(0, Ordering::SeqCst);
    ITEM_COUNT.store(0, Ordering::SeqCst);
}

fn wait_thread_pumping_messages(handle: JoinHandle<()>) {
    use std::os::windows::io::AsRawHandle;
    let raw_handle = [HANDLE(handle.as_raw_handle())];
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let left = deadline
            .saturating_duration_since(Instant::now())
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

pub fn list_candidates() -> Vec<DockAppCandidate> {
    let config = crate::beta_features::load();
    let windows = enumerate_top_windows(HWND(std::ptr::null_mut()));
    let mut seen: HashMap<String, DockAppCandidate> = HashMap::new();

    for pinned in &config.dock_pinned_apps {
        let key = pinned.to_lowercase();
        let name = display_name_from_source(pinned);
        seen.insert(
            key,
            DockAppCandidate {
                name,
                exe_path: pinned.clone(),
                is_pinned: true,
                is_running: false,
            },
        );
    }

    for win in windows {
        let Some(src) = win.source else {
            continue;
        };
        let key = win.app_key.clone();
        if let Some(existing) = seen.get_mut(&key) {
            existing.is_running = true;
            if existing.name.is_empty() {
                existing.name = win.title;
            }
        } else {
            seen.insert(
                key,
                DockAppCandidate {
                    name: display_name_from_source(&src),
                    exe_path: src,
                    is_pinned: false,
                    is_running: true,
                },
            );
        }
    }

    let mut list: Vec<DockAppCandidate> = seen.into_values().collect();
    list.sort_by(|a, b| {
        b.is_pinned
            .cmp(&a.is_pinned)
            .then_with(|| b.is_running.cmp(&a.is_running))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    list
}

mod state;
use self::state::*;
mod widgets;
use self::widgets::*;

fn install_win_event_hooks() -> Vec<HWINEVENTHOOK> {
    let mut hooks = Vec::new();
    for (min, max) in [
        (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
        (EVENT_OBJECT_CREATE, EVENT_OBJECT_DESTROY),
        (EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_NAMECHANGE),
    ] {
        let hook = unsafe {
            SetWinEventHook(
                min,
                max,
                None,
                Some(win_event_proc),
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

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    _event: u32,
    _hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if id_object != 0 {
        return;
    }
    let raw = DOCK_HWND.load(Ordering::Relaxed);
    if raw != 0 {
        let _ = PostMessageW(
            Some(HWND(raw as *mut _)),
            WM_APP_REFRESH_ITEMS,
            WPARAM(0),
            LPARAM(0),
        );
    }
}

unsafe extern "system" fn dock_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DockState;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let state = &mut *ptr;

    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE),
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as f32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            // Ação no botão de baixo: não depende do WM_LBUTTONUP, que pode ser
            // perdido se o painel fechar/repintar entre o down e o up.
            if state.click_preview(x, y) {
                return LRESULT(0);
            }
            state.start_drag_candidate(x, y);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as f32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;

            if let Some((_, _, start_x)) = state.drag_source.as_ref() {
                if state.dragging || (x - *start_x).abs() >= 6.0 * state.scale {
                    state.dragging = true;
                    state.update_drag_preview(x);
                    state.mouse_x_target = None;
                    state.hovered_index = None;
                    state.hover_target = 0.0;
                    state.render();
                    return LRESULT(0);
                }
            }

            if let Some((_, start_x)) = state.widget_drag {
                if state.dragging || (x - start_x).abs() >= 6.0 * state.scale {
                    state.dragging = true;
                    state.update_widget_drag_preview(x);
                    state.render();
                    return LRESULT(0);
                }
            }

            if !state.tracking_mouse {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                if TrackMouseEvent(&mut tme).is_ok() {
                    state.tracking_mouse = true;
                }
            }

            // Painel de janelas aberto: o cursor nele não pode desfazer a lupa.
            if state.update_preview_hover(x, y) {
                return LRESULT(0);
            }

            state.apply_hover(x, y);
            state.update_preview_intent(x, y);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            state.tracking_mouse = false;
            if !state.menu_open {
                // Leave sintético (layered window movida/redimensionada) só pode
                // reassinar sobre pixel PINTADO. A altura do painel, a folga
                // lateral e o vão entre painel e pílula são alpha 0: reassinar
                // ali devolve WM_MOUSELEAVE na hora (laço na thread da Dock).
                // No vão o leave é engolido sem reassinar — a prévia fica aberta
                // no trajeto até o painel, o tracking volta no primeiro
                // WM_MOUSEMOVE sobre a parte pintada e, se o cursor sair de vez,
                // quem fecha é o tick (`update_visibility_state`).
                match state.leave_action() {
                    LeaveAction::Rearm => {
                        state.rearm_mouse_tracking();
                        return LRESULT(0);
                    }
                    LeaveAction::SwallowGap => return LRESULT(0),
                    LeaveAction::Close => {}
                }
                state.cancel_preview_timer();
                if state.preview_key.is_some() {
                    state.close_preview();
                    state.reposition_window();
                }
                state.mouse_x_target = None;
                state.hovered_index = None;
                state.hover_target = 0.0;
                state.start_animation();
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            // Captura perdida (ex.: Alt+Tab): aborta o arraste sem fazer clique.
            if state.dragging || state.drag_source.is_some() || state.widget_drag.is_some() {
                state.cancel_drag();
                state.render();
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as f32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            if state.click_preview(x, y) {
                return LRESULT(0);
            }
            state.finish_drag_or_click(x, y);
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let x = (lparam.0 & 0xFFFF) as i16 as f32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            state.cancel_preview_timer();
            state.close_preview();
            state.handle_right_click(x, y);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let sx = (lparam.0 & 0xFFFF) as i16 as i32;
            let sy = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let delta = ((wparam.0 >> 16) as u16) as i16;
            state.handle_wheel((sx - state.win_x) as f32, (sy - state.win_y) as f32, delta);
            LRESULT(0)
        }
        WM_TIMER => {
            // Com o menu de contexto modal aberto, pausar timers evita
            // redesenhar/mover a Dock e fechar o popup sob auto-hide.
            if !state.menu_open {
                match wparam.0 {
                    TIMER_RECONCILE_ID => {
                        // Com a Dock oculta não há o que desenhar: a varredura de
                        // janelas top-level só serve à próxima revelação, que
                        // reconstrói os itens antes de posicionar.
                        if reconcile_tick_deve_reconstruir(state.hidden_by_autohide) {
                            state.rebuild_items();
                            state.render();
                        }
                    }
                    TIMER_AUTOHIDE_ID => {
                        state.update_visibility_state();
                        state.flush_pending_refresh();
                    }
                    TIMER_ANIM_ID => {
                        state.step_animation();
                    }
                    TIMER_PREVIEW_ID => {
                        state.show_preview();
                    }
                    _ => {}
                }
            }
            LRESULT(0)
        }
        WM_APP_REFRESH_ITEMS => {
            // Ocultas, a Dock e a barra não desenham: reconstruir a cada evento
            // de janela do sistema gasta ~0,5% de um núcleo sem nada na tela.
            if refresh_items_deve_reconstruir(state.hidden_by_autohide) {
                if refresh_items_pode_reconstruir(state.last_refresh_ms_ago()) {
                    state.refresh_items_agora();
                } else {
                    // Rajada de eventos (`NAMECHANGE` ~10,4/s): um render por
                    // evento deixava a thread em ~2,9% de um núcleo. O pedido
                    // roda no próximo tick do auto-hide, dentro do cooldown.
                    state.refresh_pending = true;
                }
            }
            LRESULT(0)
        }
        WM_APP_APPLY_CONFIG => {
            if let Ok(cfg) = config_slot().lock() {
                state.config = cfg.clone();
            }
            state.sync_appbar();
            state.rebuild_items();
            state.update_visibility_state();
            state.render();
            LRESULT(0)
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => {
            let _ = ReplyMessage(LRESULT(0));
            state.reposition_window();
            state.sync_appbar();
            state.render();
            LRESULT(0)
        }
        WM_APP_RECHECK_APPBAR => {
            if let Some(space) = state.appbar_space.take() {
                space.close();
            }
            state.reposition_window();
            state.sync_appbar();
            state.render();
            LRESULT(0)
        }
        WM_APP_REVEAL => {
            state.reveal_until = Some(Instant::now() + Duration::from_millis(HOTKEY_REVEAL_MS));
            state.update_visibility_state();
            state.reassert_topmost();
            state.render();
            shell_log::info(
                "dock_visibility",
                format!(
                    "Revelada pela tecla Windows (fullscreen={})",
                    state.fullscreen_active
                ),
            );
            LRESULT(0)
        }
        WM_APP_HOLD => {
            let hold = wparam.0 != 0;
            if state.hold_from_launcher != hold {
                shell_log::info(
                    "dock_visibility",
                    format!(
                        "Runner {}; Dock {}",
                        if hold { "aberto" } else { "fechado" },
                        if hold { "presa" } else { "liberada" }
                    ),
                );
            }
            state.hold_from_launcher = hold;
            if !hold {
                // O toque que fecha o runner também dispara o reveal de ~2,5s;
                // descartá-lo faz a Dock sumir junto com o runner.
                state.reveal_until = None;
            }
            state.update_visibility_state();
            if hold && !state.hidden_by_autohide {
                state.reassert_topmost();
                state.render();
            }
            LRESULT(0)
        }
        WM_APP_SHUTDOWN => {
            if let Some(space) = state.appbar_space.take() {
                space.close();
            }
            PostQuitMessage(0);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn create_dock_fonts(
    dwrite: &IDWriteFactory,
    scale: f32,
) -> Result<
    (
        IDWriteTextFormat,
        IDWriteTextFormat,
        IDWriteTextFormat,
        IDWriteTextFormat,
    ),
    String,
> {
    let mut fonts: Option<IDWriteFontCollection> = None;
    let _ = unsafe { dwrite.GetSystemFontCollection(&mut fonts, false) };
    let has_font = |name: PCWSTR| {
        let mut idx = 0u32;
        let mut exists = windows::core::BOOL(0);
        fonts.as_ref().is_some_and(|f| {
            unsafe { f.FindFamilyName(name, &mut idx, &mut exists) }.is_ok() && exists.as_bool()
        })
    };
    let family = if has_font(w!("Segoe UI Variable Text")) {
        w!("Segoe UI Variable Text")
    } else {
        w!("Segoe UI")
    };

    let make = |weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT,
                size: f32,
                align: windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT|
     -> Result<IDWriteTextFormat, String> {
        unsafe {
            let fmt = dwrite
                .CreateTextFormat(
                    family,
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size * scale,
                    w!("pt-BR"),
                )
                .map_err(|e| format!("CreateTextFormat (Dock) falhou: {e}"))?;
            let _ = fmt.SetTextAlignment(align);
            let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            Ok(fmt)
        }
    };

    Ok((
        make(
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            11.5,
            DWRITE_TEXT_ALIGNMENT_CENTER,
        )?,
        make(DWRITE_FONT_WEIGHT_BOLD, 9.5, DWRITE_TEXT_ALIGNMENT_CENTER)?,
        make(
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            17.0,
            DWRITE_TEXT_ALIGNMENT_CENTER,
        )?,
        make(
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            11.5,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        )?,
    ))
}

/// Foca sem bloquear a thread da Dock: `SetForegroundWindow`/`SwitchToThisWindow`
/// podem sincronizar com a thread do app alvo (WM_ACTIVATE/SENDMESSAGE) e travar
/// a Dock por segundos quando o alvo está ocupado. O clique só dispara e segue.
pub(super) fn focus_window_async(hwnd: HWND) {
    let raw = hwnd.0 as isize;
    std::thread::spawn(move || {
        focus_window_reliable(HWND(raw as *mut _));
    });
}

fn focus_window_reliable(hwnd: HWND) {
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() {
            return;
        }
        // Para janelas minimizadas (incluindo WinUI 3 como WhatsApp),
        // SwitchToThisWindow restaura sem o bug de tela branca do SW_RESTORE.
        if IsIconic(hwnd).as_bool() {
            SwitchToThisWindow(hwnd, true);
            return;
        }
        let _ = SetForegroundWindow(hwnd);
        if GetForegroundWindow() == hwnd {
            return;
        }
        // Com o Iniciar (ou outro processo) em foco, o foreground lock recusa o
        // pedido. Anexar a fila de entrada à thread em foco libera a troca sem
        // injetar teclas (nada que um anti-cheat veja como input sintético).
        let foreground = GetForegroundWindow();
        let foreground_thread = GetWindowThreadProcessId(foreground, None);
        let own_thread = GetCurrentThreadId();
        if foreground_thread != 0 && foreground_thread != own_thread {
            let attached = AttachThreadInput(own_thread, foreground_thread, true).as_bool();
            let _ = BringWindowToTop(hwnd);
            let _ = SetForegroundWindow(hwnd);
            if attached {
                let _ = AttachThreadInput(own_thread, foreground_thread, false);
            }
        }
        if GetForegroundWindow() != hwnd {
            SwitchToThisWindow(hwnd, true);
        }
    }
}

/// Executáveis do Menu Iniciar/Pesquisa nativos do Windows 10/11.
const START_MENU_HOSTS: &[&str] = &[
    "startmenuexperiencehost.exe",
    "searchhost.exe",
    "searchapp.exe",
];

fn is_start_menu_window(hwnd: HWND) -> bool {
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    if pid == 0 {
        return false;
    }
    let Some(path) = crate::process_identity::image_path(pid) else {
        return false;
    };
    let name = path.rsplit(['\\', '/']).next().unwrap_or(&path);
    START_MENU_HOSTS
        .iter()
        .any(|host| name.eq_ignore_ascii_case(host))
}

fn rgba(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

fn primary_monitor_info() -> (RECT, RECT) {
    unsafe {
        let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut info).as_bool() {
            (info.rcMonitor, info.rcWork)
        } else {
            let fallback = RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            };
            (fallback, fallback)
        }
    }
}

fn primary_monitor_rect() -> RECT {
    primary_monitor_info().0
}

pub fn is_foreground_fullscreen_on_primary(own_hwnd: HWND) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_invalid() || fg == own_hwnd {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == std::process::id() {
            return false;
        }
        if GetWindowTextLengthW(fg) == 0 {
            return false;
        }
        let mut class_buf = [0u16; 64];
        let clen = GetClassNameW(fg, &mut class_buf).max(0) as usize;
        let class_name = String::from_utf16_lossy(&class_buf[..clen]);
        if matches!(
            class_name.as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
        ) {
            return false;
        }
        let mut rect = RECT::default();
        if GetWindowRect(fg, &mut rect).is_err() {
            return false;
        }
        let monitor = primary_monitor_rect();
        rect.left <= monitor.left
            && rect.top <= monitor.top
            && rect.right >= monitor.right
            && rect.bottom >= monitor.bottom
    }
}

fn enumerate_top_windows(self_hwnd: HWND) -> Vec<RunningWindow> {
    struct Ctx {
        self_hwnd: HWND,
        foreground: HWND,
        windows: Vec<RunningWindow>,
    }

    let mut ctx = Ctx {
        self_hwnd,
        foreground: unsafe { GetForegroundWindow() },
        windows: Vec::new(),
    };

    unsafe extern "system" fn callback(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
        let ctx = &mut *(lparam.0 as *mut Ctx);
        if hwnd == ctx.self_hwnd || !IsWindowVisible(hwnd).as_bool() {
            return windows::core::BOOL(1);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let topbar_raw = super::topbar::hwnd_raw();
        if topbar_raw != 0 && hwnd.0 as isize == topbar_raw {
            return windows::core::BOOL(1);
        }

        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
            return windows::core::BOOL(1);
        }
        let has_owner = GetWindow(hwnd, GW_OWNER)
            .map(|h| !h.is_invalid())
            .unwrap_or(false);
        if has_owner && (ex_style & WS_EX_APPWINDOW.0) == 0 {
            return windows::core::BOOL(1);
        }

        let mut cloaked: u32 = 0;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut _ as *mut _,
            size_of::<u32>() as u32,
        );
        if cloaked != 0 {
            return windows::core::BOOL(1);
        }

        let title_len = GetWindowTextLengthW(hwnd);
        if title_len <= 0 {
            return windows::core::BOOL(1);
        }
        let mut title_buf = vec![0u16; (title_len + 1) as usize];
        let copied = GetWindowTextW(hwnd, &mut title_buf);
        let title = String::from_utf16_lossy(&title_buf[..copied.max(0) as usize])
            .trim()
            .to_owned();
        if title.is_empty() || title == "Program Manager" {
            return windows::core::BOOL(1);
        }

        let mut class_buf = [0u16; 64];
        let clen = GetClassNameW(hwnd, &mut class_buf).max(0) as usize;
        let class_name = String::from_utf16_lossy(&class_buf[..clen]);
        if matches!(
            class_name.as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
        ) {
            return windows::core::BOOL(1);
        }

        let exe_path = resolve_host_exe_path(pid);
        let (app_key, source) = match exe_path {
            Some(ref path)
                if Path::new(path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.eq_ignore_ascii_case("ApplicationFrameHost.exe")) =>
            {
                if let Some(aumid) = window_aumid(hwnd) {
                    (
                        format!("aumid:{}", aumid.to_lowercase()),
                        Some(format!("{APPS_FOLDER}{aumid}")),
                    )
                } else {
                    (format!("hwnd-{}", hwnd.0 as isize), None)
                }
            }
            Some(path) => (source_key(&path), Some(path)),
            None => (format!("hwnd-{}", hwnd.0 as isize), None),
        };

        ctx.windows.push(RunningWindow {
            hwnd,
            title,
            app_key,
            source,
            is_foreground: hwnd == ctx.foreground,
        });

        windows::core::BOOL(1)
    }

    unsafe {
        let _ = EnumWindows(Some(callback), LPARAM(&mut ctx as *mut Ctx as isize));
    }
    ctx.windows
}

fn window_aumid(hwnd: HWND) -> Option<String> {
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(hwnd).ok()?;
        let value = store.GetValue(&PKEY_AUMID).ok()?;
        let id = value.to_string();
        (!id.is_empty()).then_some(id)
    }
}

fn source_key(source: &str) -> String {
    if let Some(aumid) = source.strip_prefix(APPS_FOLDER) {
        return format!("aumid:{}", aumid.to_lowercase());
    }
    let lower = source.to_lowercase();
    let mut parts: Vec<String> = Vec::new();
    for segment in lower.split(['\\', '/']) {
        // Pastas `app-1.2.3` (Squirrel/Electron) trocam a cada atualização do app.
        if is_version_segment(segment) {
            continue;
        }
        parts.push(normalize_package_segment(segment));
    }
    parts.join("\\")
}

/// `app-1.0.9271`, `app-4.38.125`: pasta de versão de app Electron.
fn is_version_segment(segment: &str) -> bool {
    let Some(rest) = segment.strip_prefix("app-") else {
        return false;
    };
    let groups: Vec<&str> = rest.split('.').collect();
    groups.len() >= 2
        && groups
            .iter()
            .all(|group| !group.is_empty() && group.chars().all(|c| c.is_ascii_digit()))
}

/// `Pacote_1.2.3.0_x64__hash` → `Pacote__hash`: o nome do pacote MSIX muda de
/// versão a cada update e o caminho em `WindowsApps` deixava de casar com o fixado.
fn normalize_package_segment(segment: &str) -> String {
    let Some((_, hash)) = segment.rsplit_once("__") else {
        return segment.to_owned();
    };
    let Some((name, _)) = segment.split_once('_') else {
        return segment.to_owned();
    };
    if name.is_empty() || hash.is_empty() {
        return segment.to_owned();
    }
    format!("{name}__{hash}")
}

fn display_name_from_source(source: &str) -> String {
    if let Some(aumid) = source.strip_prefix(APPS_FOLDER) {
        let base = aumid.split('!').next().unwrap_or(aumid);
        let pkg = base.split('_').next().unwrap_or(base);
        let raw = pkg.rsplit('.').next().unwrap_or(pkg);
        return prettify_dock_name(raw);
    }
    let stem = Path::new(source)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .trim();
    if stem.is_empty() {
        return source.to_owned();
    }
    // O stem de jogos costuma ser técnico (`Marvel-Win64-Shipping.exe`);
    // o nome oficial vem do recurso de versão do PE.
    let prettified = prettify_dock_name(stem);
    let friendly = (!prettified.eq_ignore_ascii_case(stem)).then_some(prettified.as_str());
    let official = crate::process_identity::official_name_for_path(source);
    crate::process_identity::choose_display_name(stem, official.as_deref(), friendly)
}

/// Identifica executáveis de runtime/interpretador genérico (Python, Java, Electron, Node...)
/// cuja identidade visual e nome pertencem à janela do aplicativo hospedado, não ao binário host.
pub(super) fn is_generic_runtime_exe(source: &str) -> bool {
    let Some(stem) = Path::new(source).file_stem().and_then(|s| s.to_str()) else {
        return false;
    };
    let lower = stem.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "python"
            | "pythonw"
            | "py"
            | "pyw"
            | "java"
            | "javaw"
            | "electron"
            | "node"
            | "deno"
            | "bun"
    ) || lower.strip_prefix("python").is_some_and(|rest| {
        let rest = rest.strip_suffix('w').unwrap_or(rest);
        !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit() || c == '.')
    })
}

/// Usa o título da janela quando o executável é um runtime genérico ou não fornece
/// um nome oficial (jogos com anti-cheat costumam ter só o nome técnico no PE).
fn display_name_from_source_with_title(source: &str, window_title: &str) -> String {
    if is_generic_runtime_exe(source) && !window_title.is_empty() {
        return window_title.chars().take(28).collect();
    }
    let resolved = display_name_from_source(source);
    let stem = Path::new(source)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    if resolved.eq_ignore_ascii_case(stem) && !window_title.is_empty() {
        return window_title.chars().take(28).collect();
    }
    resolved
}

fn prettify_dock_name(stem: &str) -> String {
    // O catálogo e a capitalização vivem em `process_identity` para a dock e o
    // mixer de áudio mostrarem o mesmo nome para o mesmo binário.
    crate::process_identity::humanize_app_name(stem)
}

/// Título de janela que é só um identificador (`immersivecontrolpanel`) não
/// comunica nada no tooltip. Só humaniza quando a string inteira parece
/// técnica: sem espaços e toda minúscula (ou com `%`, `@`, `_`), o que nunca
/// acontece com um título real de documento.
fn humanize_title_if_technical(raw: &str) -> String {
    let single = !raw.chars().any(char::is_whitespace);
    let technical = raw.chars().any(|c| matches!(c, '%' | '@' | '_' | '\\'))
        || (raw.chars().any(char::is_alphabetic) && raw.chars().all(|c| !c.is_uppercase()));
    if single && technical {
        crate::process_identity::humanize_app_name(raw)
    } else {
        raw.to_string()
    }
}

fn menu_window_title(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let len = unsafe { GetWindowTextW(hwnd, &mut buf) }.max(0) as usize;
    let raw = humanize_title_if_technical(&String::from_utf16_lossy(&buf[..len]));
    let mut short: String = raw.chars().take(54).collect();
    if raw.chars().count() > 54 {
        short.push('…');
    }
    if short.is_empty() {
        "Janela sem título".to_owned()
    } else {
        short.replace('&', "&&")
    }
}

/// Título curto (sem o escape de menu) para rótulos e lista de janelas do hover.
fn short_window_title(hwnd: HWND, max: usize) -> String {
    let mut buf = [0u16; 512];
    let len = unsafe { GetWindowTextW(hwnd, &mut buf) }.max(0) as usize;
    humanize_title_if_technical(String::from_utf16_lossy(&buf[..len]).trim())
        .chars()
        .take(max)
        .collect()
}

fn launch_source(source: &str) {
    let target = if source.starts_with(APPS_FOLDER) {
        source.to_owned()
    } else {
        store_app_id(source)
            .or_else(|| resolve_existing_exe_path(source))
            .unwrap_or_else(|| source.to_owned())
    };
    // Clique no próprio Pulse fixado na Dock: abre a janela principal direto
    // sem spawnar uma segunda instância (evita UIPI quando elevado).
    if Path::new(&target)
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("pulse-windows.exe"))
    {
        super::open_main_window();
        return;
    }
    // Pulse elevado: o app abre pelo Explorer, sem herdar o administrador.
    if crate::shell_launch::try_open_unelevated(&target, None) {
        return;
    }
    let wide: Vec<u16> = OsStr::new(&target)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let _ = ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Se um `.exe` dentro de uma pasta versionada (`...\Discord\app-1.0.9268\Discord.exe`)
/// deixou de existir após auto-update, procura a pasta `app-*` mais recente com o mesmo binário.
pub(super) fn resolve_existing_exe_path(src: &str) -> Option<String> {
    let path = Path::new(src);
    if path.is_file() {
        return None;
    }
    let file_name = path.file_name()?;
    let parent = path.parent()?;
    let parent_name = parent.file_name()?.to_str()?;
    if !parent_name.to_ascii_lowercase().starts_with("app-") {
        return None;
    }
    let grand_parent = parent.parent()?;
    let entries = std::fs::read_dir(grand_parent).ok()?;
    let mut candidates: Vec<(Vec<u64>, std::path::PathBuf)> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_dir()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.to_ascii_lowercase().starts_with("app-"))
        })
        .filter_map(|p| {
            let exe = p.join(file_name);
            if !exe.is_file() {
                return None;
            }
            let folder = p.file_name()?.to_str()?;
            let version = parse_app_version_tuple(folder);
            Some((version, exe))
        })
        .collect();
    candidates.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    candidates
        .pop()
        .map(|(_, p)| p.to_string_lossy().into_owned())
}

fn parse_app_version_tuple(folder: &str) -> Vec<u64> {
    folder
        .strip_prefix("app-")
        .or_else(|| folder.strip_prefix("APP-"))
        .unwrap_or(folder)
        .split('.')
        .map(|part| part.parse::<u64>().unwrap_or(0))
        .collect()
}

/// Resolve `shell:AppsFolder\<Família>!<Id>` para apps da Microsoft Store fixados
/// pelo caminho do `.exe` dentro de `WindowsApps`.
///
/// Quando o pacote MSIX atualiza, a pasta antiga em `WindowsApps` deixa de existir.
/// Nesse caso, consulta a API AppModel (`FindPackagesByPackageFamily` +
/// `GetPackagePathByFullName`) para localizar a versão atual da mesma família e
/// ler o `AppxManifest.xml` vigente.
pub fn store_app_id(path: &str) -> Option<String> {
    const DIR: &str = "\\windowsapps\\";
    let lower = path.to_lowercase();
    let i = lower.find(DIR)? + DIR.len();
    let (folder, exe) = path[i..].split_once('\\')?;
    let parts: Vec<&str> = folder.split('_').collect();
    let [name, _, _, _, publisher] = parts[..] else {
        return None;
    };
    let family = format!("{name}_{publisher}");
    let windowsapps_root = Path::new(&path[..i]);

    // 1. Caminho exato salvo (caso rápido quando o pacote não atualizou).
    if let Ok(manifest) =
        std::fs::read_to_string(windowsapps_root.join(folder).join("AppxManifest.xml"))
    {
        if let Some(id) = parse_manifest_app_id(&manifest, exe, &family) {
            return Some(id);
        }
    }

    // 2. Pacote atualizado: resolve pastas instaladas via Win32 AppModel (funciona
    //    sem permissão de listagem em `C:\Program Files\WindowsApps`).
    for pkg_dir in find_installed_package_paths(&family) {
        if let Ok(manifest) = std::fs::read_to_string(pkg_dir.join("AppxManifest.xml")) {
            if let Some(id) = parse_manifest_app_id(&manifest, exe, &family) {
                return Some(id);
            }
        }
    }

    // 3. Fallback por varredura do diretório pai (útil em testes unitários e
    //    quando o diretório permite leitura direta).
    if let Ok(entries) = std::fs::read_dir(windowsapps_root) {
        let prefix = format!("{}_", name.to_ascii_lowercase());
        let suffix = format!("__{}", publisher.to_ascii_lowercase());
        let mut sibling_dirs: Vec<std::path::PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_dir()
                    && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                        let lower_n = n.to_ascii_lowercase();
                        lower_n.starts_with(&prefix) && lower_n.ends_with(&suffix)
                    })
            })
            .collect();
        sibling_dirs.sort();
        for dir in sibling_dirs.into_iter().rev() {
            if let Ok(manifest) = std::fs::read_to_string(dir.join("AppxManifest.xml")) {
                if let Some(id) = parse_manifest_app_id(&manifest, exe, &family) {
                    return Some(id);
                }
            }
        }
    }

    None
}

/// Consulta os diretórios de instalação ativos de uma `PackageFamilyName` via
/// `FindPackagesByPackageFamily` + `GetPackagePathByFullName` (`kernel32.dll`).
fn find_installed_package_paths(family: &str) -> Vec<std::path::PathBuf> {
    let family_h = HSTRING::from(family);
    let mut count: u32 = 0;
    let mut buf_len: u32 = 0;
    let err = unsafe {
        FindPackagesByPackageFamily(
            &family_h,
            PACKAGE_FILTER_HEAD,
            &mut count,
            None,
            &mut buf_len,
            None,
            None,
        )
    };
    if err != ERROR_INSUFFICIENT_BUFFER || count == 0 || buf_len == 0 {
        return Vec::new();
    }

    let mut ptrs = vec![PWSTR::null(); count as usize];
    let mut buf = vec![0u16; buf_len as usize];
    let err = unsafe {
        FindPackagesByPackageFamily(
            &family_h,
            PACKAGE_FILTER_HEAD,
            &mut count,
            Some(ptrs.as_mut_ptr()),
            &mut buf_len,
            Some(PWSTR(buf.as_mut_ptr())),
            None,
        )
    };
    if err != ERROR_SUCCESS {
        return Vec::new();
    }

    let mut dirs = Vec::new();
    for full_name_ptr in ptrs.into_iter().take(count as usize) {
        if full_name_ptr.is_null() {
            continue;
        }
        let mut path_len: u32 = 0;
        let err = unsafe { GetPackagePathByFullName(PCWSTR(full_name_ptr.0), &mut path_len, None) };
        if err != ERROR_INSUFFICIENT_BUFFER || path_len == 0 {
            continue;
        }
        let mut path_buf = vec![0u16; path_len as usize];
        let err = unsafe {
            GetPackagePathByFullName(
                PCWSTR(full_name_ptr.0),
                &mut path_len,
                Some(PWSTR(path_buf.as_mut_ptr())),
            )
        };
        if err == ERROR_SUCCESS {
            let trimmed_len = path_buf
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(path_buf.len());
            if trimmed_len > 0 {
                dirs.push(std::path::PathBuf::from(String::from_utf16_lossy(
                    &path_buf[..trimmed_len],
                )));
            }
        }
    }
    dirs
}

/// Extrai `shell:AppsFolder\<Família>!<Id>` do conteúdo de um `AppxManifest.xml`.
///
/// Prioridade:
/// 1. `<Application>` com `Executable` exato (normalizando `/` e `\`).
/// 2. `<Application>` cujo nome de arquivo de `Executable` casa com o `.exe`.
/// 3. Primeiro `<Application>` visível (sem `AppListEntry="none"`), para sobreviver
///    a pacotes que renomearam o binário interno entre versões.
fn parse_manifest_app_id(manifest: &str, exe: &str, family: &str) -> Option<String> {
    let exe_norm = exe.replace('/', "\\");
    let exe_file_name = Path::new(&exe_norm)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&exe_norm);

    let mut filename_match: Option<String> = None;
    let mut visible_fallback: Option<String> = None;

    let mut rest = manifest;
    while let Some(pos) = rest.find("<Application") {
        rest = &rest[pos + "<Application".len()..];
        // Exige whitespace logo após `<Application` para não casar `<Applications>`.
        if !rest
            .as_bytes()
            .first()
            .is_some_and(|b| b.is_ascii_whitespace())
        {
            continue;
        }
        let Some(tag_end) = rest.find('>') else {
            break;
        };
        let open_tag = &rest[..tag_end];
        let Some(id) = xml_attr(open_tag, "Id") else {
            continue;
        };

        if let Some(raw_exec) = xml_attr(open_tag, "Executable") {
            let exec_norm = raw_exec.replace('/', "\\");
            if exec_norm.eq_ignore_ascii_case(&exe_norm) {
                return Some(format!("{APPS_FOLDER}{family}!{id}"));
            }
            if filename_match.is_none()
                && Path::new(&exec_norm)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.eq_ignore_ascii_case(exe_file_name))
            {
                filename_match = Some(format!("{APPS_FOLDER}{family}!{id}"));
            }
        }

        if visible_fallback.is_none() {
            let block_end = rest.find("</Application>").unwrap_or(tag_end);
            let block = &rest[..block_end];
            let is_hidden =
                xml_attr(block, "AppListEntry").is_some_and(|v| v.eq_ignore_ascii_case("none"));
            if !is_hidden {
                visible_fallback = Some(format!("{APPS_FOLDER}{family}!{id}"));
            }
        }
    }

    filename_match.or(visible_fallback)
}

fn xml_attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let needle = format!("{name}=\"");
    let mut offset = 0;
    while let Some(rel) = tag[offset..].find(&needle) {
        let abs = offset + rel;
        let preceded_by_ws = abs == 0 || tag.as_bytes()[abs - 1].is_ascii_whitespace();
        let val_start = abs + needle.len();
        if preceded_by_ws {
            let val_len = tag[val_start..].find('"')?;
            return Some(&tag[val_start..val_start + val_len]);
        }
        offset = val_start;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_key_ignores_versioned_install_folders() {
        let old_discord =
            source_key(r"C:\Users\dev\AppData\Local\Discord\app-1.0.9271\Discord.exe");
        let new_discord =
            source_key(r"C:\Users\dev\AppData\Local\Discord\app-1.0.9273\Discord.exe");
        assert_eq!(old_discord, new_discord);

        let old_term = source_key(
            r"C:\Program Files\WindowsApps\Microsoft.WindowsTerminal_1.25.3131.0_x64__8wekyb3d8bbwe\WindowsTerminal.exe",
        );
        let new_term = source_key(
            r"C:\Program Files\WindowsApps\Microsoft.WindowsTerminal_1.26.1.0_x64__8wekyb3d8bbwe\WindowsTerminal.exe",
        );
        assert_eq!(old_term, new_term);

        let code = source_key(r"C:\Users\dev\AppData\Local\Programs\Microsoft VS Code\Code.exe");
        assert_ne!(old_discord, code);
        assert_eq!(
            source_key(r"C:\Program Files\Google\Chrome\Application\chrome.exe"),
            r"c:\program files\google\chrome\application\chrome.exe"
        );
        assert!(!is_version_segment("app-1"));
        assert!(is_version_segment("app-4.38.125"));
    }

    #[test]
    fn store_app_id_resolves_windowsapps_manifest() {
        let root = std::env::temp_dir()
            .join(format!("pulse-dock-test-{}", std::process::id()))
            .join("WindowsApps");
        let pkg = root.join("5319275A.WhatsAppDesktop_2.2645.101.0_x64__cv1g1gvanyjgm");
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::write(
            pkg.join("AppxManifest.xml"),
            r#"<Applications><Application Id="App" Executable="WhatsApp.Root.exe" /></Applications>"#,
        )
        .unwrap();
        let exe = pkg.join("WhatsApp.Root.exe").display().to_string();
        assert_eq!(
            store_app_id(&exe).as_deref(),
            Some("shell:AppsFolder\\5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App")
        );
        let _ = std::fs::remove_dir_all(root.parent().unwrap());
    }

    #[test]
    fn store_app_id_resolves_updated_msix_package_when_old_folder_is_gone() {
        let root = std::env::temp_dir()
            .join(format!("pulse-dock-msix-upgrade-{}", std::process::id()))
            .join("WindowsApps");
        let new_pkg = root.join("5319275A.WhatsAppDesktop_2.2650.10.0_x64__cv1g1gvanyjgm");
        std::fs::create_dir_all(&new_pkg).unwrap();
        std::fs::write(
            new_pkg.join("AppxManifest.xml"),
            "<Applications>\n  <Application\n\tId=\"App\"\n\tExecutable=\"WhatsApp.Root.exe\"\n\tEntryPoint=\"Windows.FullTrustApplication\" />\n</Applications>",
        )
        .unwrap();
        // Caminho antigo salvo no beta-features.json (pasta não existe mais).
        let stale_exe = root
            .join("5319275A.WhatsAppDesktop_2.2647.101.0_x64__cv1g1gvanyjgm")
            .join("WhatsApp.Root.exe")
            .display()
            .to_string();
        assert_eq!(
            store_app_id(&stale_exe).as_deref(),
            Some("shell:AppsFolder\\5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App")
        );
        let _ = std::fs::remove_dir_all(root.parent().unwrap());
    }

    #[test]
    fn parse_manifest_app_id_handles_multiline_and_skips_hidden_helpers() {
        let manifest = r#"
<Applications>
  <Application
    Id="CodexChromeNativeHost"
    Executable="app\helper.exe"
    EntryPoint="Windows.FullTrustApplication">
    <uap:VisualElements DisplayName="Helper" AppListEntry="none" />
  </Application>
  <Application
    Id="App"
    Executable="app/ChatGPT.exe"
    EntryPoint="Windows.FullTrustApplication">
    <uap:VisualElements DisplayName="ChatGPT" />
  </Application>
</Applications>"#;
        assert_eq!(
            parse_manifest_app_id(manifest, r"app\ChatGPT.exe", "OpenAI.Codex_2p2nqsd0c76g0")
                .as_deref(),
            Some("shell:AppsFolder\\OpenAI.Codex_2p2nqsd0c76g0!App")
        );
        // Mesmo que o binário mude de nome numa atualização futura, cai no app visível (ignora AppListEntry="none").
        assert_eq!(
            parse_manifest_app_id(manifest, r"app\Renamed.exe", "OpenAI.Codex_2p2nqsd0c76g0")
                .as_deref(),
            Some("shell:AppsFolder\\OpenAI.Codex_2p2nqsd0c76g0!App")
        );
    }

    #[test]
    fn resolve_existing_exe_path_picks_highest_numeric_app_version() {
        let base = std::env::temp_dir().join(format!("pulse-dock-squirrel-{}", std::process::id()));
        let v_old = base.join("app-1.0.9274");
        let v_new = base.join("app-1.0.10000");
        std::fs::create_dir_all(&v_old).unwrap();
        std::fs::create_dir_all(&v_new).unwrap();
        std::fs::write(v_old.join("Discord.exe"), b"").unwrap();
        std::fs::write(v_new.join("Discord.exe"), b"").unwrap();

        let missing = base.join("app-1.0.9270").join("Discord.exe");
        let resolved = resolve_existing_exe_path(&missing.display().to_string());
        assert_eq!(
            resolved,
            Some(v_new.join("Discord.exe").display().to_string())
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn generic_runtime_exe_prefers_window_title_over_interpreter_name() {
        assert!(is_generic_runtime_exe(r"C:\Proj\.venv\Scripts\pythonw.exe"));
        assert!(is_generic_runtime_exe(r"C:\Python314\python3.14.exe"));
        assert!(is_generic_runtime_exe(
            r"C:\Program Files\Java\bin\javaw.exe"
        ));
        assert!(is_generic_runtime_exe(r"C:\app\electron.exe"));
        assert!(!is_generic_runtime_exe(
            r"C:\Program Files\JetBrains\pycharm64.exe"
        ));
        assert!(!is_generic_runtime_exe(r"C:\Apps\Discord.exe"));

        assert_eq!(
            display_name_from_source_with_title(r"C:\Proj\.venv\Scripts\pythonw.exe", "FramePilot"),
            "FramePilot"
        );
        // Sem título de janela, mantém o fallback do executável.
        assert!(
            !display_name_from_source_with_title(r"C:\Proj\.venv\Scripts\pythonw.exe", "")
                .is_empty()
        );
    }

    /// Braço do timer de reconciliação no `WM_TIMER`, até o timer seguinte.
    fn bloco_do_timer_reconcile(fonte: &str) -> &str {
        let ini = fonte
            .find("TIMER_RECONCILE_ID => {")
            .expect("braço do timer de reconciliação sumiu do fonte");
        let fim = fonte[ini..]
            .find("TIMER_AUTOHIDE_ID => {")
            .map(|i| ini + i)
            .unwrap_or(fonte.len());
        &fonte[ini..fim]
    }

    /// A varredura de janelas do timer de reconciliação só pode rodar com a Dock
    /// visível: oculta, ela gasta 0,51 ms por chamada (5 janelas) a cada 1,1 s
    /// sem nada para desenhar — `render` já retorna cedo.
    fn reconcile_varre_janelas_com_a_dock_oculta(fonte: &str) -> bool {
        let braco = bloco_do_timer_reconcile(fonte);
        braco.contains("state.rebuild_items()")
            && !braco.contains("reconcile_tick_deve_reconstruir")
    }

    #[test]
    fn reconcile_nao_varre_janelas_com_a_dock_oculta() {
        let fonte = include_str!("dock_window.rs");
        assert!(
            !reconcile_varre_janelas_com_a_dock_oculta(fonte),
            "o timer de reconciliação voltou a reconstruir os itens com a Dock oculta"
        );
        let braco = bloco_do_timer_reconcile(fonte);
        assert!(braco.contains("reconcile_tick_deve_reconstruir(state.hidden_by_autohide)"));
        assert!(braco.contains("state.render()"));
    }

    #[test]
    fn invariante_do_reconcile_pega_a_forma_antiga() {
        let antigo = "match wparam.0 {\n    TIMER_RECONCILE_ID => {\n        state.rebuild_items();\n        state.render();\n    }\n    TIMER_AUTOHIDE_ID => {\n";
        assert!(reconcile_varre_janelas_com_a_dock_oculta(antigo));
    }

    #[test]
    fn reconcile_tick_ignora_dock_oculta_por_auto_hide() {
        assert!(!reconcile_tick_deve_reconstruir(true));
        assert!(reconcile_tick_deve_reconstruir(false));
    }

    /// Braço do `WM_APP_REFRESH_ITEMS` no `wndproc`, até o `WM_APP_APPLY_CONFIG`.
    fn bloco_do_refresh_items(fonte: &str) -> &str {
        let ini = fonte
            .find("WM_APP_REFRESH_ITEMS => {")
            .expect("braço do WM_APP_REFRESH_ITEMS sumiu do fonte");
        let fim = fonte[ini..]
            .find("WM_APP_APPLY_CONFIG => {")
            .map(|i| ini + i)
            .unwrap_or(fonte.len());
        &fonte[ini..fim]
    }

    /// `WM_APP_REFRESH_ITEMS` é postado ~12,6 vezes por segundo pelos hooks
    /// (`NAMECHANGE` 10,4/s, `CREATE` 2,0/s, `DESTROY` 0,15/s) e cada
    /// reconstrução gasta uma `enumerate_top_windows` (0,56 ms com 5 janelas):
    /// com a Dock oculta o braço não pode reconstruir nem desenhar.
    fn refresh_items_reconstroi_com_a_dock_oculta(fonte: &str) -> bool {
        let braco = bloco_do_refresh_items(fonte);
        braco.contains("state.rebuild_items()") && !braco.contains("refresh_items_deve_reconstruir")
    }

    #[test]
    fn refresh_items_nao_reconstroi_com_a_dock_oculta() {
        let fonte = include_str!("dock_window.rs");
        assert!(
            !refresh_items_reconstroi_com_a_dock_oculta(fonte),
            "WM_APP_REFRESH_ITEMS voltou a reconstruir os itens com a Dock oculta"
        );
        let braco = bloco_do_refresh_items(fonte);
        assert!(braco.contains("refresh_items_deve_reconstruir(state.hidden_by_autohide)"));
        assert!(braco.contains("state.refresh_items_agora()"));
    }

    #[test]
    fn invariante_do_refresh_items_pega_a_forma_antiga() {
        let antigo = "WM_APP_REFRESH_ITEMS => {\n    state.rebuild_items();\n    state.render();\n    LRESULT(0)\n}\nWM_APP_APPLY_CONFIG => {\n";
        assert!(refresh_items_reconstroi_com_a_dock_oculta(antigo));
    }

    #[test]
    fn refresh_items_ignora_dock_oculta_por_auto_hide() {
        assert!(!refresh_items_deve_reconstruir(true));
        assert!(refresh_items_deve_reconstruir(false));
    }

    /// Sem cooldown, cada evento de janela virava `rebuild_items` + `render`:
    /// ~12,6 por segundo, ~2,2 ms cada = 2,9% de um núcleo com o cursor parado
    /// sobre a Dock.
    fn refresh_items_sem_cooldown(fonte: &str) -> bool {
        let braco = bloco_do_refresh_items(fonte);
        braco.contains("state.rebuild_items()") && !braco.contains("refresh_items_pode_reconstruir")
    }

    #[test]
    fn refresh_items_por_evento_respeita_o_cooldown() {
        let fonte = include_str!("dock_window.rs");
        assert!(
            !refresh_items_sem_cooldown(fonte),
            "WM_APP_REFRESH_ITEMS voltou a reconstruir a cada evento, sem cooldown"
        );
        let braco = bloco_do_refresh_items(fonte);
        assert!(braco.contains("refresh_items_pode_reconstruir(state.last_refresh_ms_ago())"));
        assert!(braco.contains("state.refresh_pending = true"));
    }

    #[test]
    fn invariante_do_cooldown_pega_a_forma_antiga() {
        let antigo = "WM_APP_REFRESH_ITEMS => {\n    if refresh_items_deve_reconstruir(state.hidden_by_autohide) {\n        state.rebuild_items();\n        state.render();\n    }\n    LRESULT(0)\n}\nWM_APP_APPLY_CONFIG => {\n";
        assert!(refresh_items_sem_cooldown(antigo));
    }

    #[test]
    fn refresh_items_espera_o_cooldown_entre_eventos() {
        assert!(refresh_items_pode_reconstruir(None));
        assert!(!refresh_items_pode_reconstruir(Some(0)));
        assert!(!refresh_items_pode_reconstruir(Some(
            REFRESH_MIN_INTERVAL_MS - 1
        )));
        assert!(refresh_items_pode_reconstruir(Some(
            REFRESH_MIN_INTERVAL_MS
        )));
    }

    /// O pedido que cai no cooldown precisa de consumidor: sem o flush no tick
    /// do auto-hide ele nunca viraria reconstrução.
    #[test]
    fn tick_do_auto_hide_consome_o_pedido_pendente() {
        let fonte = include_str!("dock_window.rs");
        let ini = fonte
            .find("TIMER_AUTOHIDE_ID => {")
            .expect("braço do timer do auto-hide sumiu do fonte");
        let fim = fonte[ini..]
            .find("TIMER_ANIM_ID => {")
            .map(|i| ini + i)
            .unwrap_or(fonte.len());
        assert!(fonte[ini..fim].contains("state.flush_pending_refresh()"));
        let estado = include_str!("dock_window/state/mod.rs");
        let helper = estado
            .find("fn refresh_items_agora")
            .map(|i| &estado[i..i + 400])
            .unwrap_or("");
        assert!(helper.contains("self.rebuild_items()"));
        assert!(helper.contains("self.render()"));
    }

    /// A revelação precisa reconstruir os itens que ficaram parados enquanto a Dock
    /// esteve oculta — sem isso a primeira pintura mostra a janela antiga.
    fn revelacao_reconstroi_itens(fonte: &str) -> bool {
        let ini = fonte
            .find("fn update_visibility_state")
            .expect("update_visibility_state sumiu do fonte");
        let fim = fonte[ini..]
            .find("} else if !self.hidden_by_autohide && forced_visible")
            .map(|i| ini + i)
            .unwrap_or(fonte.len());
        let bloco = &fonte[ini..fim];
        let Some(pos) = bloco.find("} else if was_hidden {") else {
            return false;
        };
        bloco[pos..].contains("self.rebuild_items();")
    }

    #[test]
    fn revelacao_reconstroi_os_itens_da_dock() {
        let fonte = include_str!("dock_window/state/mod.rs");
        assert!(
            revelacao_reconstroi_itens(fonte),
            "a revelação da Dock deixou de reconstruir os itens (timer de reconciliação não roda oculto)"
        );
    }

    #[test]
    fn invariante_da_revelacao_pega_a_forma_antiga() {
        let antigo = "fn update_visibility_state(&mut self) {\n    } else if was_hidden {\n        self.reveal_instant = Instant::now();\n    }\n} else if !self.hidden_by_autohide && forced_visible {\n";
        assert!(!revelacao_reconstroi_itens(antigo));
    }
}
