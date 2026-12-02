use super::*;

#[test]
fn classifies_common_peripheral_names() {
    assert_eq!(
        classify_kind("Logitech MX Master 3S"),
        PeripheralKind::Mouse
    );
    assert_eq!(
        classify_kind("Keychron K3 Pro Keyboard"),
        PeripheralKind::Keyboard
    );
    assert_eq!(classify_kind("Sony WH-1000XM5"), PeripheralKind::Headset);
    assert_eq!(
        classify_kind("HyperX Cloud Stinger Core Wireless DTS"),
        PeripheralKind::Headset
    );
    assert_eq!(
        classify_kind("Logitech G PRO X 2 LIGHTSPEED"),
        PeripheralKind::Headset
    );
    assert_eq!(
        classify_kind("Xbox Wireless Controller"),
        PeripheralKind::Controller
    );
    assert_eq!(classify_kind("Surface Slim Pen 2"), PeripheralKind::Stylus);
    assert_eq!(classify_kind("Generic Gadget"), PeripheralKind::Other);
}

#[test]
fn measured_percent_rejects_out_of_range_values() {
    assert_eq!(measured_percent(85).value, Some(85));
    assert_eq!(measured_percent(100).value, Some(100));
    assert_eq!(measured_percent(101).value, None);
    assert!(measured_percent(101).unavailable_reason.is_some());
}

#[test]
fn normalize_deduplicates_audio_profiles_and_sorts_lowest_battery_first() {
    let raw = vec![
        PeripheralBatteryDevice {
            id: "1".into(),
            name: "Sony WH-1000XM5 Hands-Free AG Audio".into(),
            hardware_name: None,
            custom_name: None,
            kind: PeripheralKind::Headset,
            transport: PeripheralTransport::BluetoothClassic,
            connected: true,
            charging: None,
            battery_percent: measured_percent(72),
            source: "PnP".into(),
        },
        PeripheralBatteryDevice {
            id: "2".into(),
            name: "Sony WH-1000XM5".into(),
            hardware_name: None,
            custom_name: None,
            kind: PeripheralKind::Headset,
            transport: PeripheralTransport::BluetoothClassic,
            connected: true,
            charging: None,
            battery_percent: unavailable_percent("Sem leitura"),
            source: "PnP".into(),
        },
        PeripheralBatteryDevice {
            id: "3".into(),
            name: "MX Master 3S".into(),
            hardware_name: None,
            custom_name: None,
            kind: PeripheralKind::Mouse,
            transport: PeripheralTransport::BluetoothLe,
            connected: true,
            charging: Some(false),
            battery_percent: measured_percent(18),
            source: "BLE".into(),
        },
    ];

    let normalized = normalize_devices(raw);
    assert_eq!(normalized.len(), 2);
    assert_eq!(normalized[0].name, "MX Master 3S");
    assert_eq!(normalized[0].battery_percent.value, Some(18));
    assert_eq!(normalized[1].battery_percent.value, Some(72));
}

#[test]
fn parses_logitech_hidpp_unified_battery_1004() {
    // SoC suportado: 74%, descarregando (0)
    let discharging = [0x11, 0x01, 0x07, 0x1D, 74, 0x04, 0x00, 0x00];
    let parsed = hid_protocol::parse_hidpp_unified_battery(&discharging, true);
    assert_eq!(parsed.percent, Some(74));
    assert_eq!(parsed.charging, Some(false));
    assert!(parsed.connected);

    // Carregamento lento (2) -> charging = true
    let slow_chg = [0x11, 0xFF, 0x07, 0x1D, 88, 0x04, 0x02, 0x00];
    let parsed_chg = hid_protocol::parse_hidpp_unified_battery(&slow_chg, true);
    assert_eq!(parsed_chg.percent, Some(88));
    assert_eq!(parsed_chg.charging, Some(true));

    // Erro de carga (4) -> indisponível, nunca inventa percentual
    let err_chg = [0x11, 0x01, 0x07, 0x1D, 50, 0x04, 0x04, 0x00];
    let parsed_err = hid_protocol::parse_hidpp_unified_battery(&err_chg, true);
    assert_eq!(parsed_err.percent, None);
    assert!(parsed_err.unavailable_reason.is_some());

    // Sem suporte SoC (apenas faixa discreta) -> explicita indisponibilidade honesta
    let discrete_only = [0x11, 0x01, 0x07, 0x1D, 0, 0x08, 0x00, 0x00];
    let parsed_disc = hid_protocol::parse_hidpp_unified_battery(&discrete_only, false);
    assert_eq!(parsed_disc.percent, None);
    assert!(parsed_disc
        .unavailable_reason
        .as_deref()
        .is_some_and(|r| r.contains("Cheio")));
}

