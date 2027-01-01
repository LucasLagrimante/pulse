//! Detalhe de `topbar` — ver `topbar/mod.rs`.

use super::*;

pub(super) unsafe extern "system" fn fg_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if id_object != OBJID_WINDOW.0 || id_child != CHILDID_SELF as i32 {
        return;
    }
    let raw = TOPBAR_HWND.load(Ordering::Relaxed);
    if raw == 0 {
        return;
    }
    if event == EVENT_OBJECT_SHOW {
        if !crate::custom_dock::windows::is_native_hidden() || hwnd.is_invalid() {
            return;
        }
        if !GetPropW(hwnd, PROXY_PROP).is_invalid() {
            return;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || pid == std::process::id() {
            return;
        }
        let mut buf = [0u16; 32];
        let len = GetClassNameW(hwnd, &mut buf).max(0) as usize;
        let class = String::from_utf16_lossy(&buf[..len]);
        if matches!(class.as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
            let _ = PostMessageW(
                Some(HWND(raw as *mut _)),
                WM_APP_ENFORCE_TASKBAR_HIDE,
                WPARAM(0),
                LPARAM(0),
            );
        }
        return;
    }
    let foreground = GetForegroundWindow();
    if !evento_muda_estado_da_barra(event, hwnd.0 as isize, foreground.0 as isize) {
        return;
    }
    let _ = PostMessageW(
        Some(HWND(raw as *mut _)),
        WM_APP_FOREGROUND_CHANGED,
        WPARAM(0),
        LPARAM(0),
    );
}

/// Decide se o evento recebido pelo hook pode mudar o que a Barra Superior mostra.
///
/// `EVENT_OBJECT_NAMECHANGE` de janela em segundo plano (aba de navegador, terminal,
/// título de janela qualquer) não altera o app ativo nem o teclado em foco, mas postava
/// `WM_APP_FOREGROUND_CHANGED` — e cada post roda `refresh_foreground_app` +
/// `refresh_keyboard` (`GetForegroundWindow`, `GetWindowThreadProcessId`,
/// `GetKeyboardLayoutList`, `GetKeyboardLayout`). Só o título da janela em foco importa.
fn evento_muda_estado_da_barra(event: u32, hwnd: isize, foreground: isize) -> bool {
    if event != EVENT_OBJECT_NAMECHANGE {
        return true;
    }
    foreground != 0 && hwnd == foreground
}

