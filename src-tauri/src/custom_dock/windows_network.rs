//! Controles de rede da Barra Superior no Windows:
//! - Conexões ativas via `GetIfTable2` + `GetBestInterface` (Wi-Fi, cabo, VPN, móvel).
//! - Wi-Fi (estado do rádio, redes visíveis, perfis salvos e conexão) via `netsh wlan`.
//! - Atalhos diretos para Wi-Fi (`ms-settings:network-wifi`), rede cabeada
//!   (`ms-settings:network-ethernet`), opções avançadas do adaptador (`ncpa.cpl`)
//!   e configurações gerais de rede (`ms-settings:network-status`).

use serde::Serialize;
use std::collections::HashSet;

const MAX_WIFI_NETWORKS: usize = 15;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowsNetworkConnection {
    pub name: String,
    /// `wifi`, `ethernet`, `vpn` ou `mobile`.
    pub kind: String,
    pub device: String,
    /// Interface da rota padrão para a internet.
    pub primary: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowsWifiNetwork {
    pub ssid: String,
    pub signal: Option<u8>,
    pub secure: bool,
    pub active: bool,
    /// Já existe perfil salvo no Windows: conecta direto sem pedir senha.
    pub known: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowsNetworkStatus {
    pub available: bool,
    pub unavailable_reason: Option<String>,
    pub connections: Vec<WindowsNetworkConnection>,
    pub wifi_hardware: bool,
    pub wifi_enabled: Option<bool>,
    pub networks: Vec<WindowsWifiNetwork>,
    pub can_open_settings: bool,
    pub can_open_wifi_settings: bool,
    pub can_open_wired_settings: bool,
    pub can_open_adapter_options: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WlanInterfaceInfo {
    pub has_hardware: bool,
    pub interface_name: Option<String>,
    pub radio_enabled: Option<bool>,
    pub connected_ssid: Option<String>,
}

/// Valida o SSID antes de passar como argumento ao `netsh`.
pub fn valid_ssid(ssid: &str) -> bool {
    !ssid.trim().is_empty() && ssid.len() <= 32 && !ssid.chars().any(char::is_control)
}

/// Classifica um adaptador do `GetIfTable2` em `wifi`, `ethernet`, `vpn` ou `mobile`.
pub fn classify_windows_adapter(
    if_type: u32,
    alias: &str,
    description: &str,
    hardware_interface: bool,
) -> Option<&'static str> {
    const IF_TYPE_ETHERNET_CSMACD: u32 = 6;
    const IF_TYPE_PPP: u32 = 23;
    const IF_TYPE_SOFTWARE_LOOPBACK: u32 = 24;
    const IF_TYPE_PROP_VIRTUAL: u32 = 53;
    const IF_TYPE_IEEE80211: u32 = 71;
    const IF_TYPE_TUNNEL: u32 = 131;
    const IF_TYPE_WWANPP: u32 = 243;
    const IF_TYPE_WWANPP2: u32 = 244;

    if if_type == IF_TYPE_SOFTWARE_LOOPBACK || if_type == IF_TYPE_TUNNEL {
        return None;
    }

    let combined = format!(
        "{} {}",
        alias.to_ascii_lowercase(),
        description.to_ascii_lowercase()
    );

    // Ignora switches virtuais internos de WSL/Hyper-V/containers.
    if combined.contains("vethernet")
        || combined.contains("hyper-v")
        || combined.contains("wsl")
        || combined.contains("docker")
        || combined.contains("virtualbox")
        || combined.contains("vmware")
        || combined.contains("loopback")
    {
        return None;
    }

    if if_type == IF_TYPE_IEEE80211 {
        return Some("wifi");
    }
    if if_type == IF_TYPE_WWANPP || if_type == IF_TYPE_WWANPP2 {
        return Some("mobile");
    }

    let is_vpn = if_type == IF_TYPE_PPP
        || combined.contains("vpn")
        || combined.contains("wireguard")
        || combined.contains("tailscale")
        || combined.contains("zerotier")
        || combined.contains("openvpn")
        || combined.contains("wintun")
        || combined.contains("tap-windows")
        || combined.contains("nordlynx")
        || combined.contains("anyconnect")
        || combined.contains("globalprotect")
        || combined.contains("fortinet");

    if is_vpn {
        return Some("vpn");
    }

    if if_type == IF_TYPE_ETHERNET_CSMACD && hardware_interface {
        return Some("ethernet");
    }

    if if_type == IF_TYPE_PROP_VIRTUAL && combined.contains("ethernet") && hardware_interface {
        return Some("ethernet");
    }

    None
}

/// Faz parse de `netsh wlan show interfaces` de forma agnóstica a pt-BR/en-US e codepage OEM.
pub fn parse_wlan_interfaces(output: &str) -> WlanInterfaceInfo {
    let lower_all = output.to_ascii_lowercase();
    if lower_all.contains("there is no wireless interface")
        || lower_all.contains("no wireless interface")
        || lower_all.contains("interface sem fio no sistema")
        || lower_all.contains("wlansvc")
    {
        return WlanInterfaceInfo::default();
    }

    let mut info = WlanInterfaceInfo::default();
    let mut is_connected = false;
    let mut radio_off = false;
    let mut saw_radio_on = false;
    let mut in_radio_status = false;

    for line in output.lines() {
        let trimmed = line.trim();
        let Some((raw_key, raw_val)) = trimmed.split_once(':') else {
            if in_radio_status && !trimmed.is_empty() {
                let low = trimmed.to_ascii_lowercase();
                if low.contains("off") || low.contains("deslig") || low.contains("desativ") {
                    radio_off = true;
                } else if low.contains("on") || low.contains("ligad") || low.contains("ativad") {
                    saw_radio_on = true;
                }
            } else {
                in_radio_status = false;
            }
            continue;
        };
        in_radio_status = false;
        let key = raw_key.trim().to_ascii_lowercase();
        // `netsh` em CP850 pode entregar `á` como U+FFFD; comparar só o ASCII
        // mantém "Status do r?dio" casando com "rdio".
        let key_plain: String = key.chars().filter(char::is_ascii).collect();
        let val = raw_val.trim();
        let val_lower = val.to_ascii_lowercase();

        // Nome da interface: "Name : Wi-Fi" ou "Nome : Wi-Fi"
        if (key == "name" || key == "nome") && info.interface_name.is_none() && !val.is_empty() {
            info.has_hardware = true;
            info.interface_name = Some(val.to_owned());
            continue;
        }

        // Estado: "State : connected" / "Estado : conectado"
        if key == "state" || key == "estado" {
            info.has_hardware = true;
            if val_lower == "connected" || val_lower == "conectado" {
                is_connected = true;
            }
            continue;
        }

        // SSID conectado (evita "BSSID" e "AP BSSID")
        if key == "ssid" && !val.is_empty() && info.connected_ssid.is_none() {
            info.connected_ssid = Some(val.to_owned());
            continue;
        }

        // Status do rádio: linhas "Hardware On/Off", "Software On/Off" ou "Ligado/Desligado"
        if key_plain == "hardware"
            || key_plain == "software"
            || key_plain.contains("radio")
            || key_plain.contains("rdio")
        {
            info.has_hardware = true;
            in_radio_status = true;
            if val_lower.contains("off")
                || val_lower.contains("deslig")
                || val_lower.contains("desativ")
            {
                radio_off = true;
            } else if val_lower.contains("on")
                || val_lower.contains("ligad")
                || val_lower.contains("ativad")
            {
                saw_radio_on = true;
            }
        }
    }

    if !is_connected {
        info.connected_ssid = None;
    }

    if info.has_hardware {
        info.radio_enabled = if radio_off {
            Some(false)
        } else if saw_radio_on || is_connected || info.interface_name.is_some() {
            Some(true)
        } else {
            None
        };
    }

    info
}

/// Faz parse de `netsh wlan show profiles` (pt-BR e en-US).
pub fn parse_wlan_profiles(output: &str) -> HashSet<String> {
    let mut set = HashSet::new();
    for line in output.lines() {
        let trimmed = line.trim();
        let Some((raw_key, raw_val)) = trimmed.split_once(':') else {
            continue;
        };
        let key = raw_key.trim().to_ascii_lowercase();
        let val = raw_val.trim();
        if val.is_empty() {
            continue;
        }
        if key.contains("profile") || key.contains("perfil") || key.contains("perfis") {
            set.insert(val.to_owned());
        }
    }
    set
}

/// Faz parse de `netsh wlan show networks mode=bssid` (pt-BR e en-US),
/// agrupando múltiplos pontos de acesso (BSSID) pelo mesmo SSID com o maior sinal.
pub fn parse_wlan_networks(
    output: &str,
    connected_ssid: Option<&str>,
    known: &HashSet<String>,
) -> Vec<WindowsWifiNetwork> {
    let mut by_ssid: Vec<WindowsWifiNetwork> = Vec::new();
    let mut current_ssid: Option<String> = None;
    let mut current_secure = true;
    let mut current_best_signal: Option<u8> = None;

    let flush = |list: &mut Vec<WindowsWifiNetwork>,
                 ssid: &mut Option<String>,
                 secure: bool,
                 signal: Option<u8>| {
        let Some(name) = ssid.take() else {
            return;
        };
        let name = name.trim().to_owned();
        if name.is_empty() {
            return;
        }
        let active = connected_ssid.is_some_and(|c| c == name);
        let is_known = known.contains(&name);
        match list.iter_mut().find(|n| n.ssid == name) {
            Some(existing) => {
                existing.active |= active;
                existing.secure |= secure;
                existing.known |= is_known;
                if signal > existing.signal {
                    existing.signal = signal;
                }
            }
            None => list.push(WindowsWifiNetwork {
                ssid: name,
                signal,
                secure,
                active,
                known: is_known,
            }),
        }
    };

    for line in output.lines() {
        let trimmed = line.trim();
        let Some((raw_key, raw_val)) = trimmed.split_once(':') else {
            continue;
        };
        let key = raw_key.trim().to_ascii_lowercase();
        let val = raw_val.trim();

        // Novo bloco: "SSID 1 : MinhaRede" (ignora "BSSID 1 : ...")
        if key.starts_with("ssid ") {
            flush(
                &mut by_ssid,
                &mut current_ssid,
                current_secure,
                current_best_signal,
            );
            current_ssid = Some(val.to_owned());
            current_secure = true;
            current_best_signal = None;
            continue;
        }

        if current_ssid.is_none() {
            continue;
        }

        // Autenticação: "Authentication : Open" / "Autenticação : Aberta"
        if key.starts_with("authentication") || key.starts_with("autentica") {
            let v = val.to_ascii_lowercase();
            current_secure = !(v == "open" || v == "aberta" || v == "aberto");
            continue;
        }

        // Sinal: "Signal : 85%" / "Sinal : 85%"
        if key == "signal" || key == "sinal" {
            let digits = val.trim_end_matches('%').trim();
            if let Ok(pct) = digits.parse::<u8>() {
                if pct <= 100 && Some(pct) > current_best_signal {
                    current_best_signal = Some(pct);
                }
            }
        }
    }

    flush(
        &mut by_ssid,
        &mut current_ssid,
        current_secure,
        current_best_signal,
    );

    by_ssid.sort_by(|a, b| {
        b.active
            .cmp(&a.active)
            .then(b.signal.unwrap_or(0).cmp(&a.signal.unwrap_or(0)))
            .then(
                a.ssid
                    .to_ascii_lowercase()
                    .cmp(&b.ssid.to_ascii_lowercase()),
            )
    });
    by_ssid.truncate(MAX_WIFI_NETWORKS);
    by_ssid
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::{
        os::windows::process::CommandExt,
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    use windows::Win32::{
        Foundation::ERROR_SUCCESS,
        NetworkManagement::{
            IpHelper::{FreeMibTable, GetBestInterface, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2},
            Ndis::IfOperStatusUp,
        },
    };

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const QUICK_TIMEOUT: Duration = Duration::from_secs(5);

    fn wide_text(value: &[u16]) -> String {
        let len = value.iter().position(|&c| c == 0).unwrap_or(value.len());
        String::from_utf16_lossy(&value[..len]).trim().to_owned()
    }

    fn run_netsh(args: &[&str], timeout: Duration) -> Result<String, String> {
        use std::io::Read;

        let mut child = Command::new("netsh")
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("netsh: {e}"))?;

        // Drena stdout e stderr concorrentemente: o buffer padrão de anonymous
        // pipe no Windows é 4 KB e `netsh wlan show networks mode=bssid` passa
        // disso facilmente, travando `WriteFile` se ninguém ler antes de `wait`.
        let stdout_reader = child.stdout.take().map(|mut out| {
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let _ = out.read_to_end(&mut buf);
                buf
            })
        });
        let stderr_reader = child.stderr.take().map(|mut err| {
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let _ = err.read_to_end(&mut buf);
                buf
            })
        });

        let started = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if started.elapsed() > timeout => {
                    let _ = child.kill();
                    let _ = child.wait();
                    if let Some(handle) = stdout_reader {
                        let _ = handle.join();
                    }
                    if let Some(handle) = stderr_reader {
                        let _ = handle.join();
                    }
                    return Err(format!("netsh não respondeu em {}s.", timeout.as_secs()));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(25)),
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    if let Some(handle) = stdout_reader {
                        let _ = handle.join();
                    }
                    if let Some(handle) = stderr_reader {
                        let _ = handle.join();
                    }
                    return Err(e.to_string());
                }
            }
        };

        let stdout_bytes = stdout_reader
            .and_then(|h| h.join().ok())
            .unwrap_or_default();
        let stderr_bytes = stderr_reader
            .and_then(|h| h.join().ok())
            .unwrap_or_default();

        let stdout = String::from_utf8_lossy(&stdout_bytes).into_owned();
        if status.success() {
            return Ok(stdout);
        }
        let stderr = String::from_utf8_lossy(&stderr_bytes);
        let detail = stderr.trim();
        let fallback = stdout.trim();
        Err(if !detail.is_empty() {
            detail.to_owned()
        } else if !fallback.is_empty() {
            fallback.to_owned()
        } else {
            format!("netsh terminou com {status}.")
        })
    }

    fn primary_interface_index() -> Option<u32> {
        let mut index = 0u32;
        // 1.1.1.1 em network byte order (IPAddr é u32 em big-endian/in_addr).
        let dest = u32::from_ne_bytes([1, 1, 1, 1]);
        let status = unsafe { GetBestInterface(dest, &mut index) };
        if status == 0 && index != 0 {
            Some(index)
        } else {
            None
        }
    }

    fn active_connections(
        wlan: &WlanInterfaceInfo,
    ) -> Result<Vec<WindowsNetworkConnection>, String> {
        let primary_idx = primary_interface_index();
        let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        if unsafe { GetIfTable2(&mut table) } != ERROR_SUCCESS || table.is_null() {
            return Err("A pilha de rede do Windows não expôs as interfaces ativas.".to_owned());
        }

        let mut list = Vec::new();
        unsafe {
            let entries = (*table).NumEntries as usize;
            let rows = std::slice::from_raw_parts(
                std::ptr::addr_of!((*table).Table).cast::<MIB_IF_ROW2>(),
                entries,
            );
            for row in rows {
                if row.OperStatus != IfOperStatusUp {
                    continue;
                }
                let alias = wide_text(&row.Alias);
                let description = wide_text(&row.Description);
                if alias.is_empty() && description.is_empty() {
                    continue;
                }
                let hardware = row.InterfaceAndOperStatusFlags._bitfield & 0x01 != 0;
                let Some(kind) = classify_windows_adapter(row.Type, &alias, &description, hardware)
                else {
                    continue;
                };
                let device = if alias.is_empty() {
                    description.clone()
                } else {
                    alias.clone()
                };
                let name = if kind == "wifi" {
                    wlan.connected_ssid
                        .clone()
                        .unwrap_or_else(|| device.clone())
                } else if !alias.is_empty() {
                    alias
                } else {
                    description
                };
                list.push(WindowsNetworkConnection {
                    name,
                    kind: kind.to_owned(),
                    device,
                    primary: primary_idx.is_some_and(|idx| idx == row.InterfaceIndex),
                });
            }
            FreeMibTable(table as *const core::ffi::c_void);
        }

        list.sort_by_key(|c| !c.primary);
        Ok(list)
    }

    pub fn network_status(_rescan: bool) -> WindowsNetworkStatus {
        let wlan = run_netsh(&["wlan", "show", "interfaces"], QUICK_TIMEOUT)
            .map(|out| parse_wlan_interfaces(&out))
            .unwrap_or_default();

        let connections = match active_connections(&wlan) {
            Ok(list) => list,
            Err(reason) => {
                return WindowsNetworkStatus {
                    available: false,
                    unavailable_reason: Some(reason),
                    can_open_settings: true,
                    can_open_wifi_settings: true,
                    can_open_wired_settings: true,
                    can_open_adapter_options: true,
                    ..Default::default()
                };
            }
        };

        let networks = if wlan.has_hardware && wlan.radio_enabled == Some(true) {
            let known = run_netsh(&["wlan", "show", "profiles"], QUICK_TIMEOUT)
                .map(|out| parse_wlan_profiles(&out))
                .unwrap_or_default();
            run_netsh(&["wlan", "show", "networks", "mode=bssid"], QUICK_TIMEOUT)
                .map(|out| parse_wlan_networks(&out, wlan.connected_ssid.as_deref(), &known))
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        WindowsNetworkStatus {
            available: true,
            unavailable_reason: None,
            connections,
            wifi_hardware: wlan.has_hardware,
            wifi_enabled: wlan.radio_enabled,
            networks,
            can_open_settings: true,
            can_open_wifi_settings: true,
            can_open_wired_settings: true,
            can_open_adapter_options: true,
        }
    }

    pub fn connect_wifi(ssid: &str) -> Result<(), String> {
        if !valid_ssid(ssid) {
            return Err("Nome de rede inválido.".to_owned());
        }
        let known = run_netsh(&["wlan", "show", "profiles"], QUICK_TIMEOUT)
            .map(|out| parse_wlan_profiles(&out))
            .unwrap_or_default();

        if known.contains(ssid) {
            let name_arg = format!("name={ssid}");
            run_netsh(&["wlan", "connect", &name_arg], QUICK_TIMEOUT)
                .map(|_| ())
                .map_err(|err| format!("Não foi possível conectar em \"{ssid}\": {err}"))
        } else {
            // Rede sem perfil salvo: abre o seletor nativo do Windows para digitar a senha.
            tauri_plugin_opener::open_url("ms-availablenetworks:", None::<&str>)
                .or_else(|_| {
                    tauri_plugin_opener::open_url("ms-settings:network-wifi", None::<&str>)
                })
                .map_err(|err| {
                    format!("Não foi possível abrir o seletor de Wi-Fi do Windows: {err}")
                })
        }
    }

    pub fn set_wifi_enabled(enabled: bool) -> Result<(), String> {
        let iface = run_netsh(&["wlan", "show", "interfaces"], QUICK_TIMEOUT)
            .ok()
            .and_then(|out| parse_wlan_interfaces(&out).interface_name)
            .unwrap_or_else(|| "Wi-Fi".to_owned());
        let name_arg = format!("name={iface}");
        let admin_arg = if enabled {
            "admin=enabled"
        } else {
            "admin=disabled"
        };
        run_netsh(&["interface", "set", "interface", &name_arg, admin_arg], QUICK_TIMEOUT)
            .map(|_| ())
            .map_err(|_| {
                "O Windows exige permissão de administrador para alternar o adaptador Wi-Fi. Use o botão Wi-Fi abaixo para alternar nas Configurações."
                    .to_owned()
            })
    }

    pub fn open_network_settings(section: Option<&str>) -> Result<(), String> {
        match section.unwrap_or("status") {
            "adapter" => Command::new("control.exe")
                .arg("ncpa.cpl")
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .map(|_| ())
                .map_err(|e| {
                    format!(
                        "Não foi possível abrir as opções avançadas do adaptador (ncpa.cpl): {e}"
                    )
                }),
            "ethernet" => {
                tauri_plugin_opener::open_url("ms-settings:network-ethernet", None::<&str>).map_err(
                    |e| format!("Não foi possível abrir configurações de rede cabeada: {e}"),
                )
            }
            "wifi" => tauri_plugin_opener::open_url("ms-settings:network-wifi", None::<&str>)
                .map_err(|e| format!("Não foi possível abrir configurações de Wi-Fi: {e}")),
            "advanced" => {
                tauri_plugin_opener::open_url("ms-settings:network-advancedsettings", None::<&str>)
                    .map_err(|e| {
                        format!("Não foi possível abrir configurações avançadas de rede: {e}")
                    })
            }
            _ => tauri_plugin_opener::open_url("ms-settings:network-status", None::<&str>)
                .map_err(|e| format!("Não foi possível abrir configurações de rede: {e}")),
        }
    }
}

