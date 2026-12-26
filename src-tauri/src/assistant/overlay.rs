//! Janela `assistant-overlay`: orbe e cartão no canto inferior direito,
//! por cima de tudo e **sem tirar o foco** da janela ativa (ex.: um jogo).
//!
//! - estilos `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST`;
//! - subclasse devolvendo `MA_NOACTIVATE` em `WM_MOUSEACTIVATE`;
//! - exibição com `SW_SHOWNOACTIVATE` + `SWP_NOACTIVATE` (nunca `set_focus`);
//! - `WDA_EXCLUDEFROMCAPTURE`: o próprio overlay não aparece no print;
//! - a janela tem o tamanho exato do painel e **não** alterna "clique
//!   atravessa": `set_ignore_cursor_events` faz o tao reescrever o estilo
//!   estendido, a janela perde o topo por um instante e pisca/afunda ao passar
//!   o mouse. Clicar nela não ativa nada (NOACTIVATE), então não há o que
//!   atravessar.
//!
//! No Linux (X11) o equivalente é a janela GTK sem aceitar foco
//! (`accept_focus = false`, `focus_on_map = false`), tipo "notificação"
//! (fica acima das outras e fora da barra de tarefas) e posicionada no canto
//! inferior direito da área útil do monitor onde está o cursor.
//!
//! Em jogo de tela cheia **exclusiva** nenhuma janela aparece por cima: aí o
//! assistente responde só por voz (`exclusive_fullscreen_active`).

use tauri::{AppHandle, Manager, WebviewWindow};

pub const LABEL: &str = "assistant-overlay";

/// Formato atual: pílula (ouvindo/pensando) ou cartão.
static PILL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Posição do overlay na área útil do monitor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Anchor {
    /// Canto inferior direito (Pulse Assistente).
    BottomRight = 0,
    /// Centralizado na base (pílula compacta de Ditado).
    BottomCenter = 1,
}

static ANCHOR: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

fn current_anchor() -> Anchor {
    if ANCHOR.load(std::sync::atomic::Ordering::Relaxed) == Anchor::BottomCenter as u8 {
        Anchor::BottomCenter
    } else {
        Anchor::BottomRight
    }
}