#[test]
fn parses_logitech_hidpp_status_1000_without_fake_zero() {
    let discharging = [0x11, 0x01, 0x05, 0x0D, 65, 50, 0x00];
    let r = hid_protocol::parse_hidpp_battery_status(&discharging);
    assert_eq!(r.percent, Some(65));
    assert_eq!(r.charging, Some(false));

    // Em 0x1000, carregando com pct=0 significa nível omitido durante carga — NUNCA 0% falso.
    let charging_zero = [0x11, 0x01, 0x05, 0x0D, 0, 0, 0x01];
    let r_chg = hid_protocol::parse_hidpp_battery_status(&charging_zero);
    assert_eq!(r_chg.percent, None);
    assert_eq!(r_chg.charging, Some(true));
    assert!(r_chg.unavailable_reason.is_some());

    // Zero fora de carga também deve ser rejeitado
    let bogus_zero = [0x11, 0x01, 0x05, 0x0D, 0, 0, 0x00];
    assert_eq!(
        hid_protocol::parse_hidpp_battery_status(&bogus_zero).percent,
        None
    );

    // Carga completa (3) com pct=0 -> 100%, não carregando
    let full = [0x11, 0x01, 0x05, 0x0D, 0, 0, 0x03];
    let r_full = hid_protocol::parse_hidpp_battery_status(&full);
    assert_eq!(r_full.percent, Some(100));
    assert_eq!(r_full.charging, Some(false));
}

#[test]
fn parses_logitech_hidpp_voltage_1001_and_error_frames() {
    // 3955 mV (0x0F73), descarregando (flags = 0) -> 75% na curva Logitech (índice 25)
    let volt_frame = [0x11, 0x01, 0x06, 0x0D, 0x0F, 0x73, 0x00];
    let r = hid_protocol::parse_hidpp_battery_voltage(&volt_frame);
    assert_eq!(r.percent, Some(75));
    assert_eq!(r.charging, Some(false));

    // 4186 mV carregando via USB (flags = 0x80)
    let chg_frame = [0x11, 0x01, 0x06, 0x0D, 0x10, 0x5A, 0x80];
    let r_chg = hid_protocol::parse_hidpp_battery_voltage(&chg_frame);
    assert_eq!(r_chg.percent, Some(100));
    assert_eq!(r_chg.charging, Some(true));

    // Erro térmico (flags = 0x83) -> indisponível
    let err_frame = [0x11, 0x01, 0x06, 0x0D, 0x0F, 0x00, 0x83];
    assert_eq!(
        hid_protocol::parse_hidpp_battery_voltage(&err_frame).percent,
        None
    );

    // Tensão absurda -> rejeita
    let invalid_mv = [0x11, 0x01, 0x06, 0x0D, 0x00, 0x00, 0x00];
    assert_eq!(
        hid_protocol::parse_hidpp_battery_voltage(&invalid_mv).percent,
        None
    );

    // Classificação de respostas e erros HID++ 1.0/2.0 (incl. 0x09 recurso/dormindo)
    let err_20 = [0x11, 0x01, 0xFF, 0x00, 0x1D, 0x09, 0x00];
    assert_eq!(
        hid_protocol::classify_hidpp_reply(&err_20, 0x01, 0x00, 0x01, 0x0D),
        hid_protocol::HidppReply::Error(0x09)
    );
    let err_10 = [0x10, 0x02, 0x8F, 0x00, 0x0D, 0x08, 0x00];
    assert_eq!(
        hid_protocol::classify_hidpp_reply(&err_10, 0x02, 0x00, 0x00, 0x0D),
        hid_protocol::HidppReply::Error(0x08)
    );
}

