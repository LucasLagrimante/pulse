//! Detalhe de `topbar` — ver `topbar/mod.rs`.

use super::*;

impl TopBarState {
    pub(super) fn open_bar_context_menu(&mut self, screen_x: i32) {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };
            let _ = AppendMenuW(menu, MF_STRING, MENU_OPEN_PULSE as usize, w!("Abrir Pulse"));
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                MENU_OPEN_FILES as usize,
                w!("Abrir Arquivos (Explorer)"),
            );
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                MENU_OPEN_RUNNER as usize,
                w!("Abrir Pulse Runner"),
            );
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                MENU_OPEN_BETA as usize,
                w!("Personalizar Barra Superior e Dock…"),
            );
            let auto_flags = if self.config.dock_auto_hide {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            };
            let _ = AppendMenuW(
                menu,
                auto_flags,
                MENU_TOGGLE_AUTOHIDE as usize,
                w!("Auto-ocultar Dock inferior"),
            );
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                MENU_RESTORE_TASKBAR as usize,
                w!("Restaurar barra do Windows e desligar Pulse Shell"),
            );
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                MENU_EXIT_PULSE as usize,
                w!("Sair do Pulse"),
            );

            let _ = SetForegroundWindow(self.hwnd);
            let cmd = TrackPopupMenu(
                menu,
                TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD,
                screen_x,
                self.bar_rect.bottom,
                Some(0),
                self.hwnd,
                None,
            );
            let _ = DestroyMenu(menu);

            match cmd.0 as u32 {
                MENU_OPEN_PULSE => crate::custom_dock::open_main_window(),
                MENU_OPEN_FILES => crate::custom_dock::open_standalone_files_window(),
                MENU_OPEN_RUNNER => crate::custom_dock::open_launcher_from_shell(),
                MENU_OPEN_BETA => crate::custom_dock::open_beta_settings_in_main(),
                MENU_TOGGLE_AUTOHIDE => {
                    if let Ok(updated) = crate::beta_features::toggle_dock_auto_hide() {
                        self.config = updated.clone();
                        crate::custom_dock::notify_config_changed(&updated);
                        std::thread::spawn(move || {
                            let _ = crate::custom_dock::apply_config(&updated);
                        });
                    }
                }
                MENU_RESTORE_TASKBAR => crate::custom_dock::trigger_emergency_restore_from_shell(),
                MENU_EXIT_PULSE => crate::custom_dock::exit_pulse_from_shell(),
                _ => {}
            }
        }
    }

    pub(super) fn open_pulse_menu(&self) {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };
            let _ = AppendMenuW(menu, MF_STRING, MENU_OPEN_PULSE as usize, w!("Abrir Pulse"));
            let _ = AppendMenuW(menu, MF_STRING, MENU_OPEN_PERF as usize, w!("Desempenho"));
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                MENU_OPEN_FILES as usize,
                w!("Arquivos (Explorer)"),
            );
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                MENU_OPEN_STORAGE as usize,
                w!("Armazenamento"),
            );
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                MENU_OPEN_QUOTAS as usize,
                w!("Assinaturas de IA"),
            );
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                MENU_OPEN_BETA as usize,
                w!("Recursos Beta"),
            );
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(menu, MF_STRING, MENU_LOCK as usize, w!("Bloquear tela"));
            let _ = AppendMenuW(menu, MF_STRING, MENU_SLEEP as usize, w!("Suspender"));
            let _ = AppendMenuW(menu, MF_STRING, MENU_RESTART as usize, w!("Reiniciar…"));
            let _ = AppendMenuW(menu, MF_STRING, MENU_SHUTDOWN as usize, w!("Desligar…"));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                MENU_RESTORE_TASKBAR as usize,
                w!("Restaurar barra do Windows e desligar Pulse Shell"),
            );
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                MENU_EXIT_PULSE as usize,
                w!("Sair do Pulse"),
            );

            let _ = SetForegroundWindow(self.hwnd);
            let cmd = TrackPopupMenu(
                menu,
                TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD,
                self.bar_rect.left + (8.0 * self.scale).round() as i32,
                self.bar_rect.bottom,
                Some(0),
                self.hwnd,
                None,
            );
            let _ = DestroyMenu(menu);

            match cmd.0 as u32 {
                MENU_OPEN_PULSE => crate::custom_dock::open_main_window(),
                MENU_OPEN_PERF => crate::custom_dock::open_main_module("Desempenho"),
                MENU_OPEN_FILES => crate::custom_dock::open_standalone_files_window(),
                MENU_OPEN_STORAGE => crate::custom_dock::open_main_module("Armazenamento"),
                MENU_OPEN_QUOTAS => crate::custom_dock::open_main_module("Assinaturas"),
                MENU_OPEN_BETA => crate::custom_dock::open_beta_settings_in_main(),
                MENU_LOCK => power::lock_workstation(),
                MENU_SLEEP => power::sleep_system(),
                MENU_RESTART => power::restart_with_confirm(self.hwnd),
                MENU_SHUTDOWN => power::shutdown_with_confirm(self.hwnd),
                MENU_RESTORE_TASKBAR => crate::custom_dock::trigger_emergency_restore_from_shell(),
                MENU_EXIT_PULSE => crate::custom_dock::exit_pulse_from_shell(),
                _ => {}
            }
        }
    }

    pub(super) fn open_network_context_menu(&self, screen_x: i32) {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                MENU_NET_PANEL as usize,
                w!("Abrir painel de rede e Wi-Fi"),
            );
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                MENU_NET_WIFI as usize,
                w!("Configurações de Wi-Fi"),
            );
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                MENU_NET_ETHERNET as usize,
                w!("Configurações de rede cabeada (Ethernet)"),
            );
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                MENU_NET_ADAPTER as usize,
                w!("Opções avançadas do adaptador (ncpa.cpl)"),
            );
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                MENU_NET_STATUS as usize,
                w!("Configurações de rede do Windows"),
            );
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                MENU_OPEN_PERF as usize,
                w!("Abrir Desempenho no Pulse"),
            );

            let _ = SetForegroundWindow(self.hwnd);
            let cmd = TrackPopupMenu(
                menu,
                TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD,
                screen_x,
                self.bar_rect.bottom,
                Some(0),
                self.hwnd,
                None,
            );
            let _ = DestroyMenu(menu);

            match cmd.0 as u32 {
                MENU_NET_PANEL => crate::custom_dock::toggle_shell_popup_at(
                    "network",
                    screen_x,
                    self.bar_rect.bottom,
                    self.monitor,
                    self.scale,
                ),
                MENU_NET_WIFI => {
                    let _ =
                        crate::custom_dock::windows_network::open_network_settings(Some("wifi"));
                }
                MENU_NET_ETHERNET => {
                    let _ = crate::custom_dock::windows_network::open_network_settings(Some(
                        "ethernet",
                    ));
                }
                MENU_NET_ADAPTER => {
                    let _ =
                        crate::custom_dock::windows_network::open_network_settings(Some("adapter"));
                }
                MENU_NET_STATUS => {
                    let _ =
                        crate::custom_dock::windows_network::open_network_settings(Some("status"));
                }
                MENU_OPEN_PERF => crate::custom_dock::open_main_module("Desempenho"),
                _ => {}
            }
        }
    }
}
