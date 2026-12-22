//! Detalhe de `topbar` — ver `topbar/mod.rs`.

use super::*;
use windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush;

/// Brushes por frame da Barra Superior (criados juntos em `create_bar_brushes`).
struct BarBrushes {
    bg: ID2D1SolidColorBrush,
    line: ID2D1SolidColorBrush,
    hover: ID2D1SolidColorBrush,
    chip: ID2D1SolidColorBrush,
    fg: ID2D1SolidColorBrush,
    muted: ID2D1SolidColorBrush,
    warn_bg: ID2D1SolidColorBrush,
    warn_fg: ID2D1SolidColorBrush,
    crit_bg: ID2D1SolidColorBrush,
    crit_fg: ID2D1SolidColorBrush,
}

impl TopBarState {
    pub(super) fn build_layout_and_render(&mut self) {
        if self.fullscreen {
            return;
        }
        let keyboard_label = self.keyboard.label();
        let keyboard_tooltip = self.keyboard.tooltip();
        let layout = {
            let input = bar_layout::BarLayoutInput {
                width: self.surface.width as f32,
                scale: self.scale,
                bar_rect: self.bar_rect,
                active_app_name: &self.active_app_name,
                clock_text: &self.clock_text,
                widgets: &self.config.top_bar_widgets,
                peripheral_battery: self.config.peripheral_battery,
                keyboard: keyboard_label
                    .as_deref()
                    .map(|label| (label, keyboard_tooltip.as_str())),
                tray_views: &self.tray_views,
                telemetry: &self.telemetry,
            };
            let measure = |text: &str, font: bar_layout::BarFont, max_w: f32| {
                let fmt = match font {
                    bar_layout::BarFont::Bold => &self.font_bold,
                    bar_layout::BarFont::Medium => &self.font_medium,
                };
                self.measure_text(text, fmt, max_w)
            };
            bar_layout::compute_bar_layout(&input, &measure)
        };
        tray_proxy::update_icon_rects(layout.tray_screen_rects);
        if self.paint_bar(&layout.items, &layout.right_draw_items, &layout.app_text) {
            self.items = layout.items;
        }
    }