#[test]
fn deduplicates_logitech_lightspeed_c53f_collections_per_usb_instance() {
    let col1 = r"\\?\hid#vid_046d&pid_c53f&mi_02&col01#7&11223344&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
    let col2 = r"\\?\hid#vid_046d&pid_c53f&mi_02&col02#7&11223344&0&0001#{4d1e55b2-f16f-11cf-88cb-001111000030}";
    let col2_other_port = r"\\?\hid#vid_046d&pid_c53f&mi_02&col02#7&99887766&0&0001#{4d1e55b2-f16f-11cf-88cb-001111000030}";
    assert_eq!(
        hid_protocol::logitech_hidpp_receiver_key(col1, 0x046D, 0xC53F),
        hid_protocol::logitech_hidpp_receiver_key(col2, 0x046D, 0xC53F)
    );
    assert_ne!(
        hid_protocol::logitech_hidpp_receiver_key(col2, 0x046D, 0xC53F),
        hid_protocol::logitech_hidpp_receiver_key(col2_other_port, 0x046D, 0xC53F)
    );
    assert_eq!(hid_protocol::anonymize_hid_path_label(col2), "MI_02&COL02");
}

#[test]
fn parses_hyperx_stinger_core_wireless_dts_03f0_0a8e() {
    let spec = hid_protocol::lookup_hyperx_model(0x03F0, 0x0A8E).expect("03F0:0A8E mapeado");
    assert_eq!(spec.protocol, hid_protocol::HyperXProtocol::StingerCoreHp);
    assert!(hid_protocol::hyperx_accepts_collection(
        spec, 0xFF00, 0x0001, 0, 0, 64
    ));
    assert!(!hid_protocol::hyperx_accepts_collection(
        spec, 0x000C, 0x0001, 4, 0, 0
    ));

    // Passo 1: verificação de conexão
    let mut conn_ok = [0u8; 32];
    conn_ok[0] = 0xFF;
    conn_ok[11] = 0x01;
    assert_eq!(
        hid_protocol::parse_stinger_core_conn_response(&conn_ok),
        Some(true)
    );
    let mut conn_off = [0u8; 32];
    conn_off[0] = 0xFF;
    conn_off[11] = 0x00;
    assert_eq!(
        hid_protocol::parse_stinger_core_conn_response(&conn_off),
        Some(false)
    );

    // Passo 2: pacote desatualizado (sem FF 12 05) precisa ser ignorado no strict mode
    let mut stale = [0u8; 32];
    stale[0] = 0xFF;
    stale[1] = 0x07;
    stale[9] = 3;
    stale[11..13].copy_from_slice(&3800i16.to_le_bytes());
    assert_eq!(
        hid_protocol::parse_stinger_core_batt_response(&stale, true),
        None
    );

    // Em uso (charge=3), 3905 mV -> ~70% na curva de descarga
    let mut discharging = [0u8; 32];
    discharging[0] = 0xFF;
    discharging[1] = 0x12;
    discharging[2] = 0x05;
    discharging[9] = 3;
    discharging[11..13].copy_from_slice(&3905i16.to_le_bytes());
    let r_dis =
        hid_protocol::parse_stinger_core_batt_response(&discharging, true).expect("leitura válida");
    assert_eq!(r_dis.percent, Some(69));
    assert_eq!(r_dis.charging, Some(false));

    // Carregando (charge=5), 3967 mV -> ~59-60% na curva de carga
    let mut charging = discharging;
    charging[9] = 5;
    charging[11..13].copy_from_slice(&3967i16.to_le_bytes());
    let r_chg =
        hid_protocol::parse_stinger_core_batt_response(&charging, true).expect("carga válida");
    assert_eq!(r_chg.charging, Some(true));
    assert!(matches!(r_chg.percent, Some(58..=61)));

    // Carga completa (charge=6) -> 100%, não carregando
    let mut full = discharging;
    full[9] = 6;
    full[11..13].copy_from_slice(&4180i16.to_le_bytes());
    let r_full = hid_protocol::parse_stinger_core_batt_response(&full, true).expect("carga cheia");
    assert_eq!(r_full.percent, Some(100));
    assert_eq!(r_full.charging, Some(false));

    // Tensão inválida (0 mV) ou código de carga inválido -> None
    let mut invalid = discharging;
    invalid[11..13].copy_from_slice(&0i16.to_le_bytes());
    assert_eq!(
        hid_protocol::parse_stinger_core_batt_response(&invalid, true),
        None
    );
}

