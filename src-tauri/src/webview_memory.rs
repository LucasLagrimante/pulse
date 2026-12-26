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

use std::collections::{HashMap, HashSet};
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

/// Geração monotônica por janela: impede que um `on_window_hidden` enfileirado
/// na UI thread suspenda a janela depois que `on_window_shown` já a reabriu.
fn window_generations() -> &'static Mutex<HashMap<String, u64>> {
    static GENS: OnceLock<Mutex<HashMap<String, u64>>> = OnceLock::new();
    GENS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn bump_generation(label: &str) -> u64 {
    window_generations()
        .lock()
        .map(|mut map| {
            let entry = map.entry(label.to_string()).or_insert(0);
            *entry = entry.wrapping_add(1);
            *entry
        })
        .unwrap_or(0)
}

fn current_generation(label: &str) -> u64 {
    window_generations()
        .lock()
        .map(|map| map.get(label).copied().unwrap_or(0))
        .unwrap_or(0)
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

/// Motivos registrados no log de debug quando o WebView2 é retomado. Sem isso
/// uma amostra de repouso não separa "o suspend foi recusado" de "alguém
/// retomou depois de esconder" — os dois defeitos pedem correções diferentes.
pub const RESUME_REASON_SHOW: &str = "show";
pub const RESUME_REASON_FOCUS: &str = "focus";
pub const RESUME_REASON_RESIZE: &str = "resize";

/// Decide se um ganho de foco deve retomar o WebView2.
///
/// Janela **oculta** não retoma: `SetIsVisible(true)` num WebView escondido
/// devolve o foco ao topo, o gancho `Focused(false)` esconde de novo e o par
/// vira laço. Medido em 1.16.4 (log de debug): `tray-flyout` oculto
/// (`IsWindowVisible=false`) alternou `resume` (motivo `focus`) e `hidden` a
/// ~58 ciclos/s — 32.881 eventos e 10 MB de log em 3 min 24 s, com todos os
/// `TrySuspend` aceitos. O ramo `Resized` ao lado já exigia janela visível.
pub fn should_resume_on_focus(suspended: bool, visible: bool) -> bool {
    suspended && visible
}

/// Decide se a re-tentativa pendente do `TrySuspend` ainda deve chamar
/// `on_window_hidden`. A geração e a marca não bastam: reabrir a `main` pela
/// bandeja depois de uma recusa limpa a marca (`register_suspend_failure`) sem
/// passar por `on_window_shown`/`resume_with_reason`, então a geração fica
/// intacta — sem a checagem de visibilidade o retry esconderia e suspenderia
/// uma janela **visível** (`SetIsVisible(false)` + `TrySuspend`), deixando-a em
/// branco até o próximo `Focused(true)`/`Resized`.
pub fn should_retry_suspend(same_generation: bool, suspended: bool, visible: bool) -> bool {
    same_generation && !suspended && !visible
}

/// Restaura o WebView2 ao modo normal antes/ao exibir a janela.
pub fn on_window_shown(window: &WebviewWindow) {
    let _ = bump_generation(window.label());
    resume_with_reason(window, RESUME_REASON_SHOW);
}

/// Igual a `on_window_shown`, mas registra no log de debug qual caminho
/// retomou o WebView2 (`show`, `Focused(true)` ou `Resized` do gancho).
pub fn resume_with_reason(window: &WebviewWindow, reason: &str) {
    #[cfg(windows)]
    {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            ICoreWebView2_19, ICoreWebView2_3, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
        };
        use windows::core::Interface;

        let label = window.label().to_string();
        let reason = reason.to_string();
        let _ = window.with_webview(move |wv| unsafe {
            // Sobe a visibilidade do controller ANTES do `Resume`: janelas que
            // foram escondidas por `ShowWindow` direto nunca tinham sido
            // marcadas invisíveis, e o par fica consistente para qualquer uma.
            let visible = wv.controller().SetIsVisible(true).is_ok();
            let Ok(core) = wv.controller().CoreWebView2() else {
                crate::debug::record_message(
                    "webview_memory::resume",
                    0,
                    "error",
                    &format!("{label}: CoreWebView2 indisponível ({reason})"),
                );
                return;
            };
            let resumed = core
                .cast::<ICoreWebView2_3>()
                .map(|core3| core3.Resume().is_ok())
                .unwrap_or(false);
            if let Ok(core19) = core.cast::<ICoreWebView2_19>() {
                let _ =
                    core19.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL);
            }
            let outcome = if visible && resumed { "ok" } else { "error" };
            crate::debug::record_message(
                "webview_memory::resume",
                0,
                outcome,
                &format!("{label}: retomado por {reason} (visivel={visible} resume={resumed})"),
            );
        });
    }
    #[cfg(not(windows))]
    let _ = reason;
    forget_suspended(window.label());
    reset_suspend_attempts(window.label());
}

