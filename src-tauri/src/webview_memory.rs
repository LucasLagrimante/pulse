//! Controle fino de memória das janelas WebView2 (Windows).
//!
//! - Janela visível: `MEMORY_USAGE_TARGET_LEVEL_NORMAL` + `Resume()` para
//!   manter 100% da fluidez e responsividade ao usar o aplicativo.
//! - Janela oculta (bandeja / popup fechado): `SetIsVisible(false)` explícito
//!   no controller (senão o Chromium segue pintando e o `TrySuspend` é
//!   recusado — vale para as janelas escondidas por `ShowWindow` direto, que
//!   não passam pelo `hide()` do Tauri), `MEMORY_USAGE_TARGET_LEVEL_LOW` para
//!   incentivar GC agressivo e `TrySuspend()`. A janela `main` na bandeja ainda
//!   devolve páginas ociosas ao Windows via `EmptyWorkingSet`.

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

use tauri::WebviewWindow;

/// Janelas cujo WebView2 já foi suspenso por `on_window_hidden` e ainda não
/// voltou. Restaurar a janela por fora do Tauri (`ShowWindow` da instância
/// única, `SwitchToThisWindow` da Dock, bandeja) não passa por `show()`: sem
/// este registro o `Resume` nunca é chamado e o app reabre com a tela em branco.
fn suspended_windows() -> &'static Mutex<HashSet<String>> {
    static SUSPENDED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    SUSPENDED.get_or_init(|| Mutex::new(HashSet::new()))
}

fn mark_suspended(label: &str) {
    if let Ok(mut set) = suspended_windows().lock() {
        set.insert(label.to_string());
    }
}

fn forget_suspended(label: &str) {
    if let Ok(mut set) = suspended_windows().lock() {
        set.remove(label);
    }
}

/// `true` enquanto o WebView2 desta janela estiver suspenso em repouso.
pub fn is_suspended(label: &str) -> bool {
    suspended_windows()
        .lock()
        .map(|set| set.contains(label))
        .unwrap_or(false)
}

/// Argumentos de linha de comando compartilhados por todas as janelas WebView2.
/// Deve coincidir exatamente com `additionalBrowserArgs` em `tauri.conf.json`:
/// no Windows, o WebView2 rejeita a criação de qualquer janela secundária no
/// mesmo `UserDataFolder` com argumentos diferentes (`0x8007139F`).
pub const ADDITIONAL_BROWSER_ARGS: &str = "--num-raster-threads=2";

/// Aplica os `additional_browser_args` compartilhados ao builder de janelas
/// criadas sob demanda (`launcher`, `assistant-overlay`, `files`).
pub fn apply_shared_browser_args<'a, R: tauri::Runtime, M: tauri::Manager<R>>(
    builder: tauri::WebviewWindowBuilder<'a, R, M>,
) -> tauri::WebviewWindowBuilder<'a, R, M> {
    #[cfg(windows)]
    {
        builder.additional_browser_args(ADDITIONAL_BROWSER_ARGS)
    }
    #[cfg(not(windows))]
    {
        builder
    }
}

/// Restaura o WebView2 ao modo normal antes/ao exibir a janela.
pub fn on_window_shown(window: &WebviewWindow) {
    #[cfg(windows)]
    {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            ICoreWebView2_19, ICoreWebView2_3, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
        };
        use windows::core::Interface;

        let _ = window.with_webview(|wv| unsafe {
            // Sobe a visibilidade do controller ANTES do `Resume`: janelas que
            // foram escondidas por `ShowWindow` direto nunca tinham sido
            // marcadas invisíveis, e o par fica consistente para qualquer uma.
            let _ = wv.controller().SetIsVisible(true);
            let Ok(core) = wv.controller().CoreWebView2() else {
                return;
            };
            if let Ok(core3) = core.cast::<ICoreWebView2_3>() {
                let _ = core3.Resume();
            }
            if let Ok(core19) = core.cast::<ICoreWebView2_19>() {
                let _ =
                    core19.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL);
            }
        });
    }
    #[cfg(not(windows))]
    let _ = window;
    forget_suspended(window.label());
}

/// Janelas cuja ocultação é de repouso (bandeja): além de suspender, podem
/// devolver páginas ociosas ao Windows. Popups (flyout, launcher, overlay,
/// alt-tab) reabrem logo em seguida e não pagam o trim, que só encareceria a
/// próxima abertura.
pub fn trims_working_set_on_hide(label: &str) -> bool {
    label == "main"
}

