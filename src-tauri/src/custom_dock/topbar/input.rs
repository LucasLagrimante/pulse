//! Detalhe de `topbar` — ver `topbar/mod.rs`.

use super::*;

impl TopBarState {
    pub(super) fn hit_at(&self, x: f32) -> Option<&HitItem> {
        self.items.iter().find(|it| x >= it.left && x < it.right)
    }

    pub(super) fn update_hover(&mut self, x: f32) {
        let hit = self.hit_at(x);
        let next_action = hit.map(|h| h.action.clone());
        let next_tip = hit.map(|h| h.tooltip.clone()).unwrap_or_default();

        if next_tip != self.last_tooltip {
            self.last_tooltip = next_tip.clone();
            self.set_tooltip_text(&next_tip);
        }

        if next_action != self.hovered {
            self.hovered = next_action;
            self.build_layout_and_render();
        }
    }

    pub(super) fn set_tooltip_text(&self, text: &str) {
        let Some(tt) = self.tooltip_hwnd else {
            return;
        };
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        wide.push(0);
        let mut ti = TTTOOLINFOW {
            cbSize: size_of::<TTTOOLINFOW>() as u32,
            hwnd: self.hwnd,
            uId: self.hwnd.0 as usize,
            lpszText: PWSTR(wide.as_mut_ptr()),
            ..Default::default()
        };
        unsafe {
            let _ = SendMessageW(
                tt,
                TTM_UPDATETIPTEXTW,
                Some(WPARAM(0)),
                Some(LPARAM((&mut ti as *mut TTTOOLINFOW) as isize)),
            );
        }
    }