pub(super) unsafe extern "system" fn topbar_wndproc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut TopBarState;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    let state = &mut *ptr;

    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE),
        WM_LBUTTONDOWN => {
            let x = (lp.0 & 0xFFFF) as i16 as f32;
            state.start_drag_candidate(x);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lp.0 & 0xFFFF) as i16 as f32;
            if let Some((_, start_x)) = state.drag_source {
                if state.dragging || (x - start_x).abs() >= 6.0 * state.scale {
                    state.dragging = true;
                    state.drag_x = x;
                    state.build_layout_and_render();
                    return LRESULT(0);
                }
            }
            if !state.tracking_mouse {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                if TrackMouseEvent(&mut tme).is_ok() {
                    state.tracking_mouse = true;
                }
            }
            state.update_hover(x);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            state.tracking_mouse = false;
            if !state.dragging && state.hovered.take().is_some() {
                state.build_layout_and_render();
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            if state.dragging || state.drag_source.is_some() {
                state.dragging = false;
                state.drag_source = None;
                state.build_layout_and_render();
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (lp.0 & 0xFFFF) as i16 as f32;
            state.finish_drag_or_click(x);
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let x = (lp.0 & 0xFFFF) as i16 as f32;
            state.handle_right_click(x);
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            let x = (lp.0 & 0xFFFF) as i16 as f32;
            state.handle_double_click(x);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let x = (lp.0 & 0xFFFF) as i16 as i32;
            let delta = ((wp.0 >> 16) as u16) as i16;
            state.handle_wheel(x, delta);
            LRESULT(0)
        }
        WM_TIMER => {
            match wp.0 {
                TIMER_CLOCK_ID => state.refresh_clock(),
                TIMER_WIDGET_CLICK_ID => {
                    let _ = KillTimer(Some(hwnd), TIMER_WIDGET_CLICK_ID);
                    if let Some((mode, center_x, bottom_y)) = state.pending_widget_click.take() {
                        let mode = match mode.as_str() {
                            "cpu" => "cpu",
                            "ram" => "ram",
                            "gpu" => "gpu",
                            "network" => "network",
                            _ => return LRESULT(0),
                        };
                        crate::custom_dock::toggle_shell_popup_at(
                            mode,
                            center_x,
                            bottom_y,
                            state.monitor,
                            state.scale,
                        );
                    }
                }
                TIMER_RECONCILE_ID => {
                    state.refresh_foreground_app();
                    if state.refresh_keyboard() {
                        state.build_layout_and_render();
                    }
                    let on = crate::custom_dock::dock_window::is_foreground_fullscreen_on_primary(
                        state.hwnd,
                    );
                    if on != state.fullscreen {
                        state.fullscreen = on;
                        let _ =
                            ShowWindow(state.hwnd, if on { SW_HIDE } else { SW_SHOWNOACTIVATE });
                        if !on {
                            state.build_layout_and_render();
                        }
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_APP_ENFORCE_TASKBAR_HIDE => {
            if crate::custom_dock::windows::is_native_hidden() {
                watchdog::enforce_native_taskbar_hidden();
            }
            LRESULT(0)
        }
        WM_APP_APPLY_CONFIG => {
            if let Ok(cfg) = config_slot().lock() {
                state.config = cfg.clone();
            }
            state.build_layout_and_render();
            LRESULT(0)
        }
        WM_APP_TRAY_UPDATED => {
            state.refresh_tray_views();
            state.build_layout_and_render();
            LRESULT(0)
        }
        WM_APP_TELEMETRY_UPDATED => {
            state.telemetry = telemetry_feed::latest_snapshot();
            state.build_layout_and_render();
            LRESULT(0)
        }
        WM_APP_FOREGROUND_CHANGED => {
            state.refresh_foreground_app();
            if state.refresh_keyboard() {
                state.build_layout_and_render();
            }
            LRESULT(0)
        }
        WM_TIMECHANGE | WM_POWERBROADCAST => {
            state.refresh_clock();
            LRESULT(0)
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => {
            let _ = ReplyMessage(LRESULT(0));
            state.sync_geometry();
            state.build_layout_and_render();
            LRESULT(0)
        }
        WM_APP_SHUTDOWN => {
            if let Some(space) = state.appbar_space.take() {
                space.close();
            }
            PostQuitMessage(0);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn namechange_de_janela_de_fundo_nao_posta_foreground_changed() {
        assert!(!evento_muda_estado_da_barra(
            EVENT_OBJECT_NAMECHANGE,
            0x100,
            0x200
        ));
        assert!(evento_muda_estado_da_barra(
            EVENT_OBJECT_NAMECHANGE,
            0x200,
            0x200
        ));
    }

    #[test]
    fn foreground_e_show_continuam_postando() {
        assert!(evento_muda_estado_da_barra(
            EVENT_SYSTEM_FOREGROUND,
            0x100,
            0x200
        ));
        assert!(evento_muda_estado_da_barra(EVENT_OBJECT_SHOW, 0x100, 0x200));
        // Sem janela em foco (0) `NAMECHANGE` não tem alvo: não posta.
        assert!(!evento_muda_estado_da_barra(
            EVENT_OBJECT_NAMECHANGE,
            0x100,
            0
        ));
    }

    /// O hook da Barra recebe `NAMECHANGE` de toda janela do sistema; o braço tem que
    /// filtrar antes de postar (`WM_APP_FOREGROUND_CHANGED` roda
    /// `refresh_foreground_app` + `refresh_keyboard` inteiros a cada post).
    fn bloco_do_hook(fonte: &str) -> &str {
        let ini = fonte
            .find("fn fg_event_proc")
            .expect("fg_event_proc sumiu do fonte");
        let resto = &fonte[ini..];
        // O bloco acaba no próximo item: a definição da regra vem logo depois e
        // `fn evento_muda_estado_da_barra(` casaria a chamada que se quer achar.
        let fim = resto
            .find("\nfn ")
            .into_iter()
            .chain(resto.find("\npub(super) "))
            .chain(resto.find("\n/// "))
            .min()
            .unwrap_or(resto.len());
        &resto[..fim]
    }

    fn hook_posta_sem_filtrar_namechange(fonte: &str) -> bool {
        let bloco = bloco_do_hook(fonte);
        bloco.contains("WM_APP_FOREGROUND_CHANGED")
            && !bloco.contains("evento_muda_estado_da_barra(event,")
    }

    #[test]
    fn hook_filtra_namechange_antes_de_postar() {
        let fonte = include_str!("events.rs");
        assert!(
            !hook_posta_sem_filtrar_namechange(fonte),
            "hook da Barra voltou a postar WM_APP_FOREGROUND_CHANGED para NAMECHANGE de janela de fundo"
        );
        assert!(fonte.contains("evento_muda_estado_da_barra(event, hwnd.0 as isize"));
    }

    #[test]
    fn invariante_do_hook_pega_a_forma_antiga() {
        let antigo = "unsafe extern \"system\" fn fg_event_proc(...) {\n    let _ = PostMessageW(\n        Some(HWND(raw as *mut _)),\n        WM_APP_FOREGROUND_CHANGED,\n        WPARAM(0),\n        LPARAM(0),\n    );\n}\n\npub(super) unsafe extern \"system\" fn topbar_wndproc(\n";
        assert!(hook_posta_sem_filtrar_namechange(antigo));
    }
}
