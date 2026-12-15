//! Detalhe de `topbar` — ver `topbar/mod.rs`.

use super::*;

impl TopBarState {
    pub(super) fn build_layout_and_render(&mut self) {
        if self.fullscreen {
            return;
        }
        let s = self.scale;
        let w = self.surface.width as f32;
        let h = self.surface.height as f32;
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

        let app_text = if self.active_app_name.is_empty() {
            "Área de Trabalho".to_owned()
        } else {
            self.active_app_name.clone()
        };
        let app_text_w = self
            .measure_text(&app_text, &self.font_bold, 220.0 * s)
            .min(220.0 * s);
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

        let files_text_w = self.measure_text("Arquivos", &self.font_medium, 120.0 * s);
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

        let transcripts_text_w = self.measure_text("Transcrições", &self.font_medium, 140.0 * s);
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

        let push_battery = |specs: &mut Vec<RightSpec>, this: &Self| {
            // Bateria de notebook (somente quando BatteryFlag != 128 && BatteryLifePercent <= 100)
            if let Some(ref bat) = this.telemetry.battery {
                let text = format!("{}%", bat.percent);
                let tw = this.measure_text(&text, &this.font_medium, 80.0 * s);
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

        for widget_id in &self.config.top_bar_widgets {
            match widget_id.as_str() {
                "tray" => {
                    for view in self.tray_views.iter().take(MAX_TRAY_ICONS_BAR) {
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
                        (self.telemetry.volume_percent, self.telemetry.volume_muted)
                    {
                        let text = if muted {
                            "Mudo".to_owned()
                        } else {
                            format!("{pct}%")
                        };
                        let tw = self.measure_text(&text, &self.font_medium, 80.0 * s);
                        let vw = 16.0 * s + 3.0 * s + tw + chip_pad * 1.5;
                        right_specs.push(RightSpec {
                            action: HitAction::Volume,
                            width: vw,
                            label: text,
                            tooltip: if muted {
                                "Som silenciado (clique alterna mudo · direito abre Painel de Áudio · roda ajusta)"
                                    .to_owned()
                            } else {
                                format!(
                                    "Volume: {pct}% (clique alterna mudo · direito abre Painel de Áudio · roda ajusta)"
                                )
                            },
                            alert: 0,
                            icon: None,
                        });
                    }
                }
                "clock" => {
                    if !battery_placed {
                        push_battery(&mut right_specs, self);
                        battery_placed = true;
                    }
                    let cw =
                        self.measure_text(&self.clock_text, self.font_semi_or_med(), 200.0 * s)
                            + chip_pad * 2.0;
                    right_specs.push(RightSpec {
                        action: HitAction::Clock,
                        width: cw,
                        label: self.clock_text.clone(),
                        tooltip:
                            "Calendário, data e hora (clique para abrir · arraste para reordenar)"
                                .to_owned(),
                        alert: 0,
                        icon: None,
                    });
                }
                "peripherals" => {
                    if self.config.peripheral_battery {
                        if self.telemetry.peripherals.is_empty() {
                            let label = "Perif. —".to_owned();
                            let tw = self.measure_text(&label, &self.font_medium, 180.0 * s);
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
                            for p in &self.telemetry.peripherals {
                                let tw = self.measure_text(&p.label, &self.font_medium, 180.0 * s);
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
                    for q in &self.telemetry.quotas {
                        let tw = self.measure_text(&q.label, &self.font_medium, 180.0 * s);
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
                    if let Some(sp) = self.build_widget_spec(other) {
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
            push_battery(&mut right_specs, self);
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
                        left: self.bar_rect.left + rx.round() as i32,
                        top: self.bar_rect.top,
                        right: self.bar_rect.left + (rx + sp.width).round() as i32,
                        bottom: self.bar_rect.bottom,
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
        tray_proxy::update_icon_rects(tray_screen_rects);

        // --- DESENHO DIRECT2D NA DIB ---
        let dark = self.config.dock_theme == "dark";
        let bg = if dark {
            rgba(0.10, 0.12, 0.15, 0.90)
        } else {
            rgba(0.95, 0.965, 0.985, 0.90)
        };
        let hairline = if dark {
            rgba(1.0, 1.0, 1.0, 0.10)
        } else {
            rgba(0.16, 0.23, 0.31, 0.14)
        };
        let hover_fill = if dark {
            rgba(1.0, 1.0, 1.0, 0.11)
        } else {
            rgba(0.10, 0.16, 0.24, 0.08)
        };
        let chip_fill = if dark {
            rgba(1.0, 1.0, 1.0, 0.06)
        } else {
            rgba(0.10, 0.16, 0.24, 0.05)
        };
        let text_primary = if dark {
            rgba(0.94, 0.96, 0.99, 0.96)
        } else {
            rgba(0.11, 0.16, 0.22, 0.94)
        };
        let text_muted = if dark {
            rgba(0.76, 0.82, 0.89, 0.78)
        } else {
            rgba(0.28, 0.36, 0.45, 0.80)
        };
        let warn_bg = rgba(0.94, 0.56, 0.07, 0.22);
        let warn_fg = if dark {
            rgba(0.98, 0.70, 0.24, 1.0)
        } else {
            rgba(0.76, 0.39, 0.02, 1.0)
        };
        let crit_bg = rgba(0.90, 0.22, 0.22, 0.24);
        let crit_fg = if dark {
            rgba(1.0, 0.46, 0.46, 1.0)
        } else {
            rgba(0.75, 0.11, 0.14, 1.0)
        };

        self.surface.clear_bits();
        let bind_rc = RECT {
            left: 0,
            top: 0,
            right: self.surface.width,
            bottom: self.surface.height,
        };

        unsafe {
            if let Err(err) = self.dc_target.BindDC(self.surface.memdc, &bind_rc) {
                shell_log::error(
                    "topbar_render",
                    "BindDC falhou na Barra Superior",
                    format!("{err}"),
                );
                return;
            }
            self.dc_target.BeginDraw();
            self.dc_target.Clear(Some(&rgba(0.0, 0.0, 0.0, 0.0)));

            if let (
                Ok(bg_brush),
                Ok(line_brush),
                Ok(hover_brush),
                Ok(chip_brush),
                Ok(fg_brush),
                Ok(muted_brush),
                Ok(warn_bg_brush),
                Ok(warn_fg_brush),
                Ok(crit_bg_brush),
                Ok(crit_fg_brush),
            ) = (
                self.dc_target.CreateSolidColorBrush(&bg, None),
                self.dc_target.CreateSolidColorBrush(&hairline, None),
                self.dc_target.CreateSolidColorBrush(&hover_fill, None),
                self.dc_target.CreateSolidColorBrush(&chip_fill, None),
                self.dc_target.CreateSolidColorBrush(&text_primary, None),
                self.dc_target.CreateSolidColorBrush(&text_muted, None),
                self.dc_target.CreateSolidColorBrush(&warn_bg, None),
                self.dc_target.CreateSolidColorBrush(&warn_fg, None),
                self.dc_target.CreateSolidColorBrush(&crit_bg, None),
                self.dc_target.CreateSolidColorBrush(&crit_fg, None),
            ) {
                // Fundo da barra superior + divisor sutil inferior de 1px
                self.dc_target.FillRectangle(
                    &D2D_RECT_F {
                        left: 0.0,
                        top: 0.0,
                        right: w,
                        bottom: h - 1.0,
                    },
                    &bg_brush,
                );
                self.dc_target.FillRectangle(
                    &D2D_RECT_F {
                        left: 0.0,
                        top: h - 1.0,
                        right: w,
                        bottom: h,
                    },
                    &line_brush,
                );

                // Fundo de hover / chip de widget / alertas
                for item in &items {
                    let is_hovered = self.hovered.as_ref() == Some(&item.action);
                    let pill = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: item.left,
                            top: 4.0 * s,
                            right: item.right,
                            bottom: h - 5.0 * s,
                        },
                        radiusX: 6.0 * s,
                        radiusY: 6.0 * s,
                    };
                    if item.alert == 2 {
                        self.dc_target.FillRoundedRectangle(&pill, &crit_bg_brush);
                    } else if item.alert == 1 {
                        self.dc_target.FillRoundedRectangle(&pill, &warn_bg_brush);
                    } else if is_hovered {
                        self.dc_target.FillRoundedRectangle(&pill, &hover_brush);
                    } else if matches!(item.action, HitAction::Widget(_)) {
                        self.dc_target.FillRoundedRectangle(&pill, &chip_brush);
                    }
                }

                // 1. Logo Pulse
                if let Some(item) = items.first() {
                    let logo_bmp = if dark {
                        self.pulse_logo_dark.as_ref()
                    } else {
                        self.pulse_logo_light.as_ref()
                    };
                    if let Some(bmp) = logo_bmp {
                        let ls = 18.0 * s;
                        let lx = (item.left + item.right - ls) * 0.5;
                        let ly = (h - ls) * 0.5;
                        self.dc_target.DrawBitmap(
                            bmp,
                            Some(&D2D_RECT_F {
                                left: lx,
                                top: ly,
                                right: lx + ls,
                                bottom: ly + ls,
                            }),
                            1.0,
                            windows::Win32::Graphics::Direct2D::D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                    }
                }

                // 2. Nome do app em foco
                if let Some(item) = items.get(1) {
                    let wide: Vec<u16> = app_text.encode_utf16().collect();
                    let rect = D2D_RECT_F {
                        left: item.left + chip_pad,
                        top: 0.0,
                        right: item.right - chip_pad,
                        bottom: h - 1.0,
                    };
                    self.dc_target.DrawText(
                        &wide,
                        &self.font_bold,
                        &rect,
                        &fg_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }

                // 3. Botão Arquivos
                if let Some(item) = items.get(2) {
                    let glyph = [0xE8B7u16]; // Folder glyph Segoe Fluent/MDL2
                    let gr = D2D_RECT_F {
                        left: item.left + chip_pad,
                        top: 0.0,
                        right: item.left + chip_pad + 15.0 * s,
                        bottom: h - 1.0,
                    };
                    self.dc_target.DrawText(
                        &glyph,
                        &self.font_glyph,
                        &gr,
                        &muted_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                    let wide: Vec<u16> = "Arquivos".encode_utf16().collect();
                    let tr = D2D_RECT_F {
                        left: item.left + chip_pad + 19.0 * s,
                        top: 0.0,
                        right: item.right - chip_pad,
                        bottom: h - 1.0,
                    };
                    self.dc_target.DrawText(
                        &wide,
                        &self.font_medium,
                        &tr,
                        &fg_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }

                // 4. Botão Transcrições (últimos ditados e reuniões)
                if let Some(item) = items.get(3) {
                    let glyph = [0xE720u16]; // Microphone glyph Segoe Fluent/MDL2
                    let gr = D2D_RECT_F {
                        left: item.left + chip_pad,
                        top: 0.0,
                        right: item.left + chip_pad + 15.0 * s,
                        bottom: h - 1.0,
                    };
                    self.dc_target.DrawText(
                        &glyph,
                        &self.font_glyph,
                        &gr,
                        &muted_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                    let wide: Vec<u16> = "Transcrições".encode_utf16().collect();
                    let tr = D2D_RECT_F {
                        left: item.left + chip_pad + 19.0 * s,
                        top: 0.0,
                        right: item.right - chip_pad,
                        bottom: h - 1.0,
                    };
                    self.dc_target.DrawText(
                        &wide,
                        &self.font_medium,
                        &tr,
                        &fg_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }

                // 5. Itens da direita
                for (item_idx, label) in right_draw_items {
                    let Some(item) = items.get(item_idx) else {
                        continue;
                    };
                    let brush = match item.alert {
                        2 => &crit_fg_brush,
                        1 => &warn_fg_brush,
                        _ => &fg_brush,
                    };
                    match &item.action {
                        HitAction::TrayIcon(ref id) => {
                            if let Some((_, Some(bmp))) =
                                self.tray_bitmaps.iter().find(|(k, _)| k == id)
                            {
                                let isz = 16.0 * s;
                                let ix = (item.left + item.right - isz) * 0.5;
                                let iy = (h - isz) * 0.5;
                                self.dc_target.DrawBitmap(
                                    bmp,
                                    Some(&D2D_RECT_F {
                                        left: ix,
                                        top: iy,
                                        right: ix + isz,
                                        bottom: iy + isz,
                                    }),
                                    1.0,
                                    windows::Win32::Graphics::Direct2D::D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                    None,
                                );
                            }
                        }
                        HitAction::Volume => {
                            let glyph = [volume_glyph(
                                self.telemetry.volume_percent.unwrap_or(50),
                                self.telemetry.volume_muted.unwrap_or(false),
                            )];
                            let gr = D2D_RECT_F {
                                left: item.left + chip_pad * 0.75,
                                top: 0.0,
                                right: item.left + chip_pad * 0.75 + 16.0 * s,
                                bottom: h - 1.0,
                            };
                            self.dc_target.DrawText(
                                &glyph,
                                &self.font_glyph,
                                &gr,
                                brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                            let wide: Vec<u16> = label.encode_utf16().collect();
                            let tr = D2D_RECT_F {
                                left: item.left + chip_pad * 0.75 + 19.0 * s,
                                top: 0.0,
                                right: item.right - chip_pad * 0.75,
                                bottom: h - 1.0,
                            };
                            self.dc_target.DrawText(
                                &wide,
                                &self.font_medium,
                                &tr,
                                brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                        HitAction::Battery => {
                            let pct = self
                                .telemetry
                                .battery
                                .as_ref()
                                .map(|b| b.percent)
                                .unwrap_or(100);
                            let charging =
                                self.telemetry.battery.as_ref().is_some_and(|b| b.charging);
                            let glyph = [battery_glyph(pct, charging)];
                            let gr = D2D_RECT_F {
                                left: item.left + chip_pad * 0.75,
                                top: 0.0,
                                right: item.left + chip_pad * 0.75 + 16.0 * s,
                                bottom: h - 1.0,
                            };
                            self.dc_target.DrawText(
                                &glyph,
                                &self.font_glyph,
                                &gr,
                                brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                            let wide: Vec<u16> = label.encode_utf16().collect();
                            let tr = D2D_RECT_F {
                                left: item.left + chip_pad * 0.75 + 19.0 * s,
                                top: 0.0,
                                right: item.right - chip_pad * 0.75,
                                bottom: h - 1.0,
                            };
                            self.dc_target.DrawText(
                                &wide,
                                &self.font_medium,
                                &tr,
                                brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                        HitAction::Clock => {
                            let wide: Vec<u16> = label.encode_utf16().collect();
                            let tr = D2D_RECT_F {
                                left: item.left + chip_pad,
                                top: 0.0,
                                right: item.right - chip_pad,
                                bottom: h - 1.0,
                            };
                            self.dc_target.DrawText(
                                &wide,
                                &self.font_medium,
                                &tr,
                                brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                        HitAction::Widget(_) => {
                            let text_left = match item.icon {
                                Some(WidgetIcon::Vector(vector)) => {
                                    let icon_sz = 14.0 * s;
                                    let icon_x = item.left + chip_pad * 0.75 + 0.5 * s;
                                    let icon_y = ((h - 1.0) - icon_sz) * 0.5;
                                    let icon_rect = D2D_RECT_F {
                                        left: icon_x,
                                        top: icon_y,
                                        right: icon_x + icon_sz,
                                        bottom: icon_y + icon_sz,
                                    };
                                    topbar_icons::draw_vector_icon(
                                        &self.dc_target,
                                        &self.d2d_factory,
                                        self.stroke_style.as_ref(),
                                        vector,
                                        icon_rect,
                                        brush,
                                    );
                                    item.left + chip_pad * 0.75 + 19.0 * s
                                }
                                Some(WidgetIcon::Glyph(g)) => {
                                    let glyph = [g];
                                    let gr = D2D_RECT_F {
                                        left: item.left + chip_pad * 0.75,
                                        top: 0.0,
                                        right: item.left + chip_pad * 0.75 + 15.0 * s,
                                        bottom: h - 1.0,
                                    };
                                    self.dc_target.DrawText(
                                        &glyph,
                                        &self.font_glyph,
                                        &gr,
                                        brush,
                                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                        DWRITE_MEASURING_MODE_NATURAL,
                                    );
                                    item.left + chip_pad * 0.75 + 19.0 * s
                                }
                                None => item.left + chip_pad,
                            };
                            let text_right = if item.icon.is_some() {
                                item.right - chip_pad * 0.75
                            } else {
                                item.right - chip_pad
                            };
                            let wide: Vec<u16> = label.encode_utf16().collect();
                            let tr = D2D_RECT_F {
                                left: text_left,
                                top: 0.0,
                                right: text_right,
                                bottom: h - 1.0,
                            };
                            self.dc_target.DrawText(
                                &wide,
                                &self.font_medium,
                                &tr,
                                brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                        _ => {}
                    }
                }
                // Indicador visual de arraste (drag-and-drop de widgets / ícones do tray)
                if self.dragging {
                    let accent = rgba(0.937, 0.561, 0.071, 0.95); // Pulse orange
                    if let Ok(accent_brush) = self.dc_target.CreateSolidColorBrush(&accent, None) {
                        let gx = self.drag_x.clamp(2.0, w - 4.0);
                        self.dc_target.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: gx - 1.5 * s,
                                    top: 4.0 * s,
                                    right: gx + 1.5 * s,
                                    bottom: h - 5.0 * s,
                                },
                                radiusX: 1.5 * s,
                                radiusY: 1.5 * s,
                            },
                            &accent_brush,
                        );
                    }
                }
            }

            if let Err(err) = self.dc_target.EndDraw(None, None) {
                shell_log::error(
                    "topbar_render",
                    "EndDraw falhou na Barra Superior",
                    format!("{err}"),
                );
            }
            let _ = GdiFlush();

            let size = SIZE {
                cx: self.surface.width,
                cy: self.surface.height,
            };
            let pos = POINT {
                x: self.bar_rect.left,
                y: self.bar_rect.top,
            };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let ulw = windows::Win32::UI::WindowsAndMessaging::UpdateLayeredWindow(
                self.hwnd,
                None,
                Some(&pos),
                Some(&size),
                Some(self.surface.memdc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
            if let Err(err) = ulw {
                shell_log::error(
                    "topbar_render",
                    "UpdateLayeredWindow falhou na Barra Superior",
                    format!(
                        "{err} pos=({},{}) size={}x{}",
                        pos.x, pos.y, size.cx, size.cy
                    ),
                );
            } else if !self.first_render_logged {
                self.first_render_logged = true;
                shell_log::info(
                    "topbar_render",
                    format!(
                        "Primeiro frame da Barra Superior renderizado {}x{} scale={:.2} itens={}",
                        size.cx,
                        size.cy,
                        self.scale,
                        items.len()
                    ),
                );
            }
        }

        self.items = items;
    }
}