    pub(super) fn clear_pending_widget_click(&mut self) {
        self.pending_widget_click = None;
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_WIDGET_CLICK_ID);
        }
    }

    /// Widgets de recurso abrem um painel no clique simples e o módulo
    /// Desempenho no duplo clique. O modo é estático porque
    /// `toggle_shell_popup_at` usa a própria string como chave.
    pub(super) fn resource_widget_mode(&self, x: f32) -> Option<(&'static str, i32, i32)> {
        let hit = self.hit_at(x)?;
        let mode = match &hit.action {
            HitAction::Widget(id) => match id.as_str() {
                "cpu" => "cpu",
                "ram" => "ram",
                "gpu" => "gpu",
                "network" => "network",
                _ => return None,
            },
            _ => return None,
        };
        let center_x = self.bar_rect.left + ((hit.left + hit.right) * 0.5).round() as i32;
        Some((mode, center_x, self.bar_rect.bottom))
    }

    pub(super) fn handle_left_click(&mut self, x: f32) {
        let Some(hit) = self.hit_at(x) else {
            return;
        };
        let action = hit.action.clone();
        let center_x = self.bar_rect.left + ((hit.left + hit.right) * 0.5).round() as i32;
        let bottom_y = self.bar_rect.bottom;

        match action {
            HitAction::PulseMenu => self.open_pulse_menu(),
            HitAction::ActiveApp => {
                // Foca ou traz o aplicativo ativo para a frente se minimizado.
            }
            HitAction::FilesButton => crate::custom_dock::open_standalone_files_window(),
            HitAction::TranscriptsButton => crate::custom_dock::toggle_shell_popup_at(
                "transcripts",
                center_x,
                bottom_y,
                self.monitor,
                self.scale,
            ),
            HitAction::Widget(id) => match id.as_str() {
                "cpu" | "ram" | "gpu" | "network" => crate::custom_dock::toggle_shell_popup_at(
                    match id.as_str() {
                        "cpu" => "cpu",
                        "ram" => "ram",
                        "gpu" => "gpu",
                        _ => "network",
                    },
                    center_x,
                    bottom_y,
                    self.monitor,
                    self.scale,
                ),
                "media" => crate::custom_dock::toggle_shell_popup_at(
                    "media",
                    center_x,
                    bottom_y,
                    self.monitor,
                    self.scale,
                ),
                "peripherals" => crate::custom_dock::toggle_shell_popup_at(
                    "peripherals",
                    center_x,
                    bottom_y,
                    self.monitor,
                    self.scale,
                ),
                "quotas" => crate::custom_dock::toggle_shell_popup_at(
                    "quotas",
                    center_x,
                    bottom_y,
                    self.monitor,
                    self.scale,
                ),
                "clock" => crate::custom_dock::toggle_shell_popup_at(
                    "clock",
                    center_x,
                    bottom_y,
                    self.monitor,
                    self.scale,
                ),
                _ => {}
            },
            HitAction::TrayIcon(icon_id) => {
                tray_proxy::click_icon_by_id(
                    &icon_id,
                    TrayClickButton::Left,
                    POINT {
                        x: center_x,
                        y: bottom_y,
                    },
                );
            }
            // Clique esquerdo no Volume abre o Painel de Áudio dedicado do Pulse.
            HitAction::Volume => crate::custom_dock::toggle_shell_popup_at(
                "audio",
                center_x,
                bottom_y,
                self.monitor,
                self.scale,
            ),
            HitAction::Battery => crate::custom_dock::toggle_shell_popup_at(
                "full",
                center_x,
                bottom_y,
                self.monitor,
                self.scale,
            ),
            HitAction::Keyboard => self.open_keyboard_menu(center_x),
            HitAction::Clock => crate::custom_dock::toggle_shell_popup_at(
                "clock",
                center_x,
                bottom_y,
                self.monitor,
                self.scale,
            ),
        }
    }

    pub(super) fn handle_right_click(&mut self, x: f32) {
        let Some(hit) = self.hit_at(x) else {
            self.open_bar_context_menu(self.bar_rect.left + x.round() as i32);
            return;
        };
        let center_x = self.bar_rect.left + ((hit.left + hit.right) * 0.5).round() as i32;
        let bottom_y = self.bar_rect.bottom;

        match &hit.action {
            HitAction::TrayIcon(icon_id) => {
                tray_proxy::click_icon_by_id(
                    icon_id,
                    TrayClickButton::Right,
                    POINT {
                        x: center_x,
                        y: bottom_y,
                    },
                );
            }
            // Botão direito no Volume alterna mudo rapidamente.
            HitAction::Volume => telemetry_feed::toggle_master_mute(),
            HitAction::Widget(id) if id == "network" => {
                self.open_network_context_menu(center_x);
            }
            HitAction::Widget(id) if id == "quotas" => {
                crate::custom_dock::open_main_module("Assinaturas")
            }
            HitAction::Widget(id) if id == "peripherals" => {
                crate::custom_dock::open_main_module("Recursos Beta")
            }
            HitAction::PulseMenu => self.open_pulse_menu(),
            HitAction::Keyboard => self.open_keyboard_menu(center_x),
            _ => self.open_bar_context_menu(center_x),
        }
    }

    pub(super) fn handle_double_click(&mut self, x: f32) {
        if self.resource_widget_mode(x).is_some() {
            self.clear_pending_widget_click();
            self.suppress_next_click = true;
            crate::custom_dock::hide_shell_popup();
            crate::custom_dock::open_main_module("Desempenho");
            return;
        }
        let Some(hit) = self.hit_at(x) else {
            return;
        };
        if let HitAction::TrayIcon(ref icon_id) = hit.action {
            let center_x = self.bar_rect.left + ((hit.left + hit.right) * 0.5).round() as i32;
            tray_proxy::click_icon_by_id(
                icon_id,
                TrayClickButton::Double,
                POINT {
                    x: center_x,
                    y: self.bar_rect.bottom,
                },
            );
        }
    }

    pub(super) fn start_drag_candidate(&mut self, x: f32) {
        // Um novo botão pressionado cancela o clique simples pendente: pode
        // ser o segundo toque de um duplo clique ou o início de um arraste.
        self.clear_pending_widget_click();
        let Some(hit) = self.hit_at(x) else {
            self.drag_source = None;
            self.dragging = false;
            return;
        };
        let draggable = matches!(
            hit.action,
            HitAction::Widget(_) | HitAction::Clock | HitAction::Volume | HitAction::TrayIcon(_)
        );
        if draggable {
            self.drag_source = Some((hit.action.clone(), x));
            self.dragging = false;
            self.drag_x = x;
            unsafe {
                let _ = SetCapture(self.hwnd);
            }
        } else {
            self.drag_source = None;
            self.dragging = false;
        }
    }

    pub(super) fn finish_drag_or_click(&mut self, x: f32) {
        let was_dragging = self.dragging;
        let source = self.drag_source.take();
        self.dragging = false;
        unsafe {
            let _ = ReleaseCapture();
        }

        if self.suppress_next_click {
            self.suppress_next_click = false;
            return;
        }

        if was_dragging {
            if let Some((src_action, _)) = source {
                self.commit_drag_drop(src_action, x);
            }
            self.build_layout_and_render();
            return;
        }

        // Adia só o clique dos widgets de recurso. O duplo clique chega antes
        // do timer e cancela a abertura do painel, sem piscar na tela.
        if let Some((mode, center_x, bottom_y)) = self.resource_widget_mode(x) {
            self.pending_widget_click = Some((mode.to_owned(), center_x, bottom_y));
            unsafe {
                let _ = SetTimer(
                    Some(self.hwnd),
                    TIMER_WIDGET_CLICK_ID,
                    WIDGET_CLICK_DELAY_MS,
                    None,
                );
            }
            return;
        }

        self.handle_left_click(x);
    }

    pub(super) fn commit_drag_drop(&mut self, src: HitAction, drop_x: f32) {
        match src {
            HitAction::TrayIcon(src_id) => {
                // Encontra o ícone da bandeja mais próximo do ponto de soltura.
                let target_id = self
                    .items
                    .iter()
                    .filter_map(|it| match &it.action {
                        HitAction::TrayIcon(id) => {
                            let mid = (it.left + it.right) * 0.5;
                            Some((id.clone(), (drop_x - mid).abs()))
                        }
                        _ => None,
                    })
                    .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
                    .map(|(id, _)| id);
                if let Some(target_id) = target_id {
                    if tray_proxy::reorder_icon(&src_id, &target_id) {
                        self.refresh_tray_views();
                    }
                }
            }
            HitAction::Widget(src_w) => {
                self.reorder_topbar_widget(&src_w, drop_x);
            }
            HitAction::Volume => {
                self.reorder_topbar_widget("volume", drop_x);
            }
            HitAction::Clock => {
                self.reorder_topbar_widget("clock", drop_x);
            }
            _ => {}
        }
    }

    pub(super) fn reorder_topbar_widget(&mut self, src_id: &str, drop_x: f32) {
        let target_id = self
            .items
            .iter()
            .filter_map(|it| {
                let id = match &it.action {
                    HitAction::Widget(w) => w.as_str(),
                    HitAction::Volume => "volume",
                    HitAction::Clock => "clock",
                    HitAction::TrayIcon(_) => "tray",
                    _ => return None,
                };
                let mid = (it.left + it.right) * 0.5;
                Some((id.to_owned(), (drop_x - mid).abs()))
            })
            .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(id, _)| id);

        let Some(target_id) = target_id else {
            return;
        };
        if target_id == src_id {
            return;
        }
        let mut next = self.config.top_bar_widgets.clone();
        let Some(from_idx) = next.iter().position(|w| w == src_id) else {
            return;
        };
        let Some(to_idx) = next.iter().position(|w| w == &target_id) else {
            return;
        };
        let moved = next.remove(from_idx);
        next.insert(to_idx, moved);

        if let Ok(updated) = crate::beta_features::save_top_bar_widgets(next) {
            self.config = updated.clone();
            crate::custom_dock::notify_config_changed(&updated);
        }
    }

    pub(super) fn handle_wheel(&self, screen_x: i32, delta_y: i16) {
        let local_x = (screen_x - self.bar_rect.left) as f32;
        if let Some(hit) = self.hit_at(local_x) {
            if hit.action == HitAction::Volume {
                let steps = delta_y as f32 / WHEEL_DELTA as f32;
                telemetry_feed::adjust_master_volume_step(0.02 * steps);
            }
        }
    }
}
