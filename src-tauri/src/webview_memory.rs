//! Controle fino de memória das janelas WebView2 (Windows).
//!
//! - Janela visível: `MEMORY_USAGE_TARGET_LEVEL_NORMAL` + `Resume()` para
//!   manter 100% da fluidez e responsividade ao usar o aplicativo.
//! - Janela oculta (bandeja / popup fechado): `MEMORY_USAGE_TARGET_LEVEL_LOW`
//!   para incentivar GC agressivo e liberação de caches internos do Chromium;
//!   para a janela `main` na bandeja, também aciona `TrySuspend()` e devolve
//!   páginas ociosas ao Windows via `EmptyWorkingSet`.

use tauri::WebviewWindow;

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
}

/// Coloca o WebView2 em modo de baixo consumo de memória quando oculto.
/// Deve ser chamado **após** `window.hide()` (o `TrySuspend` exige a janela
/// invisível no WebView2).
pub fn on_window_hidden(window: &WebviewWindow, suspend: bool) {
    #[cfg(windows)]
    {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            ICoreWebView2_19, ICoreWebView2_3, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        };
        use webview2_com::TrySuspendCompletedHandler;
        use windows::core::Interface;

        let _ = window.with_webview(move |wv| unsafe {
            let Ok(core) = wv.controller().CoreWebView2() else {
                return;
            };
            if let Ok(core19) = core.cast::<ICoreWebView2_19>() {
                let _ =
                    core19.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW);
            }
            if suspend {
                if let Ok(core3) = core.cast::<ICoreWebView2_3>() {
                    let handler = TrySuspendCompletedHandler::create(Box::new(|_, _| Ok(())));
                    let _ = core3.TrySuspend(&handler);
                }
            }
        });

        if suspend {
            // Aguarda o TrySuspend liberar o heap interno antes de devolver
            // páginas ociosas ao Windows (evita re-paginação imediata).
            std::thread::spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(450));
                crate::self_memory::trim_working_set_tree();
            });
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (window, suspend);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