/// Resumo do callback assíncrono do `TrySuspend` para o log de debug:
/// `failure` é o HRESULT quando a chamada foi recusada e `suspended` é o
/// `isSuccessful` devolvido pelo WebView2.
#[cfg_attr(not(windows), allow(dead_code))]
fn suspend_summary(label: &str, failure: Option<u32>, suspended: bool) -> String {
    match (failure, suspended) {
        (Some(code), _) => format!("{label}: TrySuspend recusado (HRESULT 0x{code:08X})"),
        (None, false) => format!("{label}: TrySuspend aceito mas a WebView não suspendeu"),
        (None, true) => format!("{label}: WebView suspenso"),
    }
}

/// Janelas cuja ocultação é de repouso (bandeja): além de suspender, podem
/// devolver páginas ociosas ao Windows. Popups (flyout, launcher, overlay,
/// alt-tab) reabrem logo em seguida e não pagam o trim, que só encareceria a
/// próxima abertura.
pub fn trims_working_set_on_hide(label: &str) -> bool {
    label == "main"
}

/// Teto de re-tentativas do `TrySuspend` depois de uma recusa e intervalo base
/// entre elas. O WebView2 recusa o pedido quando a página ainda está ocupada —
/// típico logo depois de um `show()` — e a recusa é transitória. Sem re-tentar,
/// a janela oculta seguia viva (renderer + gpu pintando) até o usuário abrir de
/// novo (issue #136).
const SUSPEND_MAX_RETRIES: u32 = 4;
const SUSPEND_RETRY_DELAY_MS: u64 = 2_000;

fn suspend_attempts() -> &'static Mutex<HashMap<String, u32>> {
    static ATTEMPTS: OnceLock<Mutex<HashMap<String, u32>>> = OnceLock::new();
    ATTEMPTS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Espera até a próxima tentativa depois de `attempts` recusas seguidas
/// (cresce linearmente); `None` quando o teto de re-tentativas acabou.
#[cfg_attr(not(windows), allow(dead_code))]
fn suspend_retry_delay(attempts: u32) -> Option<std::time::Duration> {
    if attempts > SUSPEND_MAX_RETRIES {
        None
    } else {
        Some(std::time::Duration::from_millis(
            SUSPEND_RETRY_DELAY_MS * u64::from(attempts.max(1)),
        ))
    }
}

/// Registra uma recusa do `TrySuspend`: libera a marca de "suspensa" (senão as
/// ocultações seguintes retornam cedo e a janela nunca é suspensa de novo) e
/// devolve a espera até a próxima tentativa, se ainda houver orçamento.
#[cfg_attr(not(windows), allow(dead_code))]
fn register_suspend_failure(label: &str) -> Option<std::time::Duration> {
    forget_suspended(label);
    let attempts = suspend_attempts()
        .lock()
        .map(|mut map| {
            let entry = map.entry(label.to_string()).or_insert(0);
            *entry += 1;
            *entry
        })
        .unwrap_or(u32::MAX);
    suspend_retry_delay(attempts)
}

/// Zera o contador de recusas depois de uma suspensão aceita ou de um `show`.
fn reset_suspend_attempts(label: &str) {
    if let Ok(mut map) = suspend_attempts().lock() {
        map.remove(label);
    }
}

