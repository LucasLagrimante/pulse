//! Cálculo puro do layout da Barra Superior: itens de hit-test, larguras e
//! posições a partir das dimensões e do estado, sem Direct2D. Ver `render.rs`.

use super::*;

/// Fonte usada para medir um texto da Barra Superior.
#[derive(Clone, Copy)]
pub(super) enum BarFont {
    Bold,
    Medium,
}

/// Resultado do layout de um frame da Barra Superior.
pub(super) struct BarLayout {
    pub(super) items: Vec<HitItem>,
    pub(super) right_draw_items: Vec<(usize, String)>,
    pub(super) tray_screen_rects: Vec<(String, RECT)>,
    /// Texto do app em foco já com o fallback exibido (usado pela pintura).
    pub(super) app_text: String,
}

/// Entradas do layout: tudo que o cálculo lê do estado da Barra.
pub(super) struct BarLayoutInput<'a> {
    pub(super) width: f32,
    pub(super) scale: f32,
    pub(super) bar_rect: RECT,
    pub(super) active_app_name: &'a str,
    pub(super) clock_text: &'a str,
    pub(super) widgets: &'a [String],
    pub(super) peripheral_battery: bool,
    /// (rótulo, dica) do layout de teclado; `None` com um único layout.
    pub(super) keyboard: Option<(&'a str, &'a str)>,
    pub(super) tray_views: &'a [tray_proxy::TrayIconView],
    pub(super) telemetry: &'a ShellTelemetrySnapshot,
}