/// Coloca o WebView2 em modo de baixo consumo de memória quando oculto.
/// Deve ser chamado **após** esconder a janela, por `window.hide()` (Tauri) ou
/// por `ShowWindow` direto: além de `TrySuspend`, marca a WebView como
/// invisível no controller, o que estrangula timers/rAF e para a pintura. Só a
/// janela `main` paga o trim de WorkingSet (ver `trims_working_set_on_hide`).
pub fn on_window_hidden(window: &WebviewWindow) {
    #[cfg(windows)]
    {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            ICoreWebView2_19, ICoreWebView2_3, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        };
        use webview2_com::TrySuspendCompletedHandler;
        use windows::core::Interface;

        let _ = window.with_webview(move |wv| unsafe {
            // Marca a WebView como invisível no controller. `window.hide()` do
            // Tauri já faz isso, mas popups escondidos por `ShowWindow` direto
            // (overlay do assistente, alt-tab, launcher sem foco) ficavam com
            // `IsVisible = true`: o Chromium continuava pintando com a janela
            // fora da tela e o `TrySuspend` era recusado.
            let _ = wv.controller().SetIsVisible(false);
            let Ok(core) = wv.controller().CoreWebView2() else {
                return;
            };
            if let Ok(core19) = core.cast::<ICoreWebView2_19>() {
                let _ =
                    core19.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW);
            }
            if let Ok(core3) = core.cast::<ICoreWebView2_3>() {
                let handler = TrySuspendCompletedHandler::create(Box::new(|_, _| Ok(())));
                let _ = core3.TrySuspend(&handler);
            }
        });

        mark_suspended(window.label());

        if trims_working_set_on_hide(window.label()) {
            // Aguarda o TrySuspend liberar o heap interno antes de devolver
            // páginas ociosas ao Windows (evita re-paginação imediata).
            std::thread::spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(450));
                crate::self_memory::trim_working_set_tree();
            });
        }
    }
    #[cfg(not(windows))]
    let _ = window;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suspensao_e_rastreada_por_label() {
        mark_suspended("main");
        assert!(is_suspended("main"));
        assert!(!is_suspended("tray-flyout"));
        forget_suspended("main");
        assert!(!is_suspended("main"));
    }

    #[test]
    fn tauri_conf_windows_match_shared_browser_args() {
        let raw = include_str!("../tauri.conf.json");
        let parsed: serde_json::Value =
            serde_json::from_str(raw).expect("tauri.conf.json deve ser JSON válido");
        let windows = parsed["app"]["windows"]
            .as_array()
            .expect("app.windows deve ser um array");
        assert!(!windows.is_empty());
        for win in windows {
            let label = win["label"].as_str().unwrap_or("<sem label>");
            let args = win["additionalBrowserArgs"].as_str();
            assert_eq!(
                args,
                Some(ADDITIONAL_BROWSER_ARGS),
                "janela '{label}' em tauri.conf.json diverge de ADDITIONAL_BROWSER_ARGS"
            );
        }
    }

    #[test]
    fn only_the_tray_window_trims_working_set() {
        assert!(trims_working_set_on_hide("main"));
        for label in [
            "tray-flyout",
            "launcher",
            "assistant-overlay",
            "window-switcher",
            "files",
        ] {
            assert!(
                !trims_working_set_on_hide(label),
                "'{label}' é popup e reabre em seguida: não paga o trim"
            );
        }
    }

    /// Janelas escondidas por `ShowWindow` direto não passam pelo `hide()` do
    /// Tauri, então precisam avisar o WebView2 na mão. A varredura é no texto
    /// dos módulos: trocar o `hide()` por outro caminho sem a notificação tem
    /// de reprovar aqui, não na CPU do usuário.
    #[test]
    fn raw_show_hide_paths_notify_the_webview() {
        let sources: [(&str, &str); 3] = [
            ("assistant overlay", include_str!("assistant/overlay.rs")),
            ("launcher", include_str!("launcher.rs")),
            (
                "window switcher",
                include_str!("window_switcher/win_sys.rs"),
            ),
        ];
        for (who, text) in sources {
            assert!(
                text.contains("webview_memory::on_window_hidden"),
                "{who}: esconde a janela sem avisar o WebView2 (on_window_hidden)"
            );
            assert!(
                text.contains("webview_memory::on_window_shown"),
                "{who}: mostra a janela sem avisar o WebView2 (on_window_shown)"
            );
        }
    }
}