/// Coloca o WebView2 em modo de baixo consumo de memória quando oculto.
/// Deve ser chamado **após** esconder a janela, por `window.hide()` (Tauri) ou
/// por `ShowWindow` direto: além de `TrySuspend`, marca a WebView como
/// invisível no controller, o que estrangula timers/rAF e para a pintura. Só a
/// janela `main` paga o trim de WorkingSet (ver `trims_working_set_on_hide`).
pub fn on_window_hidden(window: &WebviewWindow) {
    let label = window.label().to_string();
    if is_suspended(&label) {
        return;
    }
    let gen = bump_generation(&label);
    mark_suspended(&label);
    #[cfg(windows)]
    {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            ICoreWebView2_19, ICoreWebView2_3, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        };
        use webview2_com::TrySuspendCompletedHandler;
        use windows::core::Interface;

        let label_for_cb = label.clone();
        let retry_window = window.clone();
        crate::debug::record_message(
            "webview_memory::hidden",
            0,
            "ok",
            &format!("{label}: SetIsVisible(false) + TrySuspend"),
        );
        let _ = window.with_webview(move |wv| unsafe {
            // Se a janela já foi reaberta enquanto o callback esperava na fila
            // da UI thread, aborta para não suspender uma janela visível.
            if current_generation(&label_for_cb) != gen {
                return;
            }
            // Marca a WebView como invisível no controller. `window.hide()` do
            // Tauri já faz isso, mas popups escondidos por `ShowWindow` direto
            // (overlay do assistente, alt-tab, launcher sem foco) ficavam com
            // `IsVisible = true`: o Chromium continuava pintando com a janela
            // fora da tela e o `TrySuspend` era recusado.
            let _ = wv.controller().SetIsVisible(false);
            let Ok(core) = wv.controller().CoreWebView2() else {
                crate::debug::record_message(
                    "webview_memory::suspend",
                    0,
                    "error",
                    &format!("{label_for_cb}: CoreWebView2 indisponível"),
                );
                return;
            };
            if let Ok(core19) = core.cast::<ICoreWebView2_19>() {
                let _ =
                    core19.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW);
            }
            if let Ok(core3) = core.cast::<ICoreWebView2_3>() {
                let label = label_for_cb.clone();
                let handler = TrySuspendCompletedHandler::create(Box::new(move |hr, suspended| {
                    let failure = hr.as_ref().err().map(|e| e.code().0 as u32);
                    let failed = failure.is_some() || !suspended;
                    let outcome = if failed { "error" } else { "ok" };
                    crate::debug::record_message(
                        "webview_memory::suspend",
                        0,
                        outcome,
                        &suspend_summary(&label, failure, suspended),
                    );
                    if failed {
                        crate::debug::record_failure(
                            "webview_suspend",
                            0,
                            crate::debug::Failure::new("WebView2 não suspendeu ao ocultar janela")
                                .stage("try_suspend")
                                .detail(format!("label={label} hr={hr:?} ok={suspended}")),
                        );
                        if let Some(delay) = register_suspend_failure(&label) {
                            crate::debug::record_message(
                                "webview_memory::suspend_retry",
                                0,
                                "ok",
                                &format!(
                                    "{label}: TrySuspend recusado; nova tentativa em {} ms",
                                    delay.as_millis()
                                ),
                            );
                            let retry_label = label.clone();
                            let retry_window = retry_window.clone();
                            std::thread::spawn(move || {
                                std::thread::sleep(delay);
                                if should_retry_suspend(
                                    current_generation(&retry_label) == gen,
                                    is_suspended(&retry_label),
                                    retry_window.is_visible().unwrap_or(false),
                                ) {
                                    on_window_hidden(&retry_window);
                                }
                            });
                        }
                    } else {
                        reset_suspend_attempts(&label);
                    }
                    Ok(())
                }));
                let _ = core3.TrySuspend(&handler);
            } else {
                crate::debug::record_message(
                    "webview_memory::suspend",
                    0,
                    "error",
                    &format!("{label_for_cb}: ICoreWebView2_3 indisponível"),
                );
            }
        });

        if trims_working_set_on_hide(&label) {
            // Aguarda o TrySuspend liberar o heap interno antes de devolver
            // páginas ociosas ao Windows (evita re-paginação imediata).
            let trim_label = label;
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(450));
                if current_generation(&trim_label) == gen && is_suspended(&trim_label) {
                    crate::self_memory::trim_working_set_tree();
                }
            });
        }
    }
    #[cfg(not(windows))]
    let _ = (window, gen);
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

    /// Recusa do `TrySuspend` não pode deixar a janela marcada como suspensa:
    /// as ocultações seguintes retornariam cedo e a janela ficaria viva até o
    /// próximo `show()`. E precisa pedir re-tentativa — a recusa é transitória.
    #[test]
    fn recusa_do_suspende_libera_a_marca_e_pede_retentativa() {
        reset_suspend_attempts("retry-case");
        mark_suspended("retry-case");
        let delay = register_suspend_failure("retry-case").expect("primeira recusa re-tenta");
        assert_eq!(
            delay,
            std::time::Duration::from_millis(SUSPEND_RETRY_DELAY_MS)
        );
        assert!(!is_suspended("retry-case"));

        let mut last = Some(delay);
        for _ in 0..SUSPEND_MAX_RETRIES {
            last = register_suspend_failure("retry-case");
        }
        assert!(
            last.is_none(),
            "o teto de re-tentativas tem de parar o laço"
        );
    }

    /// Um `show()` entre recusas zera o orçamento: o contador é do período
    /// oculto, não da vida da janela.
    #[test]
    fn show_zera_o_orcamento_de_retentativas() {
        reset_suspend_attempts("retry-reset");
        for _ in 0..=SUSPEND_MAX_RETRIES {
            let _ = register_suspend_failure("retry-reset");
        }
        assert!(register_suspend_failure("retry-reset").is_none());
        reset_suspend_attempts("retry-reset");
        assert!(register_suspend_failure("retry-reset").is_some());
    }

    /// Controle negativo do laço do #146: WebView suspenso de janela oculta
    /// não retoma por foco — só janela visível retoma.
    #[test]
    fn foco_so_retoma_webview_de_janela_visivel() {
        assert!(should_resume_on_focus(true, true));
        assert!(!should_resume_on_focus(true, false));
        assert!(!should_resume_on_focus(false, true));
        assert!(!should_resume_on_focus(false, false));
    }

    /// Reopen pela bandeja depois de uma recusa: `register_suspend_failure`
    /// limpou a marca e `on_window_shown` não roda (era `was_suspended ==
    /// false`), então geração intacta + marca limpa parecem permitir o retry —
    /// mas a janela está **visível**. O retry não pode escondê-la.
    #[test]
    fn retry_do_suspende_nao_esconde_janela_visivel() {
        assert!(
            !should_retry_suspend(true, false, true),
            "janela visível não pode ser suspensa pelo retry"
        );
        assert!(should_retry_suspend(true, false, false));
        assert!(!should_retry_suspend(false, false, false));
        assert!(!should_retry_suspend(true, true, false));
    }

    /// Trava de ligação: o guard do retry tem de consultar a visibilidade pelo
    /// predicado (e não só geração/marca), senão o teste acima vira decoração.
    #[test]
    fn retry_consulta_visibilidade_pelo_predicado() {
        let full = include_str!("webview_memory.rs");
        let text = full.split("#[cfg(test)]").next().unwrap_or(full);
        assert!(text.len() < full.len(), "módulo de testes sumiu do recorte");
        assert!(
            text.contains("should_retry_suspend(\n"),
            "o retry do TrySuspend não passa por should_retry_suspend"
        );
        assert!(
            text.contains(".is_visible().unwrap_or(false)"),
            "o retry não consulta a visibilidade da janela"
        );
    }

    #[test]
    fn suspend_summary_separa_recusa_de_suspensao_ausente() {
        let suspenso = suspend_summary("main", None, true);
        assert!(suspenso.contains("suspenso"), "{suspenso}");
        assert!(!suspenso.contains("recusado"), "{suspenso}");

        let recusado = suspend_summary("main", Some(0x8007_139F), false);
        assert!(recusado.contains("recusado"), "{recusado}");
        assert!(recusado.contains("0x8007139F"), "{recusado}");

        let aceito = suspend_summary("main", None, false);
        assert!(aceito.contains("não suspendeu"), "{aceito}");
        assert!(!aceito.contains("recusado"), "{aceito}");
    }

    /// O log de debug é a única forma de saber, sem build instrumentado, se o
    /// `TrySuspend` foi recusado ou se alguém retomou o WebView2 depois de
    /// esconder. Os três eventos têm de continuar registrados no texto.
    #[test]
    fn suspensao_e_retomada_registram_no_log_de_debug() {
        let full = include_str!("webview_memory.rs");
        // Recorta só a metade de produção: os literais procurados abaixo vivem
        // no corpo deste teste, então ler o arquivo inteiro passaria sempre.
        let text = full.split("#[cfg(test)]").next().unwrap_or(full);
        assert!(
            text.len() < full.len(),
            "o módulo de testes sumiu: o recorte da produção não é mais confiável"
        );
        for operation in [
            "webview_memory::hidden",
            "webview_memory::suspend",
            "webview_memory::suspend_retry",
            "webview_memory::resume",
        ] {
            assert!(
                text.contains(operation),
                "evento '{operation}' sumiu do log de debug"
            );
        }
        assert!(
            text.contains("suspend_summary(&label"),
            "resumo do TrySuspend não é mais registrado"
        );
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

    #[test]
    fn geracao_invalida_suspensao_antiga() {
        let g1 = bump_generation("test-gen");
        assert_eq!(current_generation("test-gen"), g1);
        let g2 = bump_generation("test-gen");
        assert_ne!(g1, g2);
        assert_eq!(current_generation("test-gen"), g2);
    }

    /// `window.emit("pulse://foreground-changed", ...)` no Tauri v2 faz
    /// broadcast para TODAS as janelas: abrir o flyout ou o runner acordava o
    /// polling da `main` oculta. Todo envio desse evento precisa usar `emit_to`.
    #[test]
    fn foreground_changed_never_uses_global_broadcast() {
        let sources: [(&str, &str); 4] = [
            ("lib.rs", include_str!("lib.rs")),
            ("tray.rs", include_str!("tray.rs")),
            ("launcher.rs", include_str!("launcher.rs")),
            ("custom_dock.rs", include_str!("custom_dock.rs")),
        ];
        for (who, text) in sources {
            assert!(
                !text.contains(".emit(\"pulse://foreground-changed\""),
                "{who}: usou .emit() global em pulse://foreground-changed; use emit_to(label, ...)"
            );
        }
    }
}