pub(super) fn compute_bar_layout(
    input: &BarLayoutInput,
    measure: &dyn Fn(&str, BarFont, f32) -> f32,
) -> BarLayout {
    let s = input.scale;
    let w = input.width;
    let pad_x = 10.0 * s;
    let chip_pad = 8.0 * s;
    let gap = 4.0 * s;

    let mut items: Vec<HitItem> = Vec::new();

    // --- ESQUERDA: [Logo Pulse] [App em foco] [Arquivos] ---
    let mut lx = pad_x;
    let pulse_w = 28.0 * s;
    items.push(HitItem {
        action: HitAction::PulseMenu,
        left: lx,
        right: lx + pulse_w,
        tooltip: "Menu Pulse e Sistema".to_owned(),
        alert: 0,
        icon: None,
    });
    lx += pulse_w + gap;

    let app_text = if input.active_app_name.is_empty() {
        "Área de Trabalho".to_owned()
    } else {
        input.active_app_name.to_owned()
    };
    let app_text_w = measure(&app_text, BarFont::Bold, 220.0 * s).min(220.0 * s);
    let app_item_w = app_text_w + chip_pad * 2.0;
    items.push(HitItem {
        action: HitAction::ActiveApp,
        left: lx,
        right: lx + app_item_w,
        tooltip: format!("Aplicativo em foco: {app_text}"),
        alert: 0,
        icon: None,
    });
    lx += app_item_w + gap;

    let files_text_w = measure("Arquivos", BarFont::Medium, 120.0 * s);
    let files_w = 15.0 * s + 4.0 * s + files_text_w + chip_pad * 2.0;
    items.push(HitItem {
        action: HitAction::FilesButton,
        left: lx,
        right: lx + files_w,
        tooltip: "Abrir Explorador de Arquivos do Pulse".to_owned(),
        alert: 0,
        icon: None,
    });
    lx += files_w + gap;

    let transcripts_text_w = measure("Transcrições", BarFont::Medium, 140.0 * s);
    let transcripts_w = 15.0 * s + 4.0 * s + transcripts_text_w + chip_pad * 2.0;
    items.push(HitItem {
        action: HitAction::TranscriptsButton,
        left: lx,
        right: lx + transcripts_w,
        tooltip: "Últimos ditados e reuniões (copiar transcrição)".to_owned(),
        alert: 0,
        icon: None,
    });
    let left_end = lx + transcripts_w + 12.0 * s;

    // --- DIREITA: segue exatamente a ordem de `config.top_bar_widgets` ---
    struct RightSpec {
        action: HitAction,
        width: f32,
        label: String,
        tooltip: String,
        alert: u8,
        icon: Option<WidgetIcon>,
    }

    let mut right_specs: Vec<RightSpec> = Vec::new();
    let tray_slot_w = 22.0 * s;
    let mut battery_placed = false;

    let push_battery = |specs: &mut Vec<RightSpec>| {
        // Teclado fica junto da bateria e do relógio, fora da lista configurável.
        if let Some((label, tooltip)) = input.keyboard {
            specs.push(RightSpec {
                action: HitAction::Keyboard,
                width: measure(label, BarFont::Medium, 100.0 * s) + chip_pad * 2.0,
                label: label.to_owned(),
                tooltip: tooltip.to_owned(),
                alert: 0,
                icon: None,
            });
        }
        // Bateria de notebook (somente quando BatteryFlag != 128 && BatteryLifePercent <= 100)
        if let Some(ref bat) = input.telemetry.battery {
            let text = format!("{}%", bat.percent);
            let tw = measure(&text, BarFont::Medium, 80.0 * s);
            let bw = 16.0 * s + 3.0 * s + tw + chip_pad * 1.5;
            specs.push(RightSpec {
                action: HitAction::Battery,
                width: bw,
                label: text,
                tooltip: format!(
                    "Bateria do notebook: {}%{}",
                    bat.percent,
                    if bat.charging { " (carregando)" } else { "" }
                ),
                alert: if !bat.charging && bat.percent <= 20 {
                    1
                } else {
                    0
                },
                icon: None,
            });
        }
    };

    for widget_id in input.widgets {
        match widget_id.as_str() {
            "tray" => {
                for view in input.tray_views.iter().take(MAX_TRAY_ICONS_BAR) {
                    right_specs.push(RightSpec {
                        action: HitAction::TrayIcon(view.id.clone()),
                        width: tray_slot_w,
                        label: String::new(),
                        tooltip: if view.tip.is_empty() {
                            "Ícone da bandeja (arraste para reordenar)".to_owned()
                        } else {
                            view.tip.clone()
                        },
                        alert: 0,
                        icon: None,
                    });
                }
            }
            "volume" => {
                if let (Some(pct), Some(muted)) =
                    (input.telemetry.volume_percent, input.telemetry.volume_muted)
                {
                    let text = if muted {
                        "Mudo".to_owned()
                    } else {
                        format!("{pct}%")
                    };
                    let tw = measure(&text, BarFont::Medium, 80.0 * s);
                    let vw = 16.0 * s + 3.0 * s + tw + chip_pad * 1.5;
                    right_specs.push(RightSpec {
                        action: HitAction::Volume,
                        width: vw,
                        label: text,
                        tooltip: if muted {
                            "Som silenciado (clique abre Painel de Áudio · direito alterna mudo · roda ajusta)"
                                .to_owned()
                        } else {
                            format!(
                                "Volume: {pct}% (clique abre Painel de Áudio · direito alterna mudo · roda ajusta)"
                            )
                        },
                        alert: 0,
                        icon: None,
                    });
                }
            }
            "clock" => {
                if !battery_placed {
                    push_battery(&mut right_specs);
                    battery_placed = true;
                }
                let cw = measure(input.clock_text, BarFont::Medium, 200.0 * s) + chip_pad * 2.0;
                right_specs.push(RightSpec {
                    action: HitAction::Clock,
                    width: cw,
                    label: input.clock_text.to_owned(),
                    tooltip: "Calendário, data e hora (clique para abrir · arraste para reordenar)"
                        .to_owned(),
                    alert: 0,
                    icon: None,
                });
            }
            "peripherals" => {
                if input.peripheral_battery {
                    if input.telemetry.peripherals.is_empty() {
                        let label = "Perif. —".to_owned();
                        let tw = measure(&label, BarFont::Medium, 180.0 * s);
                        let pw = 15.0 * s + 4.0 * s + tw + chip_pad * 1.5;
                        right_specs.push(RightSpec {
                            action: HitAction::Widget("peripherals".to_owned()),
                            width: pw,
                            label,
                            tooltip: "Nenhum periférico com bateria medida (clique para abrir)"
                                .to_owned(),
                            alert: 0,
                            icon: Some(WidgetIcon::Glyph(peripheral_glyph(
                                crate::peripheral_battery::PeripheralKind::Mouse,
                            ))),
                        });
                    } else {
                        for p in &input.telemetry.peripherals {
                            let tw = measure(&p.label, BarFont::Medium, 180.0 * s);
                            let pw = 15.0 * s + 4.0 * s + tw + chip_pad * 1.5;
                            right_specs.push(RightSpec {
                                action: HitAction::Widget("peripherals".to_owned()),
                                width: pw,
                                label: p.label.clone(),
                                tooltip: p.tooltip.clone(),
                                alert: u8::from(p.low_battery),
                                icon: Some(WidgetIcon::Glyph(peripheral_glyph(p.kind))),
                            });
                        }
                    }
                }
            }
            "quotas" => {
                for q in &input.telemetry.quotas {
                    let tw = measure(&q.label, BarFont::Medium, 180.0 * s);
                    let qw = 15.0 * s + 4.0 * s + tw + chip_pad * 1.5;
                    right_specs.push(RightSpec {
                        action: HitAction::Widget("quotas".to_owned()),
                        width: qw,
                        label: q.label.clone(),
                        tooltip: q.tooltip.clone(),
                        alert: q.severity,
                        icon: Some(WidgetIcon::Vector(VectorIcon::Quotas)),
                    });
                }
            }
            other => {
                if let Some(sp) = widget_spec(other, input.telemetry, s, measure) {
                    right_specs.push(RightSpec {
                        action: HitAction::Widget(widget_id.clone()),
                        width: sp.0,
                        label: sp.1,
                        tooltip: sp.2,
                        alert: sp.3,
                        icon: Some(WidgetIcon::Vector(sp.4)),
                    });
                }
            }
        }
    }
    if !battery_placed {
        push_battery(&mut right_specs);
    }

    // Posiciona da direita para a esquerda respeitando `left_end`
    let total_right_w: f32 = right_specs.iter().map(|r| r.width).sum::<f32>()
        + gap * right_specs.len().saturating_sub(1) as f32;
    let mut rx = (w - pad_x - total_right_w).max(left_end);

    let mut tray_screen_rects: Vec<(String, RECT)> = Vec::new();
    let mut right_draw_items: Vec<(usize, String)> = Vec::new();

    for sp in right_specs {
        if rx + sp.width > w - pad_x + 1.0 {
            break;
        }
        if let HitAction::TrayIcon(ref id) = sp.action {
            tray_screen_rects.push((
                id.clone(),
                RECT {
                    left: input.bar_rect.left + rx.round() as i32,
                    top: input.bar_rect.top,
                    right: input.bar_rect.left + (rx + sp.width).round() as i32,
                    bottom: input.bar_rect.bottom,
                },
            ));
        }
        let item_idx = items.len();
        items.push(HitItem {
            action: sp.action,
            left: rx,
            right: rx + sp.width,
            tooltip: sp.tooltip,
            alert: sp.alert,
            icon: sp.icon,
        });
        right_draw_items.push((item_idx, sp.label));
        rx += sp.width + gap;
    }

    BarLayout {
        items,
        right_draw_items,
        tray_screen_rects,
        app_text,
    }
}

