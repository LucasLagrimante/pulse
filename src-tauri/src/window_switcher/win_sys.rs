//! Pulse Alt+Tab no Windows.
//!
//! - Teclado: hook `WH_KEYBOARD_LL` numa thread própria, em prioridade máxima.
//!   O callback só decide ([`model::AltTabKeys`]) e repassa por
//!   `PostThreadMessageW` para a thread de despacho, que chama a sessão: um
//!   hook LL que estoura o `LowLevelHooksTimeout` é removido em silêncio pelo
//!   Windows. Sem o hook (função desligada, Pulse fechado ou caído) o Alt+Tab
//!   do Windows volta sozinho: não há atalho do sistema a restaurar.
//! - Ao soltar o Alt depois de um Tab engolido, o hook injeta uma tecla
//!   neutra ([`model::VK_DUMMY`]) antes da soltura: sem ela o app em foco veria
//!   um Alt "sozinho" e abriria a barra de menu.
//! - Janelas: as mesmas regras da barra de tarefas (visível, sem
//!   `WS_EX_TOOLWINDOW`, sem dono ou com `WS_EX_APPWINDOW`, não "cloaked").
//!   Ordem de uso pelo `EVENT_SYSTEM_FOREGROUND` e, para quem nunca foi vista
//!   ativa, pela ordem Z.
//! - Miniaturas: `PrintWindow(PW_RENDERFULLCONTENT)`, que pega a janela
//!   inteira mesmo coberta; minimizada fica com a última captura.
//! - Painel: janela opaca do tamanho exato do painel, canto arredondado pelo
//!   DWM (AGENTS.md 4.5), mostrada com `SW_SHOWNOACTIVATE`: a janela atual
//!   continua em foco até a escolha.
//! - Janela elevada (administrador) em foco: o hook de um processo comum não
//!   vê as teclas dela e o Alt+Tab do Windows aparece no lugar.

use super::model::{self, AltTabKeys, Handler, HookDecision, HookEvent, KeyAction};
use super::session::SwitcherWindow;
use super::thumbs;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::mem::size_of;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tauri::{AppHandle, WebviewWindow};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, SelectObject,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC, HGDIOBJ,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentProcessId, GetCurrentThread, GetCurrentThreadId,
    SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
    VIRTUAL_KEY, VK_MENU,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, CallNextHookEx, DispatchMessageW, EnumWindows, FindWindowExW, GetClassNameW,
    GetForegroundWindow, GetMessageW, GetWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsHungAppWindow, IsIconic,
    IsWindow, IsWindowVisible, KillTimer, PeekMessageW, PostMessageW, PostThreadMessageW,
    SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos, SetWindowsHookExW, ShowWindow,
    SwitchToThisWindow, UnhookWindowsHookEx, EVENT_SYSTEM_FOREGROUND, GWL_EXSTYLE, GW_OWNER,
    HC_ACTION, HWND_TOPMOST, KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG, PM_NOREMOVE, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE,
    WH_KEYBOARD_LL, WINEVENT_OUTOFCONTEXT, WM_APP, WM_CLOSE, WM_KEYDOWN, WM_KEYUP, WM_QUIT,
    WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};

/// WebView2 ignora o fundo transparente (AGENTS.md 4.5): a janela é opaca.
pub const TRANSPARENT: bool = false;
pub const ACTIVATE_STAGE: &str = "set_foreground_window";
pub const CLOSE_STAGE: &str = "wm_close";
pub const HOTKEY_STAGE: &str = "keyboard_ll_hook";
pub const TAKEOVER_STAGE: &str = "takeover";
/// Raio do painel (igual ao `--ws-radius` do CSS) para o recorte de fallback.
const PANEL_RADIUS: f64 = 14.0;

pub fn unsupported_reason() -> Option<String> {
    None
}

pub fn is_kde() -> bool {
    false
}

/// Nada a liberar: o hook tem prioridade sobre o Alt+Tab do Windows.
pub fn take_over() -> Result<bool, String> {
    Ok(false)
}

pub fn restore() -> Result<(), String> {
    Ok(())
}

pub fn has_pending_backup() -> bool {
    false
}

