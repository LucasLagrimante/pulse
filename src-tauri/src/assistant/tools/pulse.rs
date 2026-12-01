//! Tools de controle do próprio Pulse pelo Assistente (`pulse_status` e `pulse_configurar`).
//!
//! Só altera preferências conhecidas e reversíveis do Pulse; nunca executa
//! ações destrutivas nem encerra processos de terceiros.

use crate::assistant::{config as assistant_config, host, session};
use crate::beta_features::{self, DockSettingsPatch, ALL_TOP_BAR_WIDGETS};
use serde_json::Value;
use tauri::Emitter;

pub const CONFIG_CHANGED_EVENT: &str = "pulse://assistant-config-changed";

pub struct PulseActionOutcome {
    pub ok: bool,
    pub chip: String,
    pub content: String,
    /// Quando o usuário pede para desativar o próprio Assistente, a sessão
    /// entrega a resposta final antes de desligar para não cortar o áudio/cartão.
    pub defer_disable_assistant: bool,
}

fn on_off(v: bool) -> &'static str {
    if v {
        "ativo"
    } else {
        "desativado"
    }
}

/// Normaliza aliases falados/escritos pelo modelo para a chave canônica da função.
pub fn normalize_feature(raw: &str) -> Option<&'static str> {
    let key = raw.trim().to_ascii_lowercase().replace(['-', ' '], "_");
    match key.as_str() {
        "pulse_shell" | "custom_dock" | "customdock" | "dock" | "barra_superior" => {
            Some("pulse_shell")
        }
        "pulse_runner" | "pulserunner" | "runner" | "launcher" => Some("pulse_runner"),
        "pulse_runner_win_key" | "pulserunnerwinkey" | "tecla_windows" | "win_key" => {
            Some("pulse_runner_win_key")
        }
        "peripheral_battery" | "peripheralbattery" | "bateria_perifericos" | "perifericos" => {
            Some("peripheral_battery")
        }
        "pulse_assistant" | "pulseassistant" | "assistente" => Some("pulse_assistant"),
        "wake_word" | "wakeword" | "escuta_continua" | "palavra_ativacao" => Some("wake_word"),
        "speak_answers" | "speakanswers" | "voz" | "tts" | "fala" => Some("speak_answers"),
        "follow_up" | "followup" | "continuacao" => Some("follow_up"),
        "dock_auto_hide" | "dockautohide" | "auto_ocultar_dock" => Some("dock_auto_hide"),
        "dock_magnification" | "dockmagnification" | "ampliacao_dock" => Some("dock_magnification"),
        "auto_cleanup" | "autocleanup" | "limpeza_automatica" => Some("auto_cleanup"),
        "startup" | "iniciar_com_windows" | "inicializacao" => Some("startup"),
        _ => None,
    }
}

pub fn feature_label(canonical: &str) -> &'static str {
    match canonical {
        "pulse_shell" => "Pulse Shell (Barra Superior e Dock)",
        "pulse_runner" => "Pulse Runner",
        "pulse_runner_win_key" => "Atalho da tecla Windows no Runner",
        "peripheral_battery" => "Bateria de periféricos",
        "pulse_assistant" => "Pulse Assistente",
        "wake_word" => "Escuta contínua do nome",
        "speak_answers" => "Respostas por voz",
        "follow_up" => "Escuta de continuação",
        "dock_auto_hide" => "Auto-ocultar da Dock",
        "dock_magnification" => "Ampliação da Dock",
        "auto_cleanup" => "Limpeza automática de disco",
        "startup" => "Iniciar com o Windows",
        _ => "Função do Pulse",
    }
}

/// Aplica adição/remoção de widgets preservando `tray` (obrigatório) e ordem.
pub fn compute_top_bar_widgets(
    current: &[String],
    requested: &[String],
    enable: bool,
) -> (Vec<String>, Vec<String>) {
    let mut next = current.to_vec();
    let mut changed = Vec::new();
    for raw in requested {
        let id = raw.trim().to_ascii_lowercase();
        if !ALL_TOP_BAR_WIDGETS.contains(&id.as_str()) {
            continue;
        }
        if enable {
            if !next.iter().any(|w| w == &id) {
                next.push(id.clone());
                changed.push(id);
            }
        } else {
            // `tray` é sempre obrigatório na Barra Superior.
            if id == "tray" {
                continue;
            }
            if let Some(pos) = next.iter().position(|w| w == &id) {
                next.remove(pos);
                changed.push(id);
            }
        }
    }
    (next, changed)
}