#[cfg(windows)]
pub use platform::{connect_wifi, network_status, open_network_settings, set_wifi_enabled};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pt_br_wlan_interfaces() {
        let sample = "\
Há 1 interface no sistema:

    Nome                   : Wi-Fi
    Descrição              : Intel(R) Wi-Fi 6 AX201 160MHz
    Estado                 : conectado
    SSID                   : Casa-5G
    Status do rádio        : Hardware Ligado
                             Software Ligado
";
        let info = parse_wlan_interfaces(sample);
        assert!(info.has_hardware);
        assert_eq!(info.interface_name.as_deref(), Some("Wi-Fi"));
        assert_eq!(info.connected_ssid.as_deref(), Some("Casa-5G"));
        assert_eq!(info.radio_enabled, Some(true));
    }

    #[test]
    fn parses_pt_br_wlan_interfaces_radio_off_in_cp850() {
        // `netsh` emite em CP850 (chcp 850): "á" é 0xA0, byte inválido em UTF-8,
        // que `from_utf8_lossy` em `run_netsh` entrega como U+FFFD na chave.
        let raw: &[u8] = b"H\xa0 1 interface no sistema:\n\n    Nome                   : Wi-Fi\n    Estado                 : desconectado\n    Status do r\xa0dio        : Hardware Desligado\n                             Software Desligado\n";
        let sample = String::from_utf8_lossy(raw);
        let info = parse_wlan_interfaces(&sample);
        assert!(info.has_hardware);
        assert_eq!(info.interface_name.as_deref(), Some("Wi-Fi"));
        assert_eq!(info.connected_ssid, None);
        assert_eq!(info.radio_enabled, Some(false));
    }

    #[test]
    fn parses_en_us_wlan_interfaces_radio_off() {
        let sample = "\
There is 1 interface on the system:

    Name                   : Wi-Fi
    State                  : disconnected
    Radio status           : Hardware On
                             Software Off
";
        let info = parse_wlan_interfaces(sample);
        assert!(info.has_hardware);
        assert_eq!(info.connected_ssid, None);
        assert_eq!(info.radio_enabled, Some(false));
    }

    #[test]
    fn detects_missing_wireless_hardware() {
        assert!(
            !parse_wlan_interfaces("There is no wireless interface on the system.").has_hardware
        );
        assert!(!parse_wlan_interfaces("Não há interface sem fio no sistema.").has_hardware);
    }

    #[test]
    fn parses_profiles_and_networks_bilingual() {
        let profiles = "\
Perfis na interface Wi-Fi:

Perfis de política de grupo (somente leitura)
---------------------------------
    <Nenhum>

Perfis de usuário
-------------
    Todos os Perfis de Usuários: Casa-5G
    All User Profile     : Escritorio
";
        let known = parse_wlan_profiles(profiles);
        assert!(known.contains("Casa-5G"));
        assert!(known.contains("Escritorio"));

        let networks = "\
SSID 1 : Casa-5G
    Tipo de rede            : Infraestrutura
    Autenticação            : WPA2-Pessoal
    BSSID 1                 : aa:bb:cc:dd:ee:01
         Sinal              : 62%
    BSSID 2                 : aa:bb:cc:dd:ee:02
         Sinal              : 88%

SSID 2 : Cafe-Livre
    Authentication          : Open
    BSSID 1                 : 11:22:33:44:55:66
         Signal             : 50%

SSID 3 :
    Authentication          : WPA2-Personal
";
        let list = parse_wlan_networks(networks, Some("Casa-5G"), &known);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].ssid, "Casa-5G");
        assert!(list[0].active && list[0].known && list[0].secure);
        assert_eq!(list[0].signal, Some(88));
        assert_eq!(list[1].ssid, "Cafe-Livre");
        assert!(!list[1].active && !list[1].known && !list[1].secure);
        assert_eq!(list[1].signal, Some(50));
    }

    #[test]
    fn classifies_adapters_and_skips_virtual_switches() {
        assert_eq!(
            classify_windows_adapter(6, "Ethernet", "Realtek PCIe GbE", true),
            Some("ethernet")
        );
        assert_eq!(
            classify_windows_adapter(71, "Wi-Fi", "Intel Wi-Fi 6", true),
            Some("wifi")
        );
        assert_eq!(
            classify_windows_adapter(53, "Tailscale", "Tailscale Tunnel", false),
            Some("vpn")
        );
        assert_eq!(
            classify_windows_adapter(6, "vEthernet (WSL)", "Hyper-V Virtual Ethernet", true),
            None
        );
        assert_eq!(
            classify_windows_adapter(24, "Loopback", "Software Loopback", false),
            None
        );
    }
}