/// O hook morre com o processo e o Alt+Tab do Windows volta sozinho: nada a
/// fazer ao receber um pedido de encerramento.
pub fn install_exit_guard(_cleanup: fn()) {}

fn hwnd_of(id: u64) -> HWND {
    HWND(id as usize as *mut _)
}

fn id_of(hwnd: HWND) -> u64 {
    hwnd.0 as usize as u64
}

// ---------------------------------------------------------------------------
// Lista de janelas
// ---------------------------------------------------------------------------

struct Found {
    hwnd: HWND,
    title: String,
    pid: u32,
    minimized: bool,
}

fn window_text(hwnd: HWND) -> String {
    // SAFETY: buffer do tamanho pedido + terminador.
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; len as usize + 1];
        let copied = GetWindowTextW(hwnd, &mut buf).max(0) as usize;
        String::from_utf16_lossy(&buf[..copied]).trim().to_owned()
    }
}

fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    // SAFETY: buffer local.
    let len = unsafe { GetClassNameW(hwnd, &mut buf) }.max(0) as usize;
    String::from_utf16_lossy(&buf[..len])
}

fn pid_of(hwnd: HWND) -> u32 {
    let mut pid = 0u32;
    // SAFETY: saída local.
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    pid
}

/// As regras da barra de tarefas e do Alt+Tab do Windows.
fn is_switchable(hwnd: HWND) -> bool {
    // SAFETY: consultas de leitura sobre um HWND vindo do EnumWindows.
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return false;
        }
        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let app_window = ex_style & WS_EX_APPWINDOW.0 != 0;
        if ex_style & WS_EX_TOOLWINDOW.0 != 0 && !app_window {
            return false;
        }
        let has_owner = GetWindow(hwnd, GW_OWNER).is_ok_and(|h| !h.is_invalid());
        if has_owner && !app_window {
            return false;
        }
        // Janela de outra área de trabalho virtual ou app UWP suspenso.
        let mut cloaked: u32 = 0;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            size_of::<u32>() as u32,
        );
        cloaked == 0
    }
}

fn enumerate() -> Vec<Found> {
    struct Ctx {
        own_pid: u32,
        found: Vec<Found>,
    }
    unsafe extern "system" fn callback(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
        // SAFETY: `lparam` aponta para o `Ctx` vivo durante o EnumWindows.
        let ctx = unsafe { &mut *(lparam.0 as *mut Ctx) };
        if !is_switchable(hwnd) {
            return windows::core::BOOL(1);
        }
        let title = window_text(hwnd);
        if title.is_empty() {
            return windows::core::BOOL(1);
        }
        let class = class_name(hwnd);
        if matches!(
            class.as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
        ) {
            return windows::core::BOOL(1);
        }
        let mut pid = pid_of(hwnd);
        // O próprio painel (na busca ele está visível).
        if pid == ctx.own_pid && title == "Pulse Alt+Tab" {
            return windows::core::BOOL(1);
        }
        // App UWP: o processo de verdade é o da CoreWindow filha.
        if class == "ApplicationFrameWindow" {
            let core: Vec<u16> = "Windows.UI.Core.CoreWindow\0".encode_utf16().collect();
            // SAFETY: busca de leitura entre os filhos.
            if let Ok(child) = unsafe {
                FindWindowExW(
                    Some(hwnd),
                    None,
                    windows::core::PCWSTR(core.as_ptr()),
                    windows::core::PCWSTR::null(),
                )
            } {
                let child_pid = pid_of(child);
                if child_pid != 0 {
                    pid = child_pid;
                }
            }
        }
        ctx.found.push(Found {
            hwnd,
            title,
            pid,
            // SAFETY: leitura.
            minimized: unsafe { IsIconic(hwnd) }.as_bool(),
        });
        windows::core::BOOL(1)
    }
    let mut ctx = Ctx {
        // SAFETY: sem argumentos.
        own_pid: unsafe { GetCurrentProcessId() },
        found: Vec::new(),
    };
    // SAFETY: `ctx` vive até o fim da chamada síncrona.
    unsafe {
        let _ = EnumWindows(Some(callback), LPARAM(&mut ctx as *mut Ctx as isize));
    }
    ctx.found
}