/// Memória em linguagem natural para o assistente falar: GB a partir de 1 GB.
fn format_memory_mb(mb: f64) -> String {
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0).replace('.', ",")
    } else {
        format!("{:.0} MB", mb)
    }
}

/// Diagnóstico real do estado atual do Pulse (RAM própria + funções ativas).
pub fn status_summary() -> PulseActionOutcome {
    let mem = crate::self_memory::collect();
    let beta = beta_features::load();
    let acfg = assistant_config::load();
    let auto_cleanup = crate::disk_cleanup::is_auto_cleanup_enabled();
    let startup_enabled = crate::startup::get_startup_registration().enabled;
    let host_running = host::is_running();

    let mut lines: Vec<String> = Vec::new();
    if let Some(reason) = &mem.unavailable_reason {
        lines.push(format!("Memória RAM do Pulse: indisponível ({reason})."));
    } else {
        let segs: Vec<String> = mem
            .segments
            .iter()
            .map(|s| {
                format!(
                    "{}: {} ({:.0}%, {} proc.)",
                    s.label,
                    format_memory_mb(s.memory_mb),
                    s.share_percent,
                    s.process_count
                )
            })
            .collect();
        lines.push(format!(
            "Memória RAM atual do Pulse: {} no total ({} processos, estado: {}). Detalhe: {}.",
            format_memory_mb(mem.total_mb),
            mem.process_count,
            mem.status,
            segs.join(" | ")
        ));
    }

    lines.push(format!(
        "Processo de voz local em memória agora: {}.",
        if host_running { "rodando" } else { "parado" }
    ));
    lines.push(format!(
        "Funções do Pulse: pulse_shell={}, pulse_runner={}, pulse_runner_win_key={}, peripheral_battery={}, pulse_assistant={}, wake_word={}, speak_answers={}, follow_up={}, dock_auto_hide={}, dock_magnification={}, auto_cleanup={}, startup={}.",
        on_off(beta.custom_dock),
        on_off(beta.pulse_runner),
        on_off(beta.pulse_runner_win_key),
        on_off(beta.peripheral_battery),
        on_off(beta.pulse_assistant),
        on_off(acfg.wake_word),
        on_off(acfg.speak_answers),
        on_off(acfg.follow_up),
        on_off(beta.dock_auto_hide),
        on_off(beta.dock_magnification),
        on_off(auto_cleanup),
        on_off(startup_enabled),
    ));
    lines.push(format!(
        "Widgets ativos na Barra Superior: {}.",
        beta.top_bar_widgets.join(", ")
    ));

    let chip = if mem.unavailable_reason.is_none() {
        format!("Pulse: {:.0} MB", mem.total_mb)
    } else {
        "Estado do Pulse".into()
    };

    PulseActionOutcome {
        ok: true,
        chip,
        content: lines.join("\n"),
        defer_disable_assistant: false,
    }
}

fn notify_assistant_config_changed() {
    if let Some(app) = session::app_handle() {
        let _ = app.emit(CONFIG_CHANGED_EVENT, ());
    }
}

fn unload_local_memory() -> bool {
    crate::assistant::release_memory()
}

