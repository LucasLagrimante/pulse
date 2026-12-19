//! Detalhe de `topbar` — ver `topbar/mod.rs`.

use super::*;

impl TopBarState {
    pub(super) fn update_fonts(&mut self) {
        let s = self.scale;
        if let Ok((b, m, g)) = create_text_formats(&self.dwrite, s) {
            self.font_bold = b;
            self.font_medium = m;
            self.font_glyph = g;
        }
        let logo_px = (18.0 * s).round().clamp(16.0, 40.0) as u32;
        self.pulse_logo_light =
            d2d_bitmap_from_icon(&self.dc_target, &create_pulse_mark_icon(logo_px, false));
        self.pulse_logo_dark =
            d2d_bitmap_from_icon(&self.dc_target, &create_pulse_mark_icon(logo_px, true));
    }

    pub(super) fn sync_geometry(&mut self) {
        let (mon, _) = primary_monitor_info();
        let dpi = unsafe { GetDpiForWindow(self.hwnd) };
        let scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
        let w = (mon.right - mon.left).max(1);
        let h = (BASE_HEIGHT_DIP * scale).round().max(24.0) as i32;

        let scale_changed = (scale - self.scale).abs() > 0.01;
        let size_changed = w != self.surface.width || h != self.surface.height;
        self.scale = scale;
        self.monitor = mon;

        if size_changed {
            match DibSurface::new(w, h) {
                Ok(new_surface) => self.surface = new_surface,
                Err(err) => shell_log::error("topbar_surface", "Falha ao recriar DIB", &err),
            }
        }
        if scale_changed {
            self.update_fonts();
        }

        if let Some(ref space) = self.appbar_space {
            space.set_thickness(h);
        }

        self.bar_rect = RECT {
            left: mon.left,
            top: mon.top,
            right: mon.left + w,
            bottom: mon.top + h,
        };

        tray_proxy::bind_topbar(self.hwnd, self.bar_rect, WM_APP_TRAY_UPDATED);
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                self.bar_rect.left,
                self.bar_rect.top,
                w,
                h,
                SWP_NOACTIVATE,
            );
            let _ = ShowWindow(
                self.hwnd,
                if self.fullscreen {
                    SW_HIDE
                } else {
                    SW_SHOWNOACTIVATE
                },
            );
        }
    }

    pub(super) fn refresh_tray_views(&mut self) {
        self.tray_views = tray_proxy::visible_icons();
        self.tray_bitmaps.clear();
        for view in &self.tray_views {
            let bmp = view
                .image
                .as_ref()
                .and_then(|img| d2d_bitmap_from_icon(&self.dc_target, img));
            self.tray_bitmaps.push((view.id.clone(), bmp));
        }
    }

    pub(super) fn measure_text(&self, text: &str, fmt: &IDWriteTextFormat, max_w: f32) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let wide: Vec<u16> = text.encode_utf16().collect();
        let h = self.surface.height as f32;
        unsafe {
            let Ok(layout) = self.dwrite.CreateTextLayout(&wide, fmt, max_w, h) else {
                return (text.chars().count() as f32) * 7.0 * self.scale;
            };
            let mut metrics = DWRITE_TEXT_METRICS::default();
            let _ = layout.GetMetrics(&mut metrics);
            metrics.width.ceil()
        }
    }

    pub(super) fn refresh_clock(&mut self) {
        let (text, ms_to_next_minute) = format_clock_pt_br();
        let changed = text != self.clock_text;
        self.clock_text = text;
        unsafe {
            let _ = SetTimer(Some(self.hwnd), TIMER_CLOCK_ID, ms_to_next_minute, None);
        }
        if changed {
            self.build_layout_and_render();
        }
    }

    pub(super) fn refresh_foreground_app(&mut self) {
        let fg = unsafe { GetForegroundWindow() };
        if fg.is_invalid() || fg == self.hwnd {
            return;
        }
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(fg, Some(&mut pid));
        }
        // Mantém nome "Pulse" apenas se a janela principal do Pulse estiver em foco;
        // se for a própria Dock/TopBar/TrayProxy, mantém o app anterior ou Pulse.
        if pid == std::process::id() {
            let title = read_window_title(fg);
            if (title == "Pulse" || title.starts_with("Pulse —")) && self.active_app_name != "Pulse"
            {
                self.active_app_name = "Pulse".to_owned();
                self.build_layout_and_render();
            }
            return;
        }

        let name = resolve_active_app_name(fg, pid);
        if name != self.active_app_name {
            self.active_app_name = name;
            self.build_layout_and_render();
        }
    }
}