/// Nome e ícone do app por executável (o nome oficial e o ícone já têm cache
/// próprio; aqui só evita repetir o caminho do processo).
fn app_identity(pid: u32) -> (Option<String>, Option<String>) {
    let Some(path) = crate::process_identity::image_path(pid) else {
        return (None, None);
    };
    let file = Path::new(&path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_owned();
    let stem = Path::new(&path)
        .file_stem()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_owned();
    let official = crate::process_identity::official_name_for_path(&path);
    let friendly = crate::process_identity::known_process(&file).map(|k| k.display_name);
    let name = crate::process_identity::choose_display_name(&stem, official.as_deref(), friendly);
    let icon = crate::app_icons::icon_for_path(Path::new(&path));
    ((!name.trim().is_empty()).then_some(name), icon)
}

pub fn build_windows(history: &[u64]) -> Vec<SwitcherWindow> {
    let found = enumerate();
    if found.is_empty() {
        return Vec::new();
    }
    // SAFETY: sem argumentos.
    let foreground = id_of(unsafe { GetForegroundWindow() });
    let ids: Vec<u64> = found.iter().map(|f| id_of(f.hwnd)).collect();
    // EnumWindows vem de cima para baixo na ordem Z.
    let stacking: Vec<u64> = ids.iter().rev().copied().collect();
    let order = model::mru_order(&ids, history, &stacking);
    let mut identities: HashMap<u32, (Option<String>, Option<String>)> = HashMap::new();

    order
        .into_iter()
        .filter_map(|id| found.iter().find(|f| id_of(f.hwnd) == id))
        .map(|f| {
            let (name, icon) = identities
                .entry(f.pid)
                .or_insert_with(|| app_identity(f.pid))
                .clone();
            let app_name = name.unwrap_or_else(|| f.title.clone());
            SwitcherWindow {
                id: id_of(f.hwnd),
                title: f.title.clone(),
                app_name,
                icon_url: icon,
                pid: (f.pid != 0).then_some(f.pid),
                minimized: f.minimized,
                current: id_of(f.hwnd) == foreground,
                other_desktop: None,
            }
        })
        .collect()
}

/// Aquece nomes e ícones dos apps abertos para a primeira abertura.
pub fn warm_up() {
    let _ = build_windows(&[]);
}

/// Injeta a tecla neutra (sem função): libera o foreground lock para o
/// `SetForegroundWindow` sem gerar Alt sintético (que abriria menus).
fn send_dummy_key() {
    let key = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(model::VK_DUMMY as u16),
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    let inputs = [key(Default::default()), key(KEYEVENTF_KEYUP)];
    // SAFETY: entradas locais bem formadas.
    unsafe {
        SendInput(&inputs, size_of::<INPUT>() as i32);
    }
}

/// Mesmo caminho da Dock (`focus_window_reliable`): minimizada restaura com
/// `SwitchToThisWindow` (sem a tela branca do `SW_RESTORE` em apps WinUI 3);
/// com o foreground lock recusando, anexa a fila de entrada à thread em foco.
pub fn activate(id: u64) -> Result<(), String> {
    let hwnd = hwnd_of(id);
    // SAFETY: chamadas Win32 sobre um HWND validado com IsWindow.
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() {
            return Err("a janela já foi fechada".into());
        }
        if IsIconic(hwnd).as_bool() {
            SwitchToThisWindow(hwnd, true);
            return Ok(());
        }
        if SetForegroundWindow(hwnd).as_bool() && GetForegroundWindow() == hwnd {
            return Ok(());
        }
        send_dummy_key();
        if SetForegroundWindow(hwnd).as_bool() && GetForegroundWindow() == hwnd {
            return Ok(());
        }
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
    Ok(())
}

/// Pede o fechamento como o X da janela (o app pode perguntar antes).
pub fn close(id: u64) -> Result<(), String> {
    let hwnd = hwnd_of(id);
    // SAFETY: mensagem assíncrona para um HWND validado.
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() {
            return Err("a janela já foi fechada".into());
        }
        PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)).map_err(|e| e.to_string())
    }
}

// ---------------------------------------------------------------------------
// Janela do painel
// ---------------------------------------------------------------------------