#[test]
fn parses_other_hyperx_razer_steelseries_corsair_sony_protocols() {
    // HyperX Cloud III
    let c3 = [0x66, 0x89, 0x01, 0x0F, 84, 0x00];
    assert_eq!(hid_protocol::parse_hyperx_cloud3_battery(&c3), Some(84));
    let c3_zero = [0x66, 0x89, 0x00, 0x00, 0, 0];
    assert_eq!(hid_protocol::parse_hyperx_cloud3_battery(&c3_zero), None);

    // HyperX Cloud Flight (tensão big-endian -> ~84% ou charging > 0x100B)
    let cf = [0x21, 0xFF, 0x05, 0x0F, 0x20];
    let cf_r = hid_protocol::parse_hyperx_cloud_flight_battery(&cf).expect("Cloud Flight ok");
    assert!(cf_r.percent.is_some());
    assert_eq!(cf_r.charging, Some(false));

    // Razer (0x1532) — escala 0..=255 e proteção contra zero em repouso
    let req = hid_protocol::build_razer_feature_request(91, 0x07, 0x80, 0x02);
    assert_eq!(req[2], 0x1F);
    let mut r_resp = [0u8; 91];
    r_resp[1] = 0x02;
    r_resp[7] = 0x07;
    r_resp[8] = 0x80;
    r_resp[10] = 128;
    assert_eq!(
        hid_protocol::parse_razer_battery_response(&r_resp),
        Some(50)
    );
    let r_idle = hid_protocol::interpret_razer_reading(Some(0), Some(false));
    assert!(!r_idle.connected);
    assert_eq!(r_idle.percent, None);

    // SteelSeries Nova Percent com prefixo 0x00 do Win32 ReadFile
    let ss = [0x00, 0xB0, 0x00, 77, 0x03];
    let ss_r = hid_protocol::parse_steelseries_response(
        hid_protocol::SteelSeriesProtocol::NovaPercent,
        &ss,
    )
    .expect("Nova Percent ok");
    assert_eq!(ss_r.percent, Some(77));
    assert_eq!(ss_r.charging, Some(false));

    // Corsair Void offline vs conectado com bit de microfone (0x80)
    let c_void = [100, 0, 0x80 | 64, 177, 1];
    let c_r = hid_protocol::parse_corsair_void_response(&c_void).expect("Void ok");
    assert_eq!(c_r.percent, Some(64));
    assert_eq!(c_r.charging, Some(false));

    // Sony DualSense USB
    let mut ds = [0u8; 64];
    ds[0] = 0x01;
    ds[53] = 0x17; // 70%, carregando
    let ds_r = hid_protocol::parse_sony_battery_report(&ds, true).expect("DualSense ok");
    assert_eq!(ds_r.percent, Some(70));
    assert_eq!(ds_r.charging, Some(true));
}

#[test]
fn sanitize_alias_trims_strips_control_chars_and_limits_length() {
    assert_eq!(sanitize_alias("   "), None);
    assert_eq!(sanitize_alias("\n\t\r"), None);
    assert_eq!(
        sanitize_alias("  Mouse\tPrincipal\n "),
        Some("Mouse Principal".to_owned())
    );

    let long_name = "Á".repeat(80);
    let sanitized = sanitize_alias(&long_name).expect("alias longo sanitizado");
    assert_eq!(sanitized.chars().count(), MAX_ALIAS_CHARS);
}