fn apply_single_feature(canonical: &str, enabled: bool) -> PulseActionOutcome {
    let app = session::app_handle();
    let label = feature_label(canonical);
    let verb_done = if enabled { "ativado" } else { "desativado" };

    match canonical {
        "pulse_shell" => {
            match beta_features::set_feature_enabled_sync(app, "customDock", enabled) {
                Ok(_) => PulseActionOutcome {
                    ok: true,
                    chip: format!("{label} {verb_done}"),
                    content: format!("{label} foi {verb_done}."),
                    defer_disable_assistant: false,
                },
                Err(e) => PulseActionOutcome {
                    ok: false,
                    chip: "Falha no Pulse Shell".into(),
                    content: format!("Não foi possível alterar {label}: {e}"),
                    defer_disable_assistant: false,
                },
            }
        }
        "pulse_runner" => {
            match beta_features::set_feature_enabled_sync(app, "pulseRunner", enabled) {
                Ok(_) => PulseActionOutcome {
                    ok: true,
                    chip: format!("Pulse Runner {verb_done}"),
                    content: format!("{label} foi {verb_done}."),
                    defer_disable_assistant: false,
                },
                Err(e) => PulseActionOutcome {
                    ok: false,
                    chip: "Falha no Runner".into(),
                    content: format!("Não foi possível alterar {label}: {e}"),
                    defer_disable_assistant: false,
                },
            }
        }
        "pulse_runner_win_key" => {
            match beta_features::set_feature_enabled_sync(app, "pulseRunnerWinKey", enabled) {
                Ok(_) => PulseActionOutcome {
                    ok: true,
                    chip: format!("Tecla Win {verb_done}"),
                    content: format!("{label} foi {verb_done}."),
                    defer_disable_assistant: false,
                },
                Err(e) => PulseActionOutcome {
                    ok: false,
                    chip: "Falha no atalho".into(),
                    content: format!("Não foi possível alterar {label}: {e}"),
                    defer_disable_assistant: false,
                },
            }
        }
        "peripheral_battery" => {
            match beta_features::set_feature_enabled_sync(app, "peripheralBattery", enabled) {
                Ok(_) => PulseActionOutcome {
                    ok: true,
                    chip: format!("Periféricos {verb_done}"),
                    content: format!("{label} foi {verb_done}."),
                    defer_disable_assistant: false,
                },
                Err(e) => PulseActionOutcome {
                    ok: false,
                    chip: "Falha em periféricos".into(),
                    content: format!("Não foi possível alterar {label}: {e}"),
                    defer_disable_assistant: false,
                },
            }
        }
        "pulse_assistant" => {
            if enabled {
                PulseActionOutcome {
                    ok: true,
                    chip: "Assistente já ativo".into(),
                    content: "O Pulse Assistente já está ativo.".into(),
                    defer_disable_assistant: false,
                }
            } else {
                // Adia o desligamento para o fim desta resposta, assim o usuário
                // recebe a confirmação no cartão e na voz antes de encerrar.
                PulseActionOutcome {
                    ok: true,
                    chip: "Desligando Assistente".into(),
                    content: "O Pulse Assistente será desativado assim que esta resposta terminar."
                        .into(),
                    defer_disable_assistant: true,
                }
            }
        }
        "wake_word" | "speak_answers" | "follow_up" => {
            let mut cfg = assistant_config::load();
            match canonical {
                "wake_word" => cfg.wake_word = enabled,
                "speak_answers" => cfg.speak_answers = enabled,
                "follow_up" => cfg.follow_up = enabled,
                _ => {}
            }
            match assistant_config::save(cfg) {
                Ok(_) => {
                    let _ = crate::assistant::reconfigure();
                    if canonical == "wake_word" && !enabled {
                        // Sem escuta contínua, libera o modelo da RAM se não estiver em uso.
                        crate::self_memory::invalidate_cache();
                    }
                    notify_assistant_config_changed();
                    PulseActionOutcome {
                        ok: true,
                        chip: format!("{label} {verb_done}"),
                        content: format!("{label} foi {verb_done}."),
                        defer_disable_assistant: false,
                    }
                }
                Err(e) => PulseActionOutcome {
                    ok: false,
                    chip: "Falha ao salvar".into(),
                    content: format!("Não foi possível salvar {label}: {e}"),
                    defer_disable_assistant: false,
                },
            }
        }
        "dock_auto_hide" | "dock_magnification" => {
            let patch = if canonical == "dock_auto_hide" {
                DockSettingsPatch {
                    dock_auto_hide: Some(enabled),
                    ..Default::default()
                }
            } else {
                DockSettingsPatch {
                    dock_magnification: Some(enabled),
                    ..Default::default()
                }
            };
            match beta_features::update_dock_settings_sync(app, patch) {
                Ok(_) => PulseActionOutcome {
                    ok: true,
                    chip: format!("{label} {verb_done}"),
                    content: format!("{label} foi {verb_done}."),
                    defer_disable_assistant: false,
                },
                Err(e) => PulseActionOutcome {
                    ok: false,
                    chip: "Falha na Dock".into(),
                    content: format!("Não foi possível atualizar {label}: {e}"),
                    defer_disable_assistant: false,
                },
            }
        }
        "auto_cleanup" => match crate::disk_cleanup::set_auto_cleanup_enabled_sync(enabled) {
            Ok(_) => PulseActionOutcome {
                ok: true,
                chip: format!("Limpeza auto {verb_done}"),
                content: format!("{label} foi {verb_done}."),
                defer_disable_assistant: false,
            },
            Err(e) => PulseActionOutcome {
                ok: false,
                chip: "Falha na limpeza".into(),
                content: format!("Não foi possível alterar {label}: {e}"),
                defer_disable_assistant: false,
            },
        },
        "startup" => match crate::startup::set_startup_registration(enabled) {
            Ok(_) => PulseActionOutcome {
                ok: true,
                chip: format!("Inicialização {verb_done}"),
                content: format!("{label} foi {verb_done}."),
                defer_disable_assistant: false,
            },
            Err(e) => PulseActionOutcome {
                ok: false,
                chip: "Falha na inicialização".into(),
                content: format!("Não foi possível alterar {label}: {e}"),
                defer_disable_assistant: false,
            },
        },
        _ => PulseActionOutcome {
            ok: false,
            chip: "Função desconhecida".into(),
            content: "Função do Pulse não reconhecida.".into(),
            defer_disable_assistant: false,
        },
    }
}