pub fn configure_builder<'a>(
    builder: tauri::WebviewWindowBuilder<'a, tauri::Wry, AppHandle>,
) -> tauri::WebviewWindowBuilder<'a, tauri::Wry, AppHandle> {
    builder.resizable(false).transparent(TRANSPARENT)
}

/// Fora da barra de tarefas e do Alt+Tab do Windows (`WS_EX_TOOLWINDOW`),
/// com o canto arredondado pelo DWM.
pub fn prepare(window: &WebviewWindow) {
    if let Ok(hwnd) = window.hwnd() {
        // SAFETY: estilo estendido da própria janela.
        unsafe {
            let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex_style | WS_EX_TOOLWINDOW.0 as isize);
        }
    }
    crate::window_shape::apply_rounded(window, PANEL_RADIUS);
}

/// As chamadas Win32 sobre a janela do painel vão para a thread da interface:
/// feitas de outra thread, elas esperam a thread da interface responder, e a
/// sessão chama `place` com o próprio lock na mão.
fn on_main(window: &WebviewWindow, f: impl FnOnce(&WebviewWindow) + Send + 'static) {
    let w = window.clone();
    let _ = window.run_on_main_thread(move || f(&w));
}

/// Posição e tamanho em pixels físicos, por cima de tudo e sem ativar.
pub fn place(window: &WebviewWindow, x: i32, y: i32, width: i32, height: i32) {
    on_main(window, move |w| {
        if let Ok(hwnd) = w.hwnd() {
            // SAFETY: janela própria.
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    x,
                    y,
                    width,
                    height,
                    SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                );
            }
        }
        // O recorte de fallback (Windows 10) depende do tamanho.
        crate::window_shape::apply_rounded(w, PANEL_RADIUS);
    });
}

/// `SW_SHOWNOACTIVATE`: o `show()` do Tauri ativaria a janela e tiraria o
/// foco do app atual antes da escolha.
pub fn show(window: &WebviewWindow) {
    crate::webview_memory::on_window_shown(window);
    on_main(window, |w| {
        if let Ok(hwnd) = w.hwnd() {
            // SAFETY: janela própria.
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
        }
    });
}

/// Pelo mesmo caminho do `show` (o estado de visibilidade interno do Tauri não
/// sabe do `ShowWindow` direto, e o `hide()` dele não faria nada).
pub fn hide(window: &WebviewWindow) {
    on_main(window, |w| {
        if let Ok(hwnd) = w.hwnd() {
            // SAFETY: janela própria.
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
    });
    crate::webview_memory::on_window_hidden(window);
}

/// Busca: o painel recebe o foco para a digitação.
pub fn set_keyboard(window: &WebviewWindow, enabled: bool) {
    if enabled {
        let _ = window.set_focus();
    }
}

// ---------------------------------------------------------------------------
// Miniaturas
// ---------------------------------------------------------------------------

#[link(name = "user32")]
extern "system" {
    // Em `windows-rs` fica no módulo `Storage::Xps`, feature que o Pulse não liga.
    fn PrintWindow(hwnd: HWND, hdc: HDC, flags: u32) -> windows::core::BOOL;
}

/// Conteúdo DirectComposition/GPU também (Chrome, apps WinUI).
const PW_RENDERFULLCONTENT: u32 = 0x0000_0002;

fn capture(id: u64) -> Result<thumbs::Thumbnail, String> {
    let hwnd = hwnd_of(id);
    // SAFETY: HWND validado; DC, bitmap e seleção liberados antes de sair.
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() {
            return Err("janela indisponível".into());
        }
        if IsIconic(hwnd).as_bool() {
            return Err("janela minimizada".into());
        }
        // `PrintWindow` espera a janela responder: travada, ficaria preso aqui.
        if IsHungAppWindow(hwnd).as_bool() {
            return Err("a janela não está respondendo".into());
        }
        let mut rect = RECT::default();
        GetWindowRect(hwnd, &mut rect).map_err(|e| e.to_string())?;
        let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
        if w < 8
            || h < 8
            || u64::from(w.unsigned_abs()) * u64::from(h.unsigned_abs()) > thumbs::MAX_SOURCE_PIXELS
        {
            return Err("tamanho fora do suportado".into());
        }
        // Sem as bordas invisíveis de redimensionamento (7px no Windows 10/11).
        let mut frame = RECT::default();
        let framed = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut frame as *mut RECT).cast(),
            size_of::<RECT>() as u32,
        )
        .is_ok()
            && frame.left >= rect.left
            && frame.top >= rect.top
            && frame.right <= rect.right
            && frame.bottom <= rect.bottom
            && frame.right - frame.left >= 8
            && frame.bottom - frame.top >= 8;
        let (ox, oy, fw, fh) = if framed {
            (
                frame.left - rect.left,
                frame.top - rect.top,
                frame.right - frame.left,
                frame.bottom - frame.top,
            )
        } else {
            (0, 0, w, h)
        };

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
        let dib = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
            .map_err(|e| e.to_string())?;
        let memdc = CreateCompatibleDC(None);
        let previous = SelectObject(memdc, HGDIOBJ(dib.0));
        let printed = PrintWindow(hwnd, memdc, PW_RENDERFULLCONTENT).as_bool();
        let _ = GdiFlush();
        let result = if printed && !bits.is_null() {
            let pitch = w as usize * 4;
            let all = std::slice::from_raw_parts(bits as *const u8, pitch * h as usize);
            let start = oy as usize * pitch + ox as usize * 4;
            thumbs::from_bgrx(id, &all[start..], fw as u32, fh as u32, pitch)
        } else {
            Err("PrintWindow recusou a captura".into())
        };
        SelectObject(memdc, previous);
        let _ = DeleteObject(HGDIOBJ(dib.0));
        let _ = DeleteDC(memdc);
        result
    }
}

