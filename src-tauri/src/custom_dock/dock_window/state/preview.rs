//! Estado do painel de prévia da Dock (hover, captura de mouse e clique) — ver `mod.rs`.

use super::*;

impl DockState {
    /// Janelas visíveis no painel de hover (0 = painel fechado).
    pub(in crate::custom_dock::dock_window) fn preview_row_count(&self) -> usize {
        self.preview_key
            .as_deref()
            .and_then(|key| self.items.iter().find(|it| it.key == key))
            .map(|item| item.windows.len().min(PREVIEW_MAX_ROWS))
            .unwrap_or(0)
    }

    /// Fecha o painel sem mexer na janela (quem chama decide se reposiciona).
    pub(in crate::custom_dock::dock_window) fn close_preview(&mut self) {
        self.release_preview_capture();
        self.preview_key = None;
        DOCK_PREVIEW_OPEN.store(false, Ordering::Relaxed);
        self.preview_hover = None;
        self.preview_rows.clear();
        self.preview_rect = D2D_RECT_F::default();
    }

    pub(in crate::custom_dock::dock_window) fn cancel_preview_timer(&mut self) {
        self.preview_pending = None;
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_PREVIEW_ID);
        }
    }

    /// Decide se o painel deve abrir para o ícone sob o cursor (com espera).
    pub(in crate::custom_dock::dock_window) fn update_preview_intent(&mut self, x: f32, y: f32) {
        if self.preview_key.is_some() || self.config.dock_separate_windows {
            return;
        }
        let key = self
            .item_index_at(x, y)
            .and_then(|idx| self.items.get(idx))
            .filter(|item| item.windows.len() > 1 && !item.split)
            .map(|item| item.key.clone());
        if key == self.preview_pending {
            // Mesma intenção: rearma o timer (um KillTimer perdido deixava a
            // prévia sem abrir para sempre).
            if key.is_some() {
                unsafe {
                    let _ = SetTimer(Some(self.hwnd), TIMER_PREVIEW_ID, TIMER_PREVIEW_MS, None);
                }
            }
            return;
        }
        self.preview_at = key.as_ref().map(|_| (x, y));
        self.preview_pending = key;
        // A Dock que acabou de reaparecer não é superfície livre: o cursor chegou
        // pela borda e pode estar só "atravessando". A primeira prévia espera mais.
        let just_revealed = self.revealed_at.is_some_and(|at| {
            at.elapsed() < Duration::from_millis(PREVIEW_AFTER_REVEAL_DELAY_MS.into())
        });
        let delay = if self.preview_pending.is_some() {
            if just_revealed {
                PREVIEW_AFTER_REVEAL_DELAY_MS
            } else {
                TIMER_PREVIEW_MS
            }
        } else {
            TIMER_PREVIEW_MS
        };
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_PREVIEW_ID);
            if self.preview_pending.is_some() {
                let _ = SetTimer(Some(self.hwnd), TIMER_PREVIEW_ID, delay, None);
            }
        }
    }

    /// Abre o painel se o cursor ainda estiver no ícone que pediu a espera.
    pub(in crate::custom_dock::dock_window) fn show_preview(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_PREVIEW_ID);
        }
        let Some(key) = self.preview_pending.take() else {
            return;
        };
        if self.hidden_by_autohide {
            return;
        }
        if let Some(at) = self.revealed_at {
            if at.elapsed() < Duration::from_millis(PREVIEW_AFTER_REVEAL_DELAY_MS.into()) {
                // Chegou cedo demais: reagenda em vez de abrir em cima do gesto
                // que só encostou na borda.
                self.preview_pending = Some(key);
                unsafe {
                    let _ = SetTimer(Some(self.hwnd), TIMER_PREVIEW_ID, TIMER_PREVIEW_MS, None);
                }
                return;
            }
            self.revealed_at = None;
        }
        let Some((x, y)) = self.preview_at.or_else(|| self.cursor_window_point()) else {
            return;
        };
        let still_there = self
            .item_index_at(x, y)
            .and_then(|idx| self.items.get(idx))
            .is_some_and(|item| item.key == key && item.windows.len() > 1);
        if !still_there {
            return;
        }
        self.preview_key = Some(key);
        DOCK_PREVIEW_OPEN.store(true, Ordering::Relaxed);
        self.preview_hover = None;
        // O overlay do assistente NÃO é escondido aqui: com o painel aberto
        // `occupied_rect()` devolve o topo da zona dele, então `overlay::show`
        // sobe acima das linhas (e volta para perto da pílula quando fecha).
        // Esconder deixava a janela sem caminho de volta (o laço de manutenção só
        // ticka o overlay visível) e apagava a pílula mesmo sem sobreposição.
        self.reposition_window();
        self.render();
        // Redimensionar/posicionar a layered window cancela o TME_LEAVE; reassina
        // para não perder o aviso de saída por causa do primeiro frame do painel.
        self.rearm_mouse_tracking();
        // Captura já na abertura: sem ela o mouse "some" ao subir para o painel
        // (a área acima da pílula não entra no hit-test da layered window).
        self.preview_capture(true);
    }

    /// Mantém o painel enquanto o cursor estiver nele ou no próprio ícone.
    /// Devolve `true` quando o movimento foi consumido pelo painel.
    pub(in crate::custom_dock::dock_window) fn update_preview_hover(
        &mut self,
        x: f32,
        y: f32,
    ) -> bool {
        if self.preview_key.is_none() {
            return false;
        }
        // Com a captura do mouse, as coordenadas da mensagem podem chegar de outro
        // espaço: usa a posição física para decidir o que está sob o cursor.
        let (x, y) = self.cursor_window_point().unwrap_or((x, y));
        self.preview_capture(true);
        let r = self.preview_rect;
        let inside_panel = r.right > r.left
            && x >= r.left - 4.0 * self.scale
            && x <= r.right + 4.0 * self.scale
            && y >= r.top - 4.0 * self.scale
            && y <= r.bottom + 4.0 * self.scale;
        // A faixa entre o painel e o ícone (a folga de ancoragem) também conta:
        // sem isso, subir o cursor para o painel atravessava um vão e fechava tudo.
        let item = self
            .preview_key
            .as_deref()
            .and_then(|key| self.items.iter().find(|it| it.key == key));
        let in_gap = item.is_some_and(|it| {
            y > r.bottom - 1.0 && y <= it.rect.top && x >= it.hit_left && x < it.hit_right
        });
        if inside_panel || in_gap {
            let row = self.preview_rows.iter().position(|(rect, _)| {
                x >= rect.left && x <= rect.right && y >= rect.top && y <= rect.bottom
            });
            if row != self.preview_hover {
                self.preview_hover = row;
                self.render();
            }
            return true;
        }
        let over_icon = item.is_some_and(|it| {
            x >= it.hit_left && x < it.hit_right && y >= it.rect.top && y <= it.rect.bottom
        });
        if over_icon {
            if self.preview_hover.is_some() {
                self.preview_hover = None;
                self.render();
            }
            return true;
        }
        self.close_preview();
        self.reposition_window();
        self.render();
        false
    }

    /// Liga/desliga a captura do mouse do painel de janelas.
    fn preview_capture(&mut self, on: bool) {
        if on == self.preview_captured {
            return;
        }
        self.preview_captured = on;
        unsafe {
            if on {
                let _ = SetCapture(self.hwnd);
            } else if GetCapture() == self.hwnd {
                let _ = ReleaseCapture();
            }
        }
    }

    /// Solta a captura (fechamento da prévia ou perda de captura).
    pub(super) fn release_preview_capture(&mut self) {
        if self.preview_captured {
            self.preview_captured = false;
            unsafe {
                if GetCapture() == self.hwnd {
                    let _ = ReleaseCapture();
                }
            }
        }
    }

    /// Clique no painel: foca a janela escolhida. `true` consome o clique.
    pub(in crate::custom_dock::dock_window) fn click_preview(&mut self, x: f32, y: f32) -> bool {
        if self.preview_key.is_none() {
            return false;
        }
        let r = self.preview_rect;
        let inside_panel =
            r.right > r.left && x >= r.left && x <= r.right && y >= r.top && y <= r.bottom;
        if !inside_panel {
            return false;
        }
        let target = self
            .preview_rows
            .iter()
            .find(|(rect, _)| {
                x >= rect.left && x <= rect.right && y >= rect.top && y <= rect.bottom
            })
            .map(|(_, hwnd)| *hwnd)
            // Clique no respiro entre as linhas: usa a linha mais próxima em vez de
            // fechar o painel sem fazer nada.
            .or_else(|| {
                self.preview_rows
                    .iter()
                    .min_by(|a, b| {
                        let da = (a.0.top + a.0.bottom) / 2.0 - y;
                        let db = (b.0.top + b.0.bottom) / 2.0 - y;
                        da.abs().total_cmp(&db.abs())
                    })
                    .map(|(_, hwnd)| *hwnd)
            });
        // Fecha o painel antes de focar: o foco troca o foreground e dispara
        // WM_MOUSELEAVE/WM_ACTIVATE; mexer no layout depois disso re-entrava e
        // travava a thread da Dock.
        self.close_preview();
        self.reposition_window();
        self.render();
        if let Some(hwnd) = target {
            shell_log::info(
                "dock_preview",
                format!("clique na janela alvo 0x{:x}", hwnd.0 as isize),
            );
            focus_window_async(hwnd);
        }
        true
    }

    /// Decisão do `WM_MOUSELEAVE` a partir da posição real do cursor.
    pub(in crate::custom_dock::dock_window) fn leave_action(&self) -> LeaveAction {
        let Some((x, y)) = self.cursor_window_point() else {
            return LeaveAction::Close;
        };
        leave_action(
            self.preview_key.is_some(),
            point_over_painted_part(x, y, self.pill_rect, self.preview_rect),
            point_in_visible_part(x, y, self.pill_rect, self.preview_rect),
        )
    }

    /// Fecha a prévia quando o cursor já não está na parte visível da Dock.
    ///
    /// Saída pelo vão transparente **não** gera outro `WM_MOUSELEAVE` (o tracking
    /// é deixado desligado de propósito, ver `LeaveAction::SwallowGap`), então o
    /// tick é quem percebe que o cursor foi embora. Sem isso a prévia ficaria
    /// aberta para sempre — e o auto-hide, que não roda com prévia aberta, junto.
    pub(super) fn close_preview_left_by_cursor(&mut self, cursor: POINT) {
        if self.preview_key.is_none()
            || self.menu_open
            || self.drag_source.is_some()
            || self.widget_drag.is_some()
            || self.preview_rect.right <= self.preview_rect.left
        {
            return;
        }
        let inside = point_in_visible_part(
            (cursor.x - self.win_x) as f32,
            (cursor.y - self.win_y) as f32,
            self.pill_rect,
            self.preview_rect,
        );
        if inside {
            return;
        }
        self.cancel_preview_timer();
        self.close_preview();
        self.reposition_window();
        self.mouse_x_target = None;
        self.hovered_index = None;
        self.hover_target = 0.0;
        self.start_animation();
    }

    /// Reassina o aviso de saída (mover/redimensionar a layered window cancela o TME_LEAVE).
    pub(in crate::custom_dock::dock_window) fn rearm_mouse_tracking(&mut self) {
        let mut tme = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: self.hwnd,
            dwHoverTime: 0,
        };
        if unsafe { TrackMouseEvent(&mut tme) }.is_ok() {
            self.tracking_mouse = true;
        }
    }

    fn cursor_window_point(&self) -> Option<(f32, f32)> {
        let mut pt = POINT::default();
        unsafe { GetCursorPos(&mut pt).ok()? };
        Some(((pt.x - self.win_x) as f32, (pt.y - self.win_y) as f32))
    }

    pub(super) fn has_separator(&self) -> bool {
        let pinned_count = self.items.iter().filter(|i| i.pinned).count();
        pinned_count > 0 && pinned_count < self.items.len()
    }
}