    /// Pinta o frame inteiro a partir do layout já calculado. Devolve `false`
    /// quando `BindDC` falha (o `items` anterior é preservado).
    fn paint_bar(
        &mut self,
        items: &[HitItem],
        right_draw_items: &[(usize, String)],
        app_text: &str,
    ) -> bool {
        let s = self.scale;
        let w = self.surface.width as f32;
        let h = self.surface.height as f32;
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
                return false;
            }
            self.dc_target.BeginDraw();
            self.dc_target.Clear(Some(&rgba(0.0, 0.0, 0.0, 0.0)));
        }
        let dark = self.config.dock_theme == "dark";
        unsafe {
            if let Some(brushes) = self.create_bar_brushes(dark) {
                self.paint_chrome(items, &brushes, w, h, s);
                self.paint_left_items(items, app_text, &brushes, dark, s, h);
                self.paint_right_items(items, right_draw_items, &brushes, s, h);
                self.paint_drag_indicator(w, h, s);
            }
        }
        self.finish_bar_frame(items.len());
        true
    }

    unsafe fn create_bar_brushes(&self, dark: bool) -> Option<BarBrushes> {
        let (bg, hairline, hover_fill, chip_fill, text_primary, text_muted) = if dark {
            (
                rgba(0.10, 0.12, 0.15, 0.90),
                rgba(1.0, 1.0, 1.0, 0.10),
                rgba(1.0, 1.0, 1.0, 0.11),
                rgba(1.0, 1.0, 1.0, 0.06),
                rgba(0.94, 0.96, 0.99, 0.96),
                rgba(0.76, 0.82, 0.89, 0.78),
            )
        } else {
            (
                rgba(0.95, 0.965, 0.985, 0.90),
                rgba(0.16, 0.23, 0.31, 0.14),
                rgba(0.10, 0.16, 0.24, 0.08),
                rgba(0.10, 0.16, 0.24, 0.05),
                rgba(0.11, 0.16, 0.22, 0.94),
                rgba(0.28, 0.36, 0.45, 0.80),
            )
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
        Some(BarBrushes {
            bg: self.dc_target.CreateSolidColorBrush(&bg, None).ok()?,
            line: self.dc_target.CreateSolidColorBrush(&hairline, None).ok()?,
            hover: self
                .dc_target
                .CreateSolidColorBrush(&hover_fill, None)
                .ok()?,
            chip: self
                .dc_target
                .CreateSolidColorBrush(&chip_fill, None)
                .ok()?,
            fg: self
                .dc_target
                .CreateSolidColorBrush(&text_primary, None)
                .ok()?,
            muted: self
                .dc_target
                .CreateSolidColorBrush(&text_muted, None)
                .ok()?,
            warn_bg: self.dc_target.CreateSolidColorBrush(&warn_bg, None).ok()?,
            warn_fg: self.dc_target.CreateSolidColorBrush(&warn_fg, None).ok()?,
            crit_bg: self.dc_target.CreateSolidColorBrush(&crit_bg, None).ok()?,
            crit_fg: self.dc_target.CreateSolidColorBrush(&crit_fg, None).ok()?,
        })
    }

    unsafe fn paint_chrome(&self, items: &[HitItem], brushes: &BarBrushes, w: f32, h: f32, s: f32) {
        // Fundo da barra superior + divisor sutil inferior de 1px
        self.dc_target.FillRectangle(
            &D2D_RECT_F {
                left: 0.0,
                top: 0.0,
                right: w,
                bottom: h - 1.0,
            },
            &brushes.bg,
        );
        self.dc_target.FillRectangle(
            &D2D_RECT_F {
                left: 0.0,
                top: h - 1.0,
                right: w,
                bottom: h,
            },
            &brushes.line,
        );

        // Fundo de hover / chip de widget / alertas
        for item in items {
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
                self.dc_target.FillRoundedRectangle(&pill, &brushes.crit_bg);
            } else if item.alert == 1 {
                self.dc_target.FillRoundedRectangle(&pill, &brushes.warn_bg);
            } else if is_hovered {
                self.dc_target.FillRoundedRectangle(&pill, &brushes.hover);
            } else if matches!(item.action, HitAction::Widget(_)) {
                self.dc_target.FillRoundedRectangle(&pill, &brushes.chip);
            }
        }
    }

    unsafe fn paint_left_items(
        &self,
        items: &[HitItem],
        app_text: &str,
        brushes: &BarBrushes,
        dark: bool,
        s: f32,
        h: f32,
    ) {
        let chip_pad = 8.0 * s;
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
                &brushes.fg,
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
                &brushes.muted,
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
                &brushes.fg,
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
                &brushes.muted,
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
                &brushes.fg,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    unsafe fn paint_right_items(
        &self,
        items: &[HitItem],
        right_draw_items: &[(usize, String)],
        brushes: &BarBrushes,
        s: f32,
        h: f32,
    ) {
        // 5. Itens da direita
        for (item_idx, label) in right_draw_items {
            let Some(item) = items.get(*item_idx) else {
                continue;
            };
            let brush = match item.alert {
                2 => &brushes.crit_fg,
                1 => &brushes.warn_fg,
                _ => &brushes.fg,
            };
            self.paint_right_item(item, label, brush, s, h);
        }
    }

    unsafe fn paint_right_item(
        &self,
        item: &HitItem,
        label: &str,
        brush: &ID2D1SolidColorBrush,
        s: f32,
        h: f32,
    ) {
        let chip_pad = 8.0 * s;
        match &item.action {
            HitAction::TrayIcon(ref id) => {
                if let Some((_, Some(bmp))) = self.tray_bitmaps.iter().find(|(k, _)| k == id) {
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
                let charging = self.telemetry.battery.as_ref().is_some_and(|b| b.charging);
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
            HitAction::Clock | HitAction::Keyboard => {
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
                self.paint_widget_item(item, label, brush, s, h);
            }
            _ => {}
        }
    }

    unsafe fn paint_widget_item(
        &self,
        item: &HitItem,
        label: &str,
        brush: &ID2D1SolidColorBrush,
        s: f32,
        h: f32,
    ) {
        let chip_pad = 8.0 * s;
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

    unsafe fn paint_drag_indicator(&self, w: f32, h: f32, s: f32) {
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

    fn finish_bar_frame(&mut self, item_count: usize) {
        unsafe {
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
                        size.cx, size.cy, self.scale, item_count
                    ),
                );
            }
        }
    }
}