fn apply_light_mode() -> PulseActionOutcome {
    let app = session::app_handle();
    let beta = beta_features::load();
    let mut acfg = assistant_config::load();
    let mut disabled: Vec<&str> = Vec::new();
    let mut errors: Vec<String> = Vec::new();

    if beta.custom_dock {
        match beta_features::set_feature_enabled_sync(app, "customDock", false) {
            Ok(_) => disabled.push("Pulse Shell (Barra Superior e Dock)"),
            Err(e) => errors.push(format!("Pulse Shell: {e}")),
        }
    }
    if beta.pulse_runner {
        match beta_features::set_feature_enabled_sync(app, "pulseRunner", false) {
            Ok(_) => disabled.push("Pulse Runner"),
            Err(e) => errors.push(format!("Pulse Runner: {e}")),
        }
    }
    if beta.peripheral_battery {
        match beta_features::set_feature_enabled_sync(app, "peripheralBattery", false) {
            Ok(_) => disabled.push("Bateria de periféricos"),
            Err(e) => errors.push(format!("Periféricos: {e}")),
        }
    }
    if acfg.wake_word {
        acfg.wake_word = false;
        match assistant_config::save(acfg) {
            Ok(_) => {
                let _ = crate::assistant::reconfigure();
                notify_assistant_config_changed();
                disabled.push("Escuta contínua do nome");
            }
            Err(e) => errors.push(format!("Escuta contínua: {e}")),
        }
    }
    if crate::disk_cleanup::is_auto_cleanup_enabled() {
        match crate::disk_cleanup::set_auto_cleanup_enabled_sync(false) {
            Ok(_) => disabled.push("Limpeza automática de disco"),
            Err(e) => errors.push(format!("Limpeza automática: {e}")),
        }
    }

    let unloaded = unload_local_memory();
    if unloaded {
        disabled.push("modelos de voz descarregados da RAM");
    }

    let summary = if disabled.is_empty() && errors.is_empty() {
        "O Pulse já estava no modo leve (nenhum módulo pesado estava ativo).".to_owned()
    } else if errors.is_empty() {
        format!(
            "Modo leve aplicado. Desativado/liberado: {}. O Assistente continua pronto pelo atalho.",
            disabled.join(", ")
        )
    } else {
        format!(
            "Modo leve aplicado parcialmente. Desativado: {}. Falhas: {}.",
            if disabled.is_empty() {
                "nenhum".into()
            } else {
                disabled.join(", ")
            },
            errors.join("; ")
        )
    };

    PulseActionOutcome {
        ok: errors.is_empty(),
        chip: "Modo leve aplicado".into(),
        content: summary,
        defer_disable_assistant: false,
    }
}