pub(super) fn widget_spec(
    widget_id: &str,
    telemetry: &ShellTelemetrySnapshot,
    scale: f32,
    measure: &dyn Fn(&str, BarFont, f32) -> f32,
) -> Option<(f32, String, String, u8, VectorIcon)> {
    let s = scale;
    let pad = 8.0 * s;
    let (label, tip, alert, icon) = match widget_id {
        "cpu" => {
            let text = match telemetry.cpu_percent {
                Some(v) => format!("{:.0}%", v),
                None => "—".to_owned(),
            };
            let tip = match telemetry.cpu_percent {
                Some(v) => {
                    format!("CPU: {v:.1}% · clique: apps · duplo: Desempenho")
                }
                None => "CPU: aguardando leitura · clique: apps · duplo: Desempenho".to_owned(),
            };
            (text, tip, 0, VectorIcon::Cpu)
        }
        "ram" => {
            let text = match telemetry.ram_percent {
                Some(v) => format!("{:.0}%", v),
                None => "—".to_owned(),
            };
            let tip = telemetry
                .ram_detail
                .clone()
                .map(|detail| format!("{detail} · clique: apps · duplo: Desempenho"))
                .unwrap_or_else(|| "Memória RAM · clique: apps · duplo: Desempenho".to_owned());
            (text, tip, 0, VectorIcon::Ram)
        }
        "gpu" => {
            let text = match telemetry.gpu_percent {
                Some(v) => format!("{:.0}%", v),
                None => "—".to_owned(),
            };
            let tip = match telemetry.gpu_percent {
                Some(v) => {
                    format!("GPU: {v:.1}% · clique: apps · duplo: Desempenho")
                }
                None => "GPU: telemetria indisponível neste adaptador · clique: apps · duplo: Desempenho".to_owned(),
            };
            (text, tip, 0, VectorIcon::Gpu)
        }
        "network" => {
            let text = match (telemetry.net_rx_bps, telemetry.net_tx_bps) {
                (Some(rx), Some(tx)) => {
                    format!("↓{} ↑{}", format_rate_compact(rx), format_rate_compact(tx))
                }
                _ => "↓— ↑—".to_owned(),
            };
            let tip = match (telemetry.net_rx_bps, telemetry.net_tx_bps) {
                (Some(rx), Some(tx)) => format!(
                    "Rede — Download: {}/s · Upload: {}/s · clique: rede e Wi-Fi · direito: opções · duplo: Desempenho",
                    format_rate_compact(rx),
                    format_rate_compact(tx)
                ),
                _ => "Rede: aguardando delta das interfaces ativas · clique: rede e Wi-Fi · direito: opções · duplo: Desempenho".to_owned(),
            };
            (text, tip, 0, VectorIcon::Network)
        }
        "media" => {
            let media = telemetry.media.as_ref()?;
            let label = media.compact_label(22);
            let tip = match &media.artist {
                Some(artist) => format!(
                    "{} — {} ({}) · clique: controles",
                    media.title, artist, media.player_name
                ),
                None => format!(
                    "{} ({}) · clique: controles",
                    media.title, media.player_name
                ),
            };
            (label, tip, 0, VectorIcon::Media)
        }
        "peripherals" | "quotas" => return None,
        _ => return None,
    };
    let tw = measure(&label, BarFont::Medium, 180.0 * s);
    Some((15.0 * s + 4.0 * s + tw + pad * 1.5, label, tip, alert, icon))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn medida(text: &str, _font: BarFont, max_w: f32) -> f32 {
        (text.chars().count() as f32 * 10.0).min(max_w)
    }

    fn layout_com_relogio(width: f32, widgets: &[String]) -> BarLayout {
        let telemetry = ShellTelemetrySnapshot::default();
        let input = BarLayoutInput {
            width,
            scale: 1.0,
            bar_rect: RECT {
                left: 0,
                top: 0,
                right: width as i32,
                bottom: 32,
            },
            active_app_name: "Bloco de Notas",
            clock_text: "12:34",
            widgets,
            peripheral_battery: false,
            keyboard: None,
            tray_views: &[],
            telemetry: &telemetry,
        };
        compute_bar_layout(&input, &medida)
    }

    #[test]
    fn relogio_ocupa_a_direita_com_largura_do_texto_mais_os_dois_paddings() {
        let widgets = vec!["clock".to_string()];
        let layout = layout_com_relogio(1000.0, &widgets);
        assert_eq!(layout.items.len(), 5);
        let relogio = layout.items.last().expect("item do relogio");
        assert!(matches!(&relogio.action, HitAction::Clock));
        // "12:34" = 5 chars * 10 px + 2 * chip_pad (8 px) = 66 px, colado na borda direita (1000 - pad_x 10).
        assert_eq!(relogio.left, 924.0);
        assert_eq!(relogio.right, 990.0);
        assert_eq!(layout.right_draw_items, vec![(4, "12:34".to_owned())]);
        assert_eq!(layout.app_text, "Bloco de Notas");
    }

    #[test]
    fn widget_que_nao_cabe_nao_vira_item_nem_empurra_o_bloco_esquerdo() {
        // Controle negativo: o bloco esquerdo termina em 488 e a borda direita fica em 500;
        // o relogio (66 px) nao cabe, entao e descartado em vez de sobrepor os botoes.
        let widgets = vec!["clock".to_string()];
        let layout = layout_com_relogio(500.0, &widgets);
        assert!(layout
            .items
            .iter()
            .all(|item| item.action != HitAction::Clock));
        assert_eq!(layout.items.len(), 4);
        assert!(layout.right_draw_items.is_empty());
        // E sem o widget na lista, nenhum relogio e criado mesmo com sobra de espaco.
        let sem_relogio = layout_com_relogio(1000.0, &[]);
        assert!(sem_relogio
            .items
            .iter()
            .all(|item| item.action != HitAction::Clock));
    }
}