/// Define a posição (canto direito ou centro inferior) antes do próximo `show`.
pub fn set_anchor(anchor: Anchor) {
    if ANCHOR.swap(anchor as u8, std::sync::atomic::Ordering::Relaxed) != anchor as u8 {
        #[cfg(windows)]
        {
            *LAST_RECT.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
        #[cfg(target_os = "linux")]
        {
            *linux::LAST_RECT.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
    }
}

/// Define o formato antes do próximo `show` (o frontend informa).
pub fn set_pill(pill: bool) {
    if PILL.swap(pill, std::sync::atomic::Ordering::Relaxed) != pill {
        // Força reaplicar a forma no próximo show.
        #[cfg(windows)]
        {
            *LAST_RECT.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
    }
}

/// Último tamanho lógico pedido (para reposicionar quando a Dock aparece).
static LAST_SIZE: std::sync::Mutex<(f64, f64)> = std::sync::Mutex::new(SHORT_SIZE);

/// Último retângulo físico aplicado (x, y, largura, altura).
#[cfg(windows)]
static LAST_RECT: std::sync::Mutex<Option<(i32, i32, i32, i32)>> = std::sync::Mutex::new(None);
/// Distância da borda direita e da base (px lógicos): longe da quina.
const MARGIN_X: f64 = 32.0;
const MARGIN_Y: f64 = 40.0;
/// Folga entre o overlay flutuante (ditado/reunião) e a Dock, igual no Windows e
/// no Linux. A âncora já é o topo da área de hover da Dock (ícone ampliado +
/// rótulo), então a folga só separa visualmente: os dois ficam juntos, sem
/// um cobrir o outro.
const DOCK_GAP: f64 = 8.0;

/// Tamanho lógico do estado curto (ouvindo/pensando): a pílula no Windows; o
/// cartão compacto nas outras plataformas (sem recorte de janela).
#[cfg(windows)]
pub const SHORT_SIZE: (f64, f64) = (420.0, 104.0);
#[cfg(not(windows))]
pub const SHORT_SIZE: (f64, f64) = (400.0, 66.0);

/// Quando a janela foi criada: o WebView ainda carrega o app por ~1 s.
static CREATED_AT: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
/// Janela recém-criada: tempo para o React desenhar e pedir o tamanho antes
/// de o fallback mostrar a janela (senão aparece um quadro vazio que pisca).
const FIRST_LOAD_GRACE: std::time::Duration = std::time::Duration::from_millis(2500);
const SHOW_FALLBACK: std::time::Duration = std::time::Duration::from_millis(600);

/// Espera máxima entre "estado novo" e mostrar sem o tamanho do frontend.
pub fn show_fallback_delay() -> std::time::Duration {
    let created = *CREATED_AT.lock().unwrap_or_else(|e| e.into_inner());
    match created {
        Some(at) if at.elapsed() < FIRST_LOAD_GRACE => FIRST_LOAD_GRACE,
        _ => SHOW_FALLBACK,
    }
}

/// Cria a janela oculta antes da primeira exibição, para o frontend carregar
/// e medir o conteúdo; quem mostra é o pedido de tamanho que ele faz.
/// Roda fora do thread de quem publica (comando síncrono no Windows trava ao
/// criar janela) e uma única vez, mesmo com publicações seguidas.
pub fn ensure(app: &AppHandle) {
    static CREATING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if window(app).is_some() || CREATING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    // Conta a carência desde já: o fallback do laço não cria uma segunda
    // janela enquanto esta ainda está sendo construída.
    *CREATED_AT.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::time::Instant::now());
    let app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("pulse-assistant-overlay-create".into())
        .spawn(move || {
            let _ = ensure_window(&app);
            CREATING.store(false, std::sync::atomic::Ordering::SeqCst);
        });
    if spawned.is_err() {
        CREATING.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

fn window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(LABEL)
}

/// Cria a janela `assistant-overlay` sob demanda na primeira exibição para
/// economizar um processo WebView2 inteiro enquanto o assistente não é usado.
fn ensure_window(app: &AppHandle) -> Option<WebviewWindow> {
    if let Some(w) = app.get_webview_window(LABEL) {
        return Some(w);
    }
    let w = match crate::webview_memory::apply_shared_browser_args(
        tauri::WebviewWindowBuilder::new(app, LABEL, tauri::WebviewUrl::App("index.html".into()))
            .title("Pulse Assistente")
            // Já no tamanho do estado curto: no Linux o GTK mapeia a janela
            // fixa com o tamanho que ela tinha, e o ajuste posterior piscava.
            .inner_size(SHORT_SIZE.0, SHORT_SIZE.1)
            .decorations(false)
            .always_on_top(true)
            .skip_taskbar(true)
            // No GTK, `resizable(false)` prende a janela no tamanho natural do
            // WebKit (200x200) e ignora `set_size`: a pílula de 42 px virava um
            // quadro de 200 px que passava da base da tela. Sem decoração, o
            // usuário não tem borda para redimensionar (mesmo caso da Dock).
            .resizable(cfg!(target_os = "linux"))
            // Linux: sem recorte de janela (DWM/SetWindowRgn); com compositor
            // a janela transparente deixa o CSS fazer a curva, como na Dock.
            // No Windows continua opaca (WebView2 ignora alpha, AGENTS.md 4.5).
            .transparent(cfg!(target_os = "linux"))
            .visible(false)
            .focused(false)
            .shadow(false),
    )
    .build()
    {
        Ok(window) => window,
        Err(error) => {
            crate::debug::record_failure(
                "assistant_overlay_create",
                0,
                crate::debug::Failure::new("Não foi possível criar a janela do Pulse Assistente")
                    .stage("webview_build")
                    .detail(error.to_string()),
            );
            return None;
        }
    };
    *CREATED_AT.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::time::Instant::now());
    prepare_window(&w);
    Some(w)
}

fn prepare_window(w: &WebviewWindow) {
    let _ = w.set_ignore_cursor_events(false);
    #[cfg(windows)]
    if let Some(h) = hwnd_of(w) {
        win::prepare(h);
    }
    #[cfg(target_os = "linux")]
    linux::prepare(w);
    crate::window_shape::apply_rounded(w, 18.0);
}

#[cfg(windows)]
mod win {
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, HMONITOR, MONITORINFO,
        MONITOR_DEFAULTTOPRIMARY,
    };
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows::Win32::UI::Shell::{
        DefSubclassProc, SHQueryUserNotificationState, SetWindowSubclass,
        QUNS_RUNNING_D3D_FULL_SCREEN,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowLongPtrW, SetForegroundWindow, SetWindowDisplayAffinity,
        SetWindowLongPtrW, SetWindowPos, ShowWindow, GWL_EXSTYLE, HWND_TOPMOST, MA_NOACTIVATE,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE,
        WDA_EXCLUDEFROMCAPTURE, WM_MOUSEACTIVATE, WS_EX_APPWINDOW, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    };

    /// Quando `true`, o overlay aceita foco de teclado temporariamente (ex.: campo
    /// de participantes no cartão de reunião) e devolve ao perder o foco.
    static KEYBOARD_ENABLED: AtomicBool = AtomicBool::new(false);

    unsafe extern "system" fn subclass_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        _data: usize,
    ) -> LRESULT {
        if msg == WM_MOUSEACTIVATE && !KEYBOARD_ENABLED.load(Ordering::Relaxed) {
            return LRESULT(MA_NOACTIVATE as isize);
        }
        DefSubclassProc(hwnd, msg, wparam, lparam)
    }

    /// Reaplica os estilos sem foco (o tao recalcula o estilo estendido ao
    /// alternar o clique atravessando a janela).
    pub fn apply_styles(hwnd: HWND) {
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            let no_activate = if KEYBOARD_ENABLED.load(Ordering::Relaxed) {
                0
            } else {
                WS_EX_NOACTIVATE.0
            };
            let new = ((ex | WS_EX_TOOLWINDOW.0 | WS_EX_TOPMOST.0)
                & !WS_EX_APPWINDOW.0
                & !WS_EX_NOACTIVATE.0)
                | no_activate;
            if new != ex {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new as isize);
            }
        }
    }

    pub fn set_keyboard(hwnd: HWND, enabled: bool) {
        KEYBOARD_ENABLED.store(enabled, Ordering::Relaxed);
        apply_styles(hwnd);
        if enabled {
            unsafe {
                let _ = SetForegroundWindow(hwnd);
            }
        }
    }

    pub fn prepare(hwnd: HWND) {
        apply_styles(hwnd);
        unsafe {
            let _ = SetWindowSubclass(hwnd, Some(subclass_proc), 0x5055, 0);
            // Windows 10 2004+; em versões antigas falha sem efeito colateral.
            let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        }
    }

    /// Área útil (física) e escala do monitor da janela em primeiro plano.
    pub fn target_work_area() -> (RECT, f64) {
        unsafe {
            let fg = GetForegroundWindow();
            let monitor: HMONITOR = if fg.is_invalid() {
                MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY)
            } else {
                MonitorFromWindow(fg, MONITOR_DEFAULTTOPRIMARY)
            };
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let _ = GetMonitorInfoW(monitor, &mut info);
            let (mut dx, mut dy) = (96u32, 96u32);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            (info.rcWork, dx as f64 / 96.0)
        }
    }

    pub fn place(hwnd: HWND, x: i32, y: i32, w: i32, h: i32, show: bool) {
        unsafe {
            let mut flags = SWP_NOACTIVATE;
            if show {
                flags |= SWP_SHOWWINDOW;
            }
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, w, h, flags);
            if show {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
        }
    }

    pub fn reassert_topmost(hwnd: HWND) {
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
            );
        }
    }

    pub fn set_pill_region(hwnd: HWND, w: i32, h: i32) {
        use windows::Win32::Graphics::Gdi::{CreateRoundRectRgn, SetWindowRgn};
        unsafe {
            let region = CreateRoundRectRgn(0, 0, w + 1, h + 1, h, h);
            if !region.is_invalid() {
                // SetWindowRgn assume a posse da região.
                let _ = SetWindowRgn(hwnd, Some(region), true);
            }
        }
    }

    /// Pílula: a região já dá a forma, então o DWM não pode desenhar a
    /// própria borda/canto do retângulo (aparecia um fio solto em volta, com
    /// um vão transparente). Cartão: volta ao canto e à borda do sistema.
    pub fn set_dwm_frame(hwnd: HWND, pill: bool) {
        use windows::Win32::Graphics::Dwm::{
            DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE,
            DWMWCP_DONOTROUND, DWMWCP_ROUND,
        };
        // DWMWA_COLOR_NONE / DWMWA_COLOR_DEFAULT.
        let border: u32 = if pill { 0xFFFF_FFFE } else { 0xFFFF_FFFF };
        let corner = if pill {
            DWMWCP_DONOTROUND
        } else {
            DWMWCP_ROUND
        };
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                std::ptr::from_ref(&border).cast(),
                std::mem::size_of_val(&border) as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                std::ptr::from_ref(&corner).cast(),
                std::mem::size_of_val(&corner) as u32,
            );
        }
    }

    pub fn clear_region(hwnd: HWND) {
        use windows::Win32::Graphics::Gdi::SetWindowRgn;
        unsafe {
            let _ = SetWindowRgn(hwnd, None, true);
        }
    }

    pub fn hide(hwnd: HWND) {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }

    pub fn foreground() -> isize {
        unsafe { GetForegroundWindow().0 as isize }
    }

    pub fn exclusive_fullscreen() -> bool {
        unsafe {
            SHQueryUserNotificationState()
                .map(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN)
                .unwrap_or(false)
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use gtk::prelude::{GtkWindowExt, WidgetExt};
    use tauri::{Manager, PhysicalPosition, PhysicalSize, WebviewWindow};

    /// Último retângulo físico aplicado (x, y, largura, altura).
    pub static LAST_RECT: std::sync::Mutex<Option<(i32, i32, i32, i32)>> =
        std::sync::Mutex::new(None);

    /// Janela que não recebe foco nem ao aparecer nem ao clicar, sempre por
    /// cima e fora da barra de tarefas/alternador. GTK só no thread principal.
    pub fn prepare(w: &WebviewWindow) {
        let window = w.clone();
        let _ = w.run_on_main_thread(move || {
            let Ok(gtk_window) = window.gtk_window() else {
                return;
            };
            gtk_window.set_accept_focus(false);
            gtk_window.set_focus_on_map(false);
            gtk_window.set_skip_taskbar_hint(true);
            gtk_window.set_skip_pager_hint(true);
            gtk_window.set_keep_above(true);
            // Dica de tipo só vale antes de mapear; a janela nasce oculta.
            if !gtk_window.is_visible() {
                gtk_window.set_type_hint(gtk::gdk::WindowTypeHint::Notification);
            }
        });
    }

    pub fn set_keyboard(w: &WebviewWindow, enabled: bool) {
        let window = w.clone();
        let _ = w.run_on_main_thread(move || {
            let Ok(gtk_window) = window.gtk_window() else {
                return;
            };
            gtk_window.set_accept_focus(enabled);
            if enabled {
                gtk_window.present();
            }
        });
    }

    /// Tamanho e posição (físicos) na mesma iteração do GTK: com `set_size` e
    /// `set_position` separados a janela crescia para a direita (ancorada na
    /// esquerda) e só depois recentralizava, cortando a ponta do conteúdo.
    pub fn move_resize(w: &WebviewWindow, x: i32, y: i32, pw: i32, ph: i32) {
        let window = w.clone();
        let _ = w.run_on_main_thread(move || {
            let Ok(gtk_window) = window.gtk_window() else {
                return;
            };
            // GTK trabalha em pixels lógicos (escala inteira do GDK).
            let scale = gtk_window.scale_factor().max(1);
            gtk_window.resize((pw / scale).max(1), (ph / scale).max(1));
            gtk_window.move_(x / scale, y / scale);
        });
    }

    /// Área útil (física) e escala do monitor sob o cursor (ou o principal).
    pub fn target_work_area(
        w: &WebviewWindow,
    ) -> Option<(PhysicalPosition<i32>, PhysicalSize<u32>, f64)> {
        let app = w.app_handle();
        let monitor = app
            .cursor_position()
            .ok()
            .and_then(|p| app.monitor_from_point(p.x, p.y).ok().flatten())
            .or_else(|| app.primary_monitor().ok().flatten())
            .or_else(|| w.current_monitor().ok().flatten())?;
        let area = monitor.work_area();
        Some((area.position, area.size, monitor.scale_factor()))
    }

    /// Canto inferior direito ou centro inferior (pura, para teste).
    pub fn place_in_work_area(
        area_pos: (i32, i32),
        area_size: (u32, u32),
        size: (i32, i32),
        margin: (i32, i32),
        centered: bool,
    ) -> (i32, i32) {
        let right = area_pos.0 + area_size.0 as i32;
        let bottom = area_pos.1 + area_size.1 as i32;
        let x = if centered {
            (area_pos.0 + (area_size.0 as i32 - size.0) / 2).max(area_pos.0)
        } else {
            (right - size.0 - margin.0).max(area_pos.0)
        };
        (x, (bottom - size.1 - margin.1).max(area_pos.1))
    }

    /// Retângulo (esquerda, topo, direita, base) da Dock do Pulse enquanto ela
    /// existe — mesmo auto-oculta (esconder não move a janela; desligar a
    /// destrói). Assim o overlay não pula quando a Dock aparece/some. O topo da
    /// janela já é o da área de hover: rótulo + folga de ampliação.
    pub fn dock_rect(w: &WebviewWindow) -> Option<(i32, i32, i32, i32)> {
        let dock = w
            .app_handle()
            .get_webview_window(crate::custom_dock::linux_dock::LABEL)?;
        let pos = dock.outer_position().ok()?;
        let size = dock.outer_size().ok()?;
        (size.width > 0 && size.height > 0).then_some((
            pos.x,
            pos.y,
            pos.x + size.width as i32,
            pos.y + size.height as i32,
        ))
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn places_in_bottom_right_and_center_of_work_area() {
            // Monitor 1920x1080 com painel de 44 px embaixo.
            assert_eq!(
                super::place_in_work_area((0, 0), (1920, 1036), (420, 104), (32, 40), false),
                (1468, 892)
            );
            // Pílula compacta centralizada (176x42).
            assert_eq!(
                super::place_in_work_area((0, 0), (1920, 1036), (176, 42), (32, 40), true),
                (872, 954)
            );
            // Segundo monitor à direita.
            assert_eq!(
                super::place_in_work_area((1920, 0), (2560, 1440), (840, 208), (64, 80), false),
                (3576, 1152)
            );
            // Área menor que a janela: não sai pela esquerda/topo.
            assert_eq!(
                super::place_in_work_area((0, 0), (100, 100), (420, 104), (32, 40), false),
                (0, 0)
            );
        }
    }
}

/// `y` do overlay ancorado logo acima da Dock (pura, mesma regra no Windows e
/// no Linux). `dock` = (esquerda, topo da área de hover, direita, base). Sem
/// cruzamento horizontal mantém `y`; com, encosta a base do overlay a `gap`
/// do topo da Dock — inclusive descendo, se a margem padrão o deixava longe.
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
fn above_dock_anchor(
    (x, y): (i32, i32),
    size: (i32, i32),
    (left, top, right, _bottom): (i32, i32, i32, i32),
    gap: i32,
    min_y: i32,
) -> i32 {
    if x < right && x + size.0 > left {
        (top - size.1 - gap).max(min_y)
    } else {
        y
    }
}

#[cfg(windows)]
fn hwnd_of(w: &WebviewWindow) -> Option<windows::Win32::Foundation::HWND> {
    w.hwnd().ok().map(|h| windows::Win32::Foundation::HWND(h.0))
}

/// Aplica os estilos sem foco (no setup, se a janela já existir).
pub fn prepare(app: &AppHandle) {
    let Some(w) = window(app) else { return };
    prepare_window(&w);
}

/// Destrói a janela do overlay quando o assistente é desligado ou após longa
/// ociosidade, liberando o processo WebView2 da memória.
pub fn destroy(app: &AppHandle) {
    if let Some(w) = window(app) {
        let _ = w.destroy();
    }
    #[cfg(windows)]
    {
        *LAST_RECT.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
    #[cfg(target_os = "linux")]
    {
        *linux::LAST_RECT.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// Jogo em tela cheia exclusiva: nenhuma janela consegue ficar por cima.
pub fn exclusive_fullscreen_active() -> bool {
    #[cfg(windows)]
    {
        win::exclusive_fullscreen()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Posiciona no canto inferior direito com o tamanho lógico pedido e mostra
/// sem ativar. Devolve `true` se o foreground continuou o mesmo.
pub fn show(app: &AppHandle, width: f64, height: f64) -> bool {
    let Some(w) = ensure_window(app) else {
        return true;
    };
    *LAST_SIZE.lock().unwrap_or_else(|e| e.into_inner()) = (width, height);
    #[cfg(windows)]
    {
        let Some(h) = hwnd_of(&w) else { return true };
        let before = win::foreground();
        let (area, scale) = win::target_work_area();
        let pw = (width.clamp(48.0, 480.0) * scale).round() as i32;
        let ph = (height.clamp(36.0, 640.0) * scale).round() as i32;
        let margin = (MARGIN_X * scale).round() as i32;
        let x = match current_anchor() {
            Anchor::BottomCenter => (area.left + (area.right - area.left - pw) / 2).max(area.left),
            Anchor::BottomRight => area.right - pw - margin,
        };
        let mut y = area.bottom - ph - (MARGIN_Y * scale).round() as i32;
        // A Dock do Pulse também é topmost e ocupa a base da tela: o overlay fica
        // sempre logo acima da área de hover dela (estável, mesmo com a Dock
        // auto-oculta) para não pular quando ela aparece. O rect da janela inclui
        // a altura reservada do painel de janelas e jogaria o overlay longe demais.
        if let Some(dock) = crate::custom_dock::dock_window::occupied_rect() {
            y = above_dock_anchor(
                (x, y),
                (pw, ph),
                dock,
                (DOCK_GAP * scale).round() as i32,
                area.top,
            );
        }
        let rect = (x, y, pw, ph);
        let visible = w.is_visible().unwrap_or(false);
        // Só acorda o WebView2 quando está oculto ou suspenso: `tick()` chama
        // `show()` 5x/s para acompanhar a Dock e não deve postar `Resume` toda vez.
        if !visible || crate::webview_memory::is_suspended(w.label()) {
            crate::webview_memory::on_window_shown(&w);
        }
        let mut last = LAST_RECT.lock().unwrap_or_else(|e| e.into_inner());
        if visible && *last == Some(rect) {
            // Mesmo lugar e tamanho: reposicionar só faria a janela piscar.
            return true;
        }
        let resized = last.map(|r| (r.2, r.3)) != Some((pw, ph));
        *last = Some(rect);
        drop(last);
        win::place(h, x, y, pw, ph, true);
        let pill = PILL.load(std::sync::atomic::Ordering::Relaxed);
        if resized || !visible {
            if pill {
                // Pílula de verdade: raio = metade da altura (o DWM só
                // arredonda 8 px, o que deixava uma "caixinha").
                win::set_dwm_frame(h, true);
                win::set_pill_region(h, pw, ph);
            } else {
                win::clear_region(h);
                win::set_dwm_frame(h, false);
                crate::window_shape::apply_rounded(&w, 18.0);
            }
        }
        let after = win::foreground();
        if before != after {
            crate::debug::record_failure(
                "assistant_overlay_show",
                0,
                crate::debug::Failure::new("O overlay mudou a janela em primeiro plano")
                    .stage("foreground")
                    .detail(format!("antes={before:#x} depois={after:#x}")),
            );
        }
        before == after
    }
    #[cfg(target_os = "linux")]
    {
        let Some((pos, size, scale)) = linux::target_work_area(&w) else {
            let _ = w.set_size(tauri::LogicalSize::new(width, height));
            let _ = w.show();
            return true;
        };
        let pw = (width.clamp(48.0, 480.0) * scale).round() as i32;
        let ph = (height.clamp(36.0, 640.0) * scale).round() as i32;
        let margin = (
            (MARGIN_X * scale).round() as i32,
            (MARGIN_Y * scale).round() as i32,
        );
        let (x, y) = linux::place_in_work_area(
            (pos.x, pos.y),
            (size.width, size.height),
            (pw, ph),
            margin,
            current_anchor() == Anchor::BottomCenter,
        );
        let y = match linux::dock_rect(&w) {
            Some(dock) => above_dock_anchor(
                (x, y),
                (pw, ph),
                dock,
                (DOCK_GAP * scale).round() as i32,
                pos.y,
            ),
            None => y,
        };
        let rect = (x, y, pw, ph);
        let visible = w.is_visible().unwrap_or(false);
        let mut last = linux::LAST_RECT.lock().unwrap_or_else(|e| e.into_inner());
        if visible && *last == Some(rect) {
            return true;
        }
        *last = Some(rect);
        drop(last);
        linux::move_resize(&w, x, y, pw, ph);
        if !visible {
            // `show` (sem `set_focus`): com accept_focus=false o gerenciador
            // de janelas não tira o foco da janela ativa.
            let _ = w.show();
            let _ = w.set_always_on_top(true);
            // Alguns gerenciadores reposicionam ao mapear: reaplica a posição.
            let _ = w.set_position(tauri::PhysicalPosition::new(x, y));
            // Na primeira exibição o GTK mapeia com o tamanho antigo (64x64,
            // janela fixa) e só depois aplica o pedido: a pílula nascia mais
            // alta que o previsto e colada na borda. Reafirma tamanho e canto
            // após o mapeamento.
            let late = w.clone();
            std::thread::spawn(move || {
                for delay in [40u64, 120, 300] {
                    std::thread::sleep(std::time::Duration::from_millis(delay));
                    // Um pedido mais novo (outro tamanho) vence este reforço.
                    let current = *linux::LAST_RECT.lock().unwrap_or_else(|e| e.into_inner());
                    if current != Some((x, y, pw, ph)) {
                        break;
                    }
                    linux::move_resize(&late, x, y, pw, ph);
                }
            });
        }
        true
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = w.set_size(tauri::LogicalSize::new(width, height));
        let _ = w.show();
        true
    }
}

/// Permite ao overlay aceitar foco de teclado sob demanda (ex.: digitar nomes
/// dos participantes) e devolve ao estado sem foco assim que o campo perde foco.
pub fn set_keyboard(app: &AppHandle, enabled: bool) {
    let Some(w) = window(app) else { return };
    #[cfg(windows)]
    if let Some(h) = hwnd_of(&w) {
        win::set_keyboard(h, enabled);
    }
    #[cfg(target_os = "linux")]
    linux::set_keyboard(&w, enabled);
    #[cfg(not(any(windows, target_os = "linux")))]
    let _ = (w, enabled);
}

pub fn hide(app: &AppHandle) {
    let Some(w) = window(app) else { return };
    #[cfg(windows)]
    if let Some(h) = hwnd_of(&w) {
        win::set_keyboard(h, false);
        win::hide(h);
        // `ShowWindow(SW_HIDE)` não passa pelo `hide()` do Tauri: sem esta
        // notificação o controller segue com `IsVisible = true` e o Chromium
        // continua pintando a pílula fora da tela (gpu + renderer em repouso).
        crate::webview_memory::on_window_hidden(&w);
        return;
    }
    #[cfg(target_os = "linux")]
    linux::set_keyboard(&w, false);
    let _ = w.hide();
}

pub fn is_visible(app: &AppHandle) -> bool {
    window(app)
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false)
}

/// Chamado ~5x/s enquanto visível: segue a Dock (se ela apareceu ou sumiu,
/// `show` move a janela; sem mudança é no-op) e reafirma o topo.
pub fn tick(app: &AppHandle) {
    let Some(w) = window(app) else { return };
    #[cfg(windows)]
    if let Some(h) = hwnd_of(&w) {
        let (width, height) = *LAST_SIZE.lock().unwrap_or_else(|e| e.into_inner());
        show(app, width, height);
        win::reassert_topmost(h);
    }
    #[cfg(not(windows))]
    let _ = w;
}

#[cfg(test)]
mod anchor_tests {
    use super::above_dock_anchor;

    #[test]
    fn overlay_encosta_na_dock_com_folga_fixa() {
        // 3440x1440: área de hover da Dock começa em y=1318.
        let dock = (1406, 1318, 2033, 1440);
        assert_eq!(
            above_dock_anchor((1584, 1348), (272, 42), dock, 8, 32),
            1268
        );
        // Margem padrão deixava o overlay acima, longe: desce até a Dock.
        assert_eq!(above_dock_anchor((1584, 900), (272, 42), dock, 8, 32), 1268);
        // Fora da faixa horizontal da Dock: não mexe.
        assert_eq!(
            above_dock_anchor((2500, 1348), (400, 66), dock, 8, 32),
            1348
        );
        // Tela pequena: nunca passa do topo da área útil.
        assert_eq!(above_dock_anchor((1584, 40), (272, 1400), dock, 8, 32), 32);
    }
}