/// Captura em sequência, entregando cada miniatura assim que fica pronta.
pub fn capture_all(
    ids: &[u64],
    keep_going: impl Fn() -> bool,
    mut deliver: impl FnMut(thumbs::Thumbnail),
) {
    let started = Instant::now();
    for id in ids {
        if !keep_going() || started.elapsed() > Duration::from_secs(3) {
            break;
        }
        if let Ok(thumb) = capture(*id) {
            deliver(thumb);
        }
    }
}

// ---------------------------------------------------------------------------
// Teclado: hook LL + thread de despacho
// ---------------------------------------------------------------------------

const WM_SWITCHER_BEGIN: u32 = WM_APP + 0x51;
const WM_SWITCHER_ACTION: u32 = WM_APP + 0x52;
const WM_SWITCHER_ALT_UP: u32 = WM_APP + 0x53;
/// Conferência da soltura do Alt (perdida se outro hook engolir o keyup).
const ALT_POLL_MS: u32 = 150;

/// Há sessão segurando o teclado (painel aberto com Alt pressionado). O hook
/// liga ao engolir o Alt+Tab; a sessão desliga ao terminar ou ir para a busca.
static HOLDING: AtomicBool = AtomicBool::new(false);
static DISPATCH_TID: AtomicU32 = AtomicU32::new(0);

struct Worker {
    hook_tid: u32,
    hook: JoinHandle<()>,
    dispatch_tid: u32,
    dispatch: JoinHandle<()>,
}

static WORKER: Mutex<Option<Worker>> = Mutex::new(None);

thread_local! {
    static KEYS: Cell<AltTabKeys> = Cell::new(AltTabKeys::default());
    static HANDLER: RefCell<Option<Arc<dyn Handler>>> = const { RefCell::new(None) };
}

fn action_code(action: KeyAction) -> usize {
    match action {
        KeyAction::Next => 1,
        KeyAction::Prev => 2,
        KeyAction::RowDown => 3,
        KeyAction::RowUp => 4,
        KeyAction::Commit => 5,
        KeyAction::Cancel => 6,
        KeyAction::CloseSelected => 7,
        KeyAction::Search => 8,
        KeyAction::Ignore => 0,
    }
}

fn action_from(code: usize) -> KeyAction {
    match code {
        1 => KeyAction::Next,
        2 => KeyAction::Prev,
        3 => KeyAction::RowDown,
        4 => KeyAction::RowUp,
        5 => KeyAction::Commit,
        6 => KeyAction::Cancel,
        7 => KeyAction::CloseSelected,
        8 => KeyAction::Search,
        _ => KeyAction::Ignore,
    }
}