#[test]
fn aliases_persist_apply_update_and_restore_hardware_name() {
    let unique = format!(
        "pulse-test-aliases-{}-{}",
        std::process::id(),
        now_unix_ms()
    );
    let temp_dir = std::env::temp_dir().join(unique);
    let path = temp_dir.join("peripheral-aliases.json");

    let mut snapshot = PeripheralBatterySnapshot {
        devices: vec![
            PeripheralBatteryDevice {
                id: "hid-logi-1".into(),
                name: "Logitech G PRO X Superlight".into(),
                hardware_name: None,
                custom_name: None,
                kind: PeripheralKind::Mouse,
                transport: PeripheralTransport::UsbHid,
                connected: true,
                charging: Some(false),
                battery_percent: measured_percent(64),
                source: "Logitech HID++ 2.0".into(),
            },
            PeripheralBatteryDevice {
                id: "ble-kb-1".into(),
                name: "Keychron K2".into(),
                hardware_name: None,
                custom_name: None,
                kind: PeripheralKind::Keyboard,
                transport: PeripheralTransport::BluetoothLe,
                connected: true,
                charging: Some(true),
                battery_percent: measured_percent(82),
                source: "Bluetooth LE".into(),
            },
        ],
        unavailable_reason: None,
        platform_note: None,
        collected_at_unix_ms: 1_700_000_000_000,
    };

    // 1. Salva alias e aplica no snapshot
    let aliases =
        update_alias_in_path(&path, "hid-logi-1", "  Mouse do Escritório  ").expect("salva alias");
    assert_eq!(
        aliases.get("hid-logi-1").map(String::as_str),
        Some("Mouse do Escritório")
    );

    let reloaded = load_aliases_from(&path);
    assert_eq!(reloaded, aliases);

    apply_aliases_to_snapshot(&mut snapshot, &reloaded);
    assert_eq!(snapshot.devices[0].name, "Mouse do Escritório");
    assert_eq!(
        snapshot.devices[0].hardware_name.as_deref(),
        Some("Logitech G PRO X Superlight")
    );
    assert_eq!(
        snapshot.devices[0].custom_name.as_deref(),
        Some("Mouse do Escritório")
    );
    // Outro dispositivo sem alias segue intacto
    assert_eq!(snapshot.devices[1].name, "Keychron K2");
    assert_eq!(snapshot.devices[1].hardware_name, None);
    assert_eq!(snapshot.devices[1].custom_name, None);

    // 2. Atualiza alias no snapshot já modificado e confirma que hardware_name é preservado
    let aliases =
        update_alias_in_path(&path, "hid-logi-1", "Mouse Principal").expect("atualiza alias");
    apply_aliases_to_snapshot(&mut snapshot, &aliases);
    assert_eq!(snapshot.devices[0].name, "Mouse Principal");
    assert_eq!(
        snapshot.devices[0].hardware_name.as_deref(),
        Some("Logitech G PRO X Superlight")
    );
    assert_eq!(
        snapshot.devices[0].custom_name.as_deref(),
        Some("Mouse Principal")
    );

    // 3. String vazia remove o alias e restaura nome original do hardware
    let aliases = update_alias_in_path(&path, "hid-logi-1", "   ").expect("remove alias");
    assert!(!aliases.contains_key("hid-logi-1"));
    apply_aliases_to_snapshot(&mut snapshot, &aliases);
    assert_eq!(snapshot.devices[0].name, "Logitech G PRO X Superlight");
    assert_eq!(snapshot.devices[0].hardware_name, None);
    assert_eq!(snapshot.devices[0].custom_name, None);

    // 4. ID vazio é rejeitado
    assert!(update_alias_in_path(&path, "  ", "Algo").is_err());

    let _ = fs::remove_dir_all(&temp_dir);
}
