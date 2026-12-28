pub mod ai_disk_advisor;
pub mod ai_services_advisor;
pub mod app_icons;
pub mod app_updates;
pub mod assistant;
pub mod audio;
pub mod beta_features;
pub mod cleanup_os;
pub mod custom_dock;
pub mod debug;
pub mod dev_ports;
pub mod disk_analyzer;
pub mod disk_cleanup;
pub mod domain;
pub mod explorer_network;
pub mod file_explorer;
pub mod file_explorer_drag;
pub mod github_activity;
pub mod hardware_telemetry;
pub mod launch_env;
pub mod launcher;
pub mod network_security;
pub mod performance;
pub mod performance_devices;
pub mod peripheral_battery;
pub mod platform_info;
mod plural;
pub mod privileges;
pub mod process;
pub mod process_identity;
pub mod process_usage;
pub mod quota_history;
pub mod recent_files;
pub mod resource_usage;
pub mod security_audit;
pub mod self_memory;
pub mod self_update;
pub mod services;
#[cfg(windows)]
pub mod shell_launch;
pub mod single_instance;
pub mod splash;
pub mod startup;
pub mod startup_inventory;
pub mod storage;
pub mod subscription_usage;
pub mod system_overview;
pub mod tray;
pub mod uninstall;
pub mod webview_memory;
pub mod window_shape;
pub mod window_switcher;