fn post_dispatch(message: u32, wparam: usize) {
    let tid = DISPATCH_TID.load(Ordering::Acquire);
    if tid != 0 {
        // SAFETY: mensagem sem ponteiros para uma thread com fila criada.
        unsafe {
            let _ = PostThreadMessageW(tid, message, WPARAM(wparam), LPARAM(0));
        }
    }
}

/// Só decide e repassa: sem alocação, I/O nem lock (LowLevelHooksTimeout).
unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code != HC_ACTION as i32 {
        // SAFETY: repasse padrão.
        return unsafe { CallNextHookEx(None, code, wparam, lparam) };
    }
    let message = wparam.0 as u32;
    if !matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP) {
        // SAFETY: repasse padrão.
        return unsafe { CallNextHookEx(None, code, wparam, lparam) };
    }
    // SAFETY: para WH_KEYBOARD_LL, `lparam` é um KBDLLHOOKSTRUCT válido.
    let event = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
    let down = matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN);
    let injected = event.flags.contains(LLKHF_INJECTED);
    let holding = HOLDING.load(Ordering::Acquire);
    let (decision, hook_event) = KEYS.with(|keys| {
        let mut state = keys.get();
        let out = state.key(event.vkCode, down, injected, holding);
        keys.set(state);
        out
    });
    match hook_event {
        Some(HookEvent::Begin { reverse }) => {
            HOLDING.store(true, Ordering::Release);
            post_dispatch(WM_SWITCHER_BEGIN, usize::from(reverse));
        }
        Some(HookEvent::Action(action)) => post_dispatch(WM_SWITCHER_ACTION, action_code(action)),
        Some(HookEvent::AltReleased) => {
            HOLDING.store(false, Ordering::Release);
            post_dispatch(WM_SWITCHER_ALT_UP, 0);
        }
        None => {}
    }
    match decision {
        HookDecision::Swallow => LRESULT(1),
        HookDecision::PassAfterDummy => {
            send_dummy_key();
            // SAFETY: repasse padrão.
            unsafe { CallNextHookEx(None, code, wparam, lparam) }
        }
        // SAFETY: repasse padrão.
        HookDecision::Pass => unsafe { CallNextHookEx(None, code, wparam, lparam) },
    }
}

unsafe extern "system" fn on_foreground(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if hwnd.is_invalid() {
        return;
    }
    HANDLER.with(|slot| {
        if let Some(handler) = slot.borrow().as_ref() {
            handler.active_changed(id_of(hwnd));
        }
    });
}

fn dispatch_message(handler: &Arc<dyn Handler>, msg: &MSG) {
    match msg.message {
        WM_SWITCHER_BEGIN => {
            if !handler.begin(msg.wParam.0 != 0) {
                // Sem janelas, ou sessão de busca aberta (o Tab só avançou).
                HOLDING.store(false, Ordering::Release);
            }
        }
        WM_SWITCHER_ACTION => {
            handler.key(action_from(msg.wParam.0));
            if !handler.wants_keyboard() {
                HOLDING.store(false, Ordering::Release);
            }
        }
        WM_SWITCHER_ALT_UP => handler.alt_released(),
        WM_TIMER => {
            // SAFETY: leitura do estado assíncrono da tecla.
            let alt_down = unsafe { GetAsyncKeyState(i32::from(VK_MENU.0)) } < 0;
            if HOLDING.load(Ordering::Acquire) && !alt_down {
                HOLDING.store(false, Ordering::Release);
                handler.alt_released();
            }
        }
        _ => {}
    }
}

