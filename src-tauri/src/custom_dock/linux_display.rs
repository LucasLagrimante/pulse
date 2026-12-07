//! Reaplica a geometria do Pulse Shell no Linux quando a tela muda.
//!
//! No Windows a barra e a Dock tratam `WM_DISPLAYCHANGE`; aqui a Barra Superior
//! e a Dock calculavam posição, largura e `_NET_WM_STRUT_PARTIAL` uma única vez.
//! Com o Pulse no autostart, o app sobe junto com o KScreen aplicando o layout de
//! monitores (troca de monitor, de resolução) e o plasmashell ainda carregando:
//! a barra ficava com a medida antiga e o painel do Plasma não era ocultado.
//!
//! Dois gatilhos, ambos reaplicando a configuração inteira (idempotente):
//! - sinais `size-changed` / `monitors-changed` do `GdkScreen`, agrupados por
//!   [`SETTLE`] porque o RandR emite vários eventos por mudança;
//! - rechecagens de arranque: uma depois de o login assentar e, enquanto o painel
//!   do Plasma não estiver oculto, mais algumas (o plasmashell pode levar segundos
//!   para responder ao D-Bus).

use std::sync::{mpsc, Mutex, OnceLock};
use std::time::Duration;
use tauri::AppHandle;

/// Silêncio exigido depois do último sinal antes de reaplicar.
const SETTLE: Duration = Duration::from_millis(700);
/// Rechecagem incondicional depois do arranque.
const BOOT_RECHECK: Duration = Duration::from_secs(3);
/// Novas tentativas (a partir do arranque) enquanto o painel não foi ocultado.
const PANEL_RETRIES: [Duration; 2] = [Duration::from_secs(10), Duration::from_secs(30)];

static SENDER: OnceLock<Mutex<mpsc::Sender<()>>> = OnceLock::new();

fn request_refresh() {
    if let Some(sender) = SENDER.get() {
        if let Ok(sender) = sender.lock() {
            let _ = sender.send(());
        }
    }
}

/// Liga o observador uma vez por processo. Pode ser chamado de qualquer thread:
/// a conexão dos sinais é despachada para a thread do GTK sem esperar.
pub fn watch(app: &AppHandle) {
    if SENDER.get().is_some() {
        return;
    }
    let (sender, receiver) = mpsc::channel::<()>();
    if SENDER.set(Mutex::new(sender.clone())).is_err() {
        return;
    }
    let worker_app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("pulse-shell-display".to_owned())
        .spawn(move || run(&worker_app, &receiver));
    if let Err(err) = spawned {
        crate::debug::record("custom_dock_display_watch", 0, Err(&err.to_string()));
        return;
    }
    let dispatched = app.run_on_main_thread(move || connect_signals(sender));
    if let Err(err) = dispatched {
        crate::debug::record("custom_dock_display_watch", 0, Err(&err.to_string()));
    }
}

/// Agenda as rechecagens de arranque (ver o comentário do módulo).
pub fn schedule_boot_rechecks() {
    let _ = std::thread::Builder::new()
        .name("pulse-shell-recheck".to_owned())
        .spawn(|| {
            std::thread::sleep(BOOT_RECHECK);
            request_refresh();
            let mut waited = BOOT_RECHECK;
            for at in PANEL_RETRIES {
                std::thread::sleep(at.saturating_sub(waited));
                waited = at;
                if !panel_hide_pending() {
                    return;
                }
                request_refresh();
            }
        });
}

/// O usuário quer o painel do Plasma oculto e ele ainda está visível.
fn panel_hide_pending() -> bool {
    let config = crate::beta_features::load();
    config.custom_dock
        && config.dock_hide_native_taskbar
        && super::linux_panel::is_kde_desktop(
            &std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default(),
        )
        && !super::linux_panel::is_hidden()
}

fn connect_signals(sender: mpsc::Sender<()>) {
    let Some(screen) = gtk::gdk::Screen::default() else {
        crate::debug::record(
            "custom_dock_display_watch",
            0,
            Err("GdkScreen indisponível: a geometria do Shell não acompanha a troca de monitor."),
        );
        return;
    };
    let on_size = sender.clone();
    screen.connect_size_changed(move |_| {
        let _ = on_size.send(());
    });
    screen.connect_monitors_changed(move |_| {
        let _ = sender.send(());
    });
}

fn run(app: &AppHandle, receiver: &mpsc::Receiver<()>) {
    while receiver.recv().is_ok() {
        // Agrupa a rajada de eventos de uma mesma mudança.
        while receiver.recv_timeout(SETTLE).is_ok() {}
        let config = crate::beta_features::load();
        if !config.custom_dock {
            continue;
        }
        let result = super::apply_linux_shell(app, &config);
        crate::debug::record(
            "custom_dock_display_refresh",
            0,
            result.as_ref().map(|_| ()).map_err(String::as_str),
        );
    }
}