use tauri::{Emitter, Manager};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Decide a splash ANTES de criar janelas: o frontend pode chamar
    // `frontend_ready` antes do `setup` terminar (ver `splash::expect`).
    #[cfg(desktop)]
    if !startup::should_start_minimized(&std::env::args().collect::<Vec<_>>()) {
        splash::expect();
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(
            tauri_plugin_window_state::Builder::default()
                // POSITION faltava: a janela reabria sempre centralizada, no
                // tamanho salvo. O filtro cobria só `main`, então o gerenciador
                // de arquivos (`files`) não persistia nada.
                .with_state_flags(
                    tauri_plugin_window_state::StateFlags::SIZE
                        | tauri_plugin_window_state::StateFlags::POSITION
                        | tauri_plugin_window_state::StateFlags::MAXIMIZED
                        | tauri_plugin_window_state::StateFlags::FULLSCREEN,
                )
                .with_filter(|label| matches!(label, "main" | "files"))
                // A `main` NÃO é restaurada na criação: maximizar uma janela oculta
                // a mostra no Windows (piscada antes da splash). O estado salvo é
                // aplicado por `tray::show_main_internal` no instante do primeiro show.
                .skip_initial_state("main")
                .build(),
        )
        .setup(|app| {
            #[cfg(desktop)]
            {
                if let Err(e) = tray::setup_tray(app) {
                    eprintln!("Erro ao configurar o tray icon do Pulse: {e}");
                }
                if startup::should_start_minimized(&std::env::args().collect::<Vec<_>>()) {
                    if let Some(window) = app.get_webview_window("main") {
                        let _ = window.hide();
                        webview_memory::on_window_hidden(&window);
                    }
                } else {
                    // Splash nativa (só a marca, sem janela) até o painel ficar pronto.
                    // Garantia extra: a `main` fica oculta até `boot_complete`.
                    if let Some(window) = app.get_webview_window("main") {
                        let _ = window.hide();
                    }
                    let handle = app.handle().clone();
                    let shown = splash::show(&handle, None, {
                        let handle = handle.clone();
                        move || {
                            // Watchdog: o app nunca pode ficar invisível.
                            let _ = tray::show_main_window(handle.clone());
                        }
                    });
                    if !shown {
                        // Sem splash o frontend pode já ter recebido `true`: abre a main.
                        let _ = tray::show_main_window(handle);
                    }
                }
            }
            if let Some(window) = app.get_webview_window("tray-flyout") {
                window_shape::apply_to_known_window(&window);
                webview_memory::on_window_hidden(&window);
            }
            // Autostart legado (HKCU\Run) migra para a tarefa de logon: o `Run`
            // só é disparado no fim da fila de inicialização do Windows. Fora do
            // `setup`: consulta `schtasks.exe`/`reg.exe` e não pode atrasar o boot.
            std::thread::spawn(startup::migrate_legacy_registration);
            subscription_usage::init(app.handle().clone());
            disk_analyzer::init(app.handle().clone());
            disk_cleanup::init(app.handle().clone());
            self_update::init(app.handle().clone());
            custom_dock::init(app.handle().clone());
            launcher::init(app.handle().clone());
            assistant::init(app.handle().clone());
            window_switcher::init(app.handle().clone());
            {
                let beta = beta_features::load();
                if beta.pulse_runner && beta.pulse_runner_win_key {
                    std::thread::spawn(|| {
                        launcher::apply_win_key_hook(true);
                    });
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::CloseRequested { api, .. } => {
                if window.label() == "main" {
                    api.prevent_close();
                    if tray::should_minimize_on_close() {
                        let _ = window.app_handle().emit_to(
                            window.label(),
                            "pulse://foreground-changed",
                            false,
                        );
                        let _ = window.hide();
                        if let Some(wv) = window.app_handle().get_webview_window("main") {
                            webview_memory::on_window_hidden(&wv);
                        } else {
                            self_memory::trim_working_set_tree();
                        }
                    } else {
                        let _ = window.emit("pulse://close-requested", ());
                    }
                } else if matches!(
                    window.label(),
                    "tray-flyout" | "launcher" | "assistant-overlay" | "window-switcher"
                ) {
                    if window.label() == "window-switcher" {
                        // Alt+F4 na busca: fecha o painel sem trocar de janela.
                        window_switcher::on_focus_lost();
                    }
                    api.prevent_close();
                    if window.label() == "launcher" {
                        custom_dock::set_dock_hold(false);
                    }
                    let _ = window.app_handle().emit_to(
                        window.label(),
                        "pulse://foreground-changed",
                        false,
                    );
                    let _ = window.hide();
                    if let Some(wv) = window.app_handle().get_webview_window(window.label()) {
                        webview_memory::on_window_hidden(&wv);
                    }
                }
                // `"files"` fecha de verdade (sem prevent_close) para liberar
                // o WebView2 do Explorador de Arquivos quando o usuário sair.
            }
            tauri::WindowEvent::Destroyed => {
                if window.label() == "launcher" {
                    custom_dock::set_dock_hold(false);
                }
            }
            tauri::WindowEvent::Resized(_) => {
                // O Shell redimensiona `tray-flyout` por modo; o recorte precisa
                // acompanhar, senão os cantos voltam a aparecer no novo tamanho.
                if let Some(webview) = window.app_handle().get_webview_window(window.label()) {
                    window_shape::apply_to_known_window(&webview);
                    // Segunda rede para o mesmo caso do `Focused`: um show que não
                    // veio do Tauri chega aqui pelo `WM_SIZE` da janela visível.
                    if webview.is_visible().unwrap_or(false)
                        && webview_memory::is_suspended(window.label())
                    {
                        webview_memory::resume_with_reason(
                            &webview,
                            webview_memory::RESUME_REASON_RESIZE,
                        );
                    }
                }
            }
            tauri::WindowEvent::Focused(focused) => {
                // WebView2 suspenso na ocultação só volta a pintar com
                // `SetIsVisible(true)` + `Resume`. Janelas restauradas por fora
                // do Tauri (`ShowWindow` da instância única, `SwitchToThisWindow`
                // da Dock, Alt+Tab) não passam por `on_window_shown`: ao ganhar
                // foco, retoma aqui — senão reabrem com a tela em branco.
                // Só janela visível retoma: `SetIsVisible(true)` num WebView
                // oculto devolve o foco ao topo e o `Focused(false)` esconde de
                // novo — laço de ~58 ciclos/s medido em 1.16.4 (issue #146).
                if *focused
                    && webview_memory::should_resume_on_focus(
                        webview_memory::is_suspended(window.label()),
                        window.is_visible().unwrap_or(false),
                    )
                {
                    if let Some(wv) = window.app_handle().get_webview_window(window.label()) {
                        webview_memory::resume_with_reason(
                            &wv,
                            webview_memory::RESUME_REASON_FOCUS,
                        );
                    }
                }
                let _ = window.app_handle().emit_to(
                    window.label(),
                    "pulse://foreground-changed",
                    *focused,
                );
                if !*focused && window.label() == "launcher" {
                    // Fecha o Pulse Runner ao perder o foco e libera a Dock presa
                    // por ele (senão ela ficava visível sozinha, sem o runner).
                    launcher::on_launcher_focus_lost(window.app_handle());
                } else if !*focused && window.label() == "window-switcher" {
                    // Busca do Pulse Alt+Tab: clicar fora fecha sem trocar.
                    window_switcher::on_focus_lost();
                } else if !*focused && window.label() == "tray-flyout" {
                    // Fecha o painel rápido automaticamente ao clicar fora.
                    // Só com a janela visível: `Focused(false)` de janela já
                    // oculta re-suspende o WebView a cada evento e alimenta o
                    // laço de hide/resume do #146.
                    if window.is_visible().unwrap_or(false) {
                        let _ = window.hide();
                        if let Some(wv) = window.app_handle().get_webview_window("tray-flyout") {
                            webview_memory::on_window_hidden(&wv);
                        }
                    }
                }
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            platform_info::get_platform_info,
            debug::get_debug_mode,
            debug::set_debug_mode,
            debug::get_debug_log,
            debug::get_debug_audit_info,
            debug::clear_debug_log,
            debug::record_client_error,
            dev_ports::get_dev_ports,
            dev_ports::kill_dev_port,
            audio::get_audio_devices,
            audio::set_default_audio_device,
            audio::get_audio_mixer,
            audio::set_audio_mixer_app_volume,
            audio::set_audio_mixer_app_muted,
            audio::set_audio_mixer_master,
            startup::get_startup_registration,
            startup::set_startup_registration,
            self_update::get_self_update_status,
            self_update::set_auto_self_update,
            self_update::check_self_update,
            system_overview::get_system_overview,
            system_overview::get_process_icons,
            system_overview::terminate_process,
            self_memory::get_pulse_self_memory,
            resource_usage::get_resource_processes,
            performance::get_performance_details,
            performance_devices::get_performance_devices,
            hardware_telemetry::get_hardware_telemetry,
            hardware_telemetry::get_telemetry_preferences,
            hardware_telemetry::set_telemetry_preferences,
            startup_inventory::list_startup_items,
            startup_inventory::set_startup_item_enabled,
            recent_files::list_recent_files,
            recent_files::refresh_recent_files,
            recent_files::open_recent_file,
            recent_files::open_recent_file_location,
            recent_files::get_image_preview,
            recent_files::get_custom_scan_folders,
            recent_files::add_custom_scan_folder,
            recent_files::remove_custom_scan_folder,
            tray::get_current_window_label,
            tray::is_current_window_foreground,
            tray::minimize_to_tray,
            tray::minimize_to_tray_and_remember,
            tray::get_minimize_on_close,
            tray::show_main_window,
            tray::show_main_module,
            tray::show_files_window,
            tray::open_windows_date_time_settings,
            tray::open_legacy_audio_panel,
            tray::frontend_ready,
            tray::boot_complete,
            splash::splash_drawn,
            tray::toggle_tray_flyout,
            tray::resize_tray_flyout,
            tray::hide_tray_flyout,
            tray::set_tray_icon_theme,
            tray::exit_app,
            disk_analyzer::get_system_drives,
            disk_analyzer::start_disk_scan,
            disk_analyzer::cancel_disk_scan,
            disk_analyzer::is_disk_scanning,
            disk_analyzer::get_disk_scan_state,
            disk_analyzer::get_cached_disk_scan,
            disk_analyzer::open_disk_item,
            ai_disk_advisor::detect_ai_cli_providers,
            ai_disk_advisor::get_ai_disk_analysis_preview,
            ai_disk_advisor::launch_ai_disk_terminal,
            ai_disk_advisor::get_ai_cleanup_plan_status,
            ai_disk_advisor::open_ai_cleanup_plan,
            ai_services_advisor::get_ai_services_analysis_preview,
            ai_services_advisor::launch_ai_services_terminal,
            ai_services_advisor::get_ai_services_review_status,
            ai_services_advisor::open_ai_services_review,
            disk_cleanup::analyze_disk_cleanup,
            disk_cleanup::clean_disk_categories,
            disk_cleanup::get_auto_cleanup,
            privileges::get_privilege_status,
            privileges::relaunch_as_admin,
            disk_cleanup::get_cleanup_insights,
            disk_cleanup::set_auto_cleanup,
            services::list_windows_services,
            services::set_windows_service_state,
            network_security::get_network_connections,
            network_security::get_security_posture,
            security_audit::run_remote_access_audit,
            app_updates::list_pending_updates,
            app_updates::upgrade_winget_package,
            app_updates::upgrade_all_winget_packages,
            app_updates::upgrade_winget_package_elevated,
            subscription_usage::get_subscription_usage,
            subscription_usage::get_subscription_settings,
            subscription_usage::set_openrouter_api_key,
            subscription_usage::clear_openrouter_api_key,
            subscription_usage::set_opencode_go_api_key,
            subscription_usage::clear_opencode_go_api_key,
            subscription_usage::set_provider_enabled,
            subscription_usage::set_provider_order,
            quota_history::get_quota_history,
            beta_features::get_beta_features,
            beta_features::set_beta_feature_enabled,
            beta_features::update_dock_settings,
            peripheral_battery::get_peripheral_batteries,
            peripheral_battery::refresh_peripheral_batteries,
            peripheral_battery::export_peripheral_diagnostics,
            peripheral_battery::set_peripheral_alias,
            peripheral_battery::set_peripheral_kind,
            launcher::launcher_query,
            launcher::launcher_execute,
            launcher::launcher_refresh_index,
            launcher::launcher_hide,
            launcher::launcher_toggle,
            launcher::launcher_trigger_status,
            launcher::win_key_admin::win_key_admin_status,
            launcher::win_key_admin::win_key_admin_enable,
            launcher::win_key_admin::win_key_admin_disable,
            assistant::assistant_get_status,
            assistant::assistant_save_config,
            assistant::assistant_select_stt_model,
            assistant::assistant_download_model,
            assistant::assistant_remove_model,
            assistant::assistant_list_models,
            assistant::assistant_usage_summary,
            assistant::assistant_detect_vaults,
            assistant::assistant_vault_reindex,
            assistant::assistant_vault_open_note,
            assistant::assistant_set_brave_key,
            assistant::assistant_clear_brave_key,
            assistant::assistant_overlay_resize,
            assistant::assistant_overlay_dismiss,
            assistant::assistant_overlay_set_keyboard,
            assistant::assistant_toggle_listening,
            assistant::assistant_new_conversation,
            assistant::assistant_calibrate_wake,
            assistant::assistant_calibrate_cancel,
            assistant::assistant_history,
            assistant::assistant_clear_history,
            assistant::assistant_memory_get,
            assistant::assistant_memory_add,
            assistant::assistant_memory_update,
            assistant::assistant_memory_delete,
            assistant::assistant_memory_clear,
            assistant::assistant_memory_curate,
            assistant::assistant_overlay_state,
            assistant::assistant_ask_text,
            assistant::assistant_test_voice,
            assistant::assistant_unload_memory,
            assistant::dictation_get_state,
            assistant::dictation_paste_support,
            assistant::dictation_toggle,
            assistant::dictation_cancel,
            assistant::dictation_list_history,
            assistant::dictation_delete_entry,
            assistant::dictation_clear_history,
            assistant::dictation_reprocess_entry,
            assistant::dictation_open_audio,
            assistant::dictation_open_folder,
            assistant::vocabulary_learn,
            assistant::vocabulary_status,
            assistant::vocabulary_cancel,
            assistant::vocabulary_get,
            assistant::vocabulary_remove_word,
            assistant::vocabulary_rename_word,
            assistant::vocabulary_resolve_suspect,
            assistant::vocabulary_dismiss_suspect,
            assistant::vocabulary_clear,
            assistant::vocabulary_set_reference,
            assistant::meeting_get_status,
            assistant::meeting_start,
            assistant::meeting_convert_from_dictation,
            assistant::meeting_show_stop_menu,
            assistant::meeting_dismiss_overlay,
            assistant::meeting_get_participants,
            assistant::meeting_read_summary,
            assistant::meeting_stop,
            assistant::meeting_dismiss_invite,
            assistant::meeting_list,
            assistant::meeting_finalize,
            assistant::meeting_summarize,
            assistant::meeting_get_transcript,
            assistant::meeting_read_file,
            assistant::meeting_open_file,
            assistant::meeting_open_folder,
            assistant::meeting_open_root_folder,
            assistant::meeting_delete_ai_files,
            assistant::meeting_delete,
            custom_dock::get_dock_status,
            custom_dock::restore_windows_taskbar,
            custom_dock::list_dock_candidates,
            custom_dock::get_shell_topbar_snapshot,
            custom_dock::get_shell_popup_mode,
            custom_dock::shell_topbar_toggle_popup,
            custom_dock::shell_topbar_hide_popup,
            custom_dock::get_shell_dock_snapshot,
            custom_dock::get_shell_dock_icons,
            custom_dock::shell_dock_activate,
            custom_dock::shell_dock_context_menu,
            custom_dock::shell_dock_menu_action,
            custom_dock::shell_dock_reorder,
            custom_dock::shell_dock_set_input,
            custom_dock::get_shell_tray_items,
            custom_dock::shell_tray_click,
            custom_dock::shell_brand_menu,
            custom_dock::get_shell_network_status,
            custom_dock::shell_network_connect,
            custom_dock::shell_network_set_wifi,
            custom_dock::shell_open_network_settings,
            custom_dock::shell_set_brightness,
            custom_dock::get_shell_brightness,
            custom_dock::get_shell_media_state,
            custom_dock::shell_media_command,
            custom_dock::shell_dock_set_layout,
            custom_dock::dock_widgets::get_shell_dock_widgets,
            github_activity::get_github_activity,
            custom_dock::dock_widgets::shell_dock_widget_action,
            custom_dock::dock_widgets::shell_dock_toggle_popup,
            file_explorer::explorer_get_quick_access,
            explorer_network::explorer_get_network,
            explorer_network::explorer_network_login,
            explorer_network::explorer_network_forget,
            file_explorer::explorer_list_directory,
            file_explorer::explorer_search_in_dir,
            file_explorer::explorer_preview_file,
            file_explorer::thumbnails::explorer_thumbnail,
            file_explorer::explorer_open_entry,
            file_explorer::explorer_open_in_terminal,
            file_explorer::explorer_create_folder,
            file_explorer::explorer_rename_entry,
            file_explorer::explorer_trash_entry,
            file_explorer::explorer_toggle_pin,
            file_explorer::explorer_reorder_pins,
            file_explorer::explorer_pin_at,
            file_explorer_drag::explorer_start_drag,
            // Comandos reexportados em `uninstall::mod` nao podem ser
            // registrados: o `#[tauri::command]` gera itens ocultos
            // (`__cmd__*`) no modulo de origem, e o handler so os encontra no
            // caminho completo.
            uninstall::installed::list_installed_apps,
            uninstall::get_uninstall_capabilities,
            uninstall::footprint::measure_installed_app_sizes,
            uninstall::footprint::measure_installed_app_size_full,
            uninstall::create_system_restore_point,
            uninstall::session::start_uninstall_session,
            uninstall::session::run_app_uninstaller,
            uninstall::session::cleanup_uninstall_residue,
            uninstall::session::cancel_uninstall_session,
            window_switcher::window_switcher_status,
            window_switcher::window_switcher_snapshot,
            window_switcher::window_switcher_select,
            window_switcher::window_switcher_commit,
            window_switcher::window_switcher_cancel,
            window_switcher::window_switcher_close_window,
            window_switcher::window_switcher_open
        ])
        .build(tauri::generate_context!())
        .expect("error while running Pulse")
        .run(|_app, event| {
            // Qualquer saída do app (Sair, reinício como admin, autoatualização)
            // devolve o sistema como era: hook da tecla Windows removido, barra
            // nativa e área útil restauradas.
            if let tauri::RunEvent::Exit = event {
                launcher::shutdown();
                assistant::shutdown();
                // Devolve o Alt+Tab do KDE (volta a ser tomado no próximo início).
                window_switcher::shutdown();
                let shell = custom_dock::status();
                if shell.running || shell.native_taskbar_hidden {
                    custom_dock::shutdown();
                }
            }
        });
}