fn spawn_dispatch(handler: Arc<dyn Handler>) -> Result<(u32, JoinHandle<()>), String> {
    let (tx, rx) = std::sync::mpsc::channel::<u32>();
    let join = std::thread::Builder::new()
        .name("pulse-window-switcher-dispatch".into())
        .spawn(move || {
            // SAFETY: fila de mensagens e ganchos desta thread, desfeitos antes de sair.
            unsafe {
                let mut msg = MSG::default();
                let _ = PeekMessageW(&mut msg, None, WM_APP, WM_APP, PM_NOREMOVE);
                HANDLER.with(|slot| *slot.borrow_mut() = Some(handler.clone()));
                let foreground = SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    None,
                    Some(on_foreground),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT,
                );
                let timer = SetTimer(None, 0, ALT_POLL_MS, None);
                let _ = tx.send(GetCurrentThreadId());
                // Já começa com a janela em foco agora no histórico.
                handler.active_changed(id_of(GetForegroundWindow()));
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    if msg.hwnd.is_invalid() {
                        dispatch_message(&handler, &msg);
                    } else {
                        let _ = DispatchMessageW(&msg);
                    }
                }
                if timer != 0 {
                    let _ = KillTimer(None, timer);
                }
                if !foreground.is_invalid() {
                    let _ = UnhookWinEvent(foreground);
                }
                HANDLER.with(|slot| *slot.borrow_mut() = None);
            }
        })
        .map_err(|e| e.to_string())?;
    match rx.recv_timeout(Duration::from_secs(3)) {
        Ok(tid) => Ok((tid, join)),
        Err(_) => Err("a thread de despacho do Alt+Tab não iniciou".into()),
    }
}

fn spawn_hook() -> Result<(u32, JoinHandle<()>), String> {
    let (tx, rx) = std::sync::mpsc::channel::<Result<u32, String>>();
    let join = std::thread::Builder::new()
        .name("pulse-window-switcher-hook".into())
        .spawn(move || {
            // SAFETY: hook desta thread, removido antes de sair.
            unsafe {
                let mut msg = MSG::default();
                let _ = PeekMessageW(&mut msg, None, WM_APP, WM_APP, PM_NOREMOVE);
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
                KEYS.with(|keys| keys.set(AltTabKeys::default()));
                let module = match GetModuleHandleW(None) {
                    Ok(module) => module,
                    Err(error) => {
                        let _ = tx.send(Err(format!("GetModuleHandleW: {error}")));
                        return;
                    }
                };
                let hook = match SetWindowsHookExW(
                    WH_KEYBOARD_LL,
                    Some(keyboard_proc),
                    Some(module.into()),
                    0,
                ) {
                    Ok(hook) => hook,
                    Err(error) => {
                        let _ = tx.send(Err(format!("SetWindowsHookExW: {error}")));
                        return;
                    }
                };
                let _ = tx.send(Ok(GetCurrentThreadId()));
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = DispatchMessageW(&msg);
                }
                let _ = UnhookWindowsHookEx(hook);
            }
        })
        .map_err(|e| e.to_string())?;
    match rx.recv_timeout(Duration::from_secs(3)) {
        Ok(Ok(tid)) => Ok((tid, join)),
        Ok(Err(error)) => {
            let _ = join.join();
            Err(error)
        }
        Err(_) => Err("o hook de teclado do Alt+Tab não respondeu".into()),
    }
}

fn quit_thread(tid: u32, join: JoinHandle<()>) {
    // SAFETY: WM_QUIT para uma thread com fila.
    unsafe {
        let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
    }
    let _ = join.join();
}

pub fn hotkey_start(handler: Arc<dyn Handler>) -> Result<(), String> {
    hotkey_stop();
    let (dispatch_tid, dispatch) = spawn_dispatch(handler)?;
    DISPATCH_TID.store(dispatch_tid, Ordering::Release);
    let (hook_tid, hook) = match spawn_hook() {
        Ok(started) => started,
        Err(error) => {
            DISPATCH_TID.store(0, Ordering::Release);
            quit_thread(dispatch_tid, dispatch);
            return Err(error);
        }
    };
    *WORKER.lock().unwrap_or_else(|e| e.into_inner()) = Some(Worker {
        hook_tid,
        hook,
        dispatch_tid,
        dispatch,
    });
    Ok(())
}

pub fn hotkey_stop() {
    let worker = WORKER.lock().unwrap_or_else(|e| e.into_inner()).take();
    HOLDING.store(false, Ordering::Release);
    if let Some(worker) = worker {
        quit_thread(worker.hook_tid, worker.hook);
        DISPATCH_TID.store(0, Ordering::Release);
        quit_thread(worker.dispatch_tid, worker.dispatch);
    }
}

pub fn release_keyboard() {
    HOLDING.store(false, Ordering::Release);
}