/// Executa a tool `pulse_configurar`.
pub fn configure(args: &Value) -> PulseActionOutcome {
    let action = args
        .get("acao")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();

    match action.as_str() {
        "definir_funcao" => {
            let raw_feature = args
                .get("funcao")
                .and_then(Value::as_str)
                .unwrap_or("");
            let Some(canonical) = normalize_feature(raw_feature) else {
                return PulseActionOutcome {
                    ok: false,
                    chip: "Função desconhecida".into(),
                    content: format!(
                        "Função \"{raw_feature}\" não reconhecida. Funções válidas: pulse_shell, pulse_runner, pulse_runner_win_key, peripheral_battery, pulse_assistant, wake_word, speak_answers, follow_up, dock_auto_hide, dock_magnification, auto_cleanup, startup."
                    ),
                    defer_disable_assistant: false,
                };
            };
            let Some(enabled) = args.get("ativo").and_then(Value::as_bool) else {
                return PulseActionOutcome {
                    ok: false,
                    chip: "Faltou ativo".into(),
                    content: "Informe `ativo` (true ou false) para definir a função.".into(),
                    defer_disable_assistant: false,
                };
            };
            apply_single_feature(canonical, enabled)
        }
        "liberar_ram" => {
            let was_running = unload_local_memory();
            PulseActionOutcome {
                ok: true,
                chip: "RAM liberada".into(),
                content: if was_running {
                    "Modelos locais de voz e índice ocioso do vault foram descarregados da RAM. O Assistente continua ativo e recarrega sob demanda.".into()
                } else {
                    "Índice ocioso liberado; os modelos de voz já estavam descarregados da RAM.".into()
                },
                defer_disable_assistant: false,
            }
        }
        "modo_leve" => apply_light_mode(),
        "widgets_barra" => {
            let Some(enabled) = args.get("ativo").and_then(Value::as_bool) else {
                return PulseActionOutcome {
                    ok: false,
                    chip: "Faltou ativo".into(),
                    content: "Informe `ativo` (true para adicionar, false para remover) e `widgets`."
                        .into(),
                    defer_disable_assistant: false,
                };
            };
            let requested: Vec<String> = args
                .get("widgets")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            if requested.is_empty() {
                return PulseActionOutcome {
                    ok: false,
                    chip: "Sem widgets".into(),
                    content: "Informe ao menos um widget: cpu, ram, gpu, network, peripherals, quotas, volume, clock.".into(),
                    defer_disable_assistant: false,
                };
            }
            let beta = beta_features::load();
            let (next_widgets, changed) =
                compute_top_bar_widgets(&beta.top_bar_widgets, &requested, enabled);
            if changed.is_empty() {
                return PulseActionOutcome {
                    ok: true,
                    chip: "Barra sem alterações".into(),
                    content: "Os widgets pedidos já estavam no estado solicitado (ou incluem `tray`, que é obrigatório).".into(),
                    defer_disable_assistant: false,
                };
            }
            let patch = DockSettingsPatch {
                top_bar_widgets: Some(next_widgets),
                ..Default::default()
            };
            match beta_features::update_dock_settings_sync(session::app_handle(), patch) {
                Ok(_) => {
                    let verb = if enabled { "adicionados" } else { "removidos" };
                    PulseActionOutcome {
                        ok: true,
                        chip: "Barra atualizada".into(),
                        content: format!(
                            "Widgets {} da Barra Superior: {}.",
                            verb,
                            changed.join(", ")
                        ),
                        defer_disable_assistant: false,
                    }
                }
                Err(e) => PulseActionOutcome {
                    ok: false,
                    chip: "Falha na Barra".into(),
                    content: format!("Não foi possível atualizar a Barra Superior: {e}"),
                    defer_disable_assistant: false,
                },
            }
        }
        other => PulseActionOutcome {
            ok: false,
            chip: "Ação inválida".into(),
            content: format!(
                "Ação \"{other}\" inválida. Use: definir_funcao, liberar_ram, modo_leve ou widgets_barra."
            ),
            defer_disable_assistant: false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_known_feature_aliases() {
        assert_eq!(normalize_feature("customDock"), Some("pulse_shell"));
        assert_eq!(normalize_feature("barra superior"), Some("pulse_shell"));
        assert_eq!(normalize_feature("Runner"), Some("pulse_runner"));
        assert_eq!(normalize_feature("escuta_continua"), Some("wake_word"));
        assert_eq!(
            normalize_feature("bateria-perifericos"),
            Some("peripheral_battery")
        );
        assert_eq!(normalize_feature("inexistente"), None);
    }

    #[test]
    fn widgets_never_remove_mandatory_tray() {
        let current = vec![
            "cpu".to_owned(),
            "gpu".to_owned(),
            "quotas".to_owned(),
            "tray".to_owned(),
            "clock".to_owned(),
        ];
        let (next, changed) = compute_top_bar_widgets(
            &current,
            &["gpu".into(), "tray".into(), "quotas".into()],
            false,
        );
        assert_eq!(changed, vec!["gpu".to_owned(), "quotas".to_owned()]);
        assert_eq!(
            next,
            vec!["cpu".to_owned(), "tray".to_owned(), "clock".to_owned()]
        );
    }
}

#[cfg(test)]
mod memory_format_tests {
    use super::format_memory_mb;

    #[test]
    fn memory_is_spoken_in_gb_when_large() {
        assert_eq!(format_memory_mb(390.3), "390 MB");
        assert_eq!(format_memory_mb(2048.0), "2,0 GB");
        assert_eq!(format_memory_mb(53_760.0), "52,5 GB");
    }
}
