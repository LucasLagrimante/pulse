//! Controles do sistema na Barra Superior do Linux, no lugar dos applets do
//! painel nativo que o Pulse esconde:
//!
//! - **Energia**: bloquear, suspender e o diálogo do próprio desktop para
//!   reiniciar/desligar/encerrar sessão (KDE `org.kde.LogoutPrompt`, GNOME
//!   `gnome-session-quit`). O Pulse nunca desliga direto: quem confirma é o SO.
//! - **Rede**: conexões ativas (Wi-Fi, cabo, VPN), redes Wi-Fi visíveis e troca de
//!   rede pelo NetworkManager (`nmcli`). Senha de rede nova é pedida pelo agente de
//!   segredos do desktop (plasma-nm / GNOME), nunca passa pela linha de comando.
//! - **Brilho**: tela interna do notebook. Lê `/sys/class/backlight` e grava pelo
//!   `logind` (`Session.SetBrightness`), que não exige root.

use serde::Serialize;
use std::{
    collections::HashMap,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const QUICK_TIMEOUT: Duration = Duration::from_secs(5);
const RESCAN_TIMEOUT: Duration = Duration::from_secs(15);
/// Conectar numa rede nova espera a pessoa digitar a senha no diálogo do desktop.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_WIFI_NETWORKS: usize = 15;

// ---------------------------------------------------------------- processos

fn command_exists(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(program).is_file()))
}

fn run(program: &str, args: &[&str], timeout: Duration) -> Result<String, String> {
    let mut child = Command::new(program)
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{program}: {e}"))?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let output = child.wait_with_output().map_err(|e| e.to_string())?;
                let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
                if status.success() {
                    return Ok(stdout);
                }
                let stderr = String::from_utf8_lossy(&output.stderr);
                let detail = stderr.trim();
                return Err(if detail.is_empty() {
                    format!("{program} terminou com {status}.")
                } else {
                    detail.to_owned()
                });
            }
            Ok(None) if started.elapsed() > timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "{program} não respondeu em {}s.",
                    timeout.as_secs()
                ));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(25)),
            Err(e) => return Err(e.to_string()),
        }
    }
}

fn spawn_detached(program: &str, args: &[&str]) -> Result<(), String> {
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("{program}: {e}"))
}

fn session_call(dest: &str, path: &str, iface: &str, method: &str) -> Result<(), String> {
    let conn = zbus::blocking::Connection::session().map_err(|e| e.to_string())?;
    conn.call_method(Some(dest), path, Some(iface), method, &())
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn is_kde() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP")
        .map(|v| v.to_ascii_uppercase().contains("KDE"))
        .unwrap_or(false)
}

/// Nome do painel nativo, para o item "Restaurar …" do menu do Pulse.
pub fn native_panel_label() -> &'static str {
    if is_kde() {
        "Restaurar painel do Plasma e desligar Pulse Shell"
    } else {
        "Restaurar painel do sistema e desligar Pulse Shell"
    }
}

// ---------------------------------------------------------------- energia

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerAction {
    Lock,
    Suspend,
    Logout,
    Restart,
    Shutdown,
}

impl PowerAction {
    fn kde_prompt(self) -> Option<&'static str> {
        match self {
            Self::Logout => Some("promptLogout"),
            Self::Restart => Some("promptReboot"),
            Self::Shutdown => Some("promptShutDown"),
            Self::Lock | Self::Suspend => None,
        }
    }

    fn gnome_flag(self) -> Option<&'static str> {
        match self {
            Self::Logout => Some("--logout"),
            Self::Restart => Some("--reboot"),
            Self::Shutdown => Some("--power-off"),
            Self::Lock | Self::Suspend => None,
        }
    }
}

/// Executa a ação. Reiniciar/desligar/sair sempre abrem o diálogo do desktop.
pub fn power(action: PowerAction) -> Result<(), String> {
    match action {
        PowerAction::Lock => session_call(
            "org.freedesktop.ScreenSaver",
            "/ScreenSaver",
            "org.freedesktop.ScreenSaver",
            "Lock",
        )
        .or_else(|_| run("loginctl", &["lock-session"], QUICK_TIMEOUT).map(|_| ())),
        PowerAction::Suspend => run("systemctl", &["suspend"], QUICK_TIMEOUT).map(|_| ()),
        PowerAction::Logout | PowerAction::Restart | PowerAction::Shutdown => {
            let mut errors = Vec::new();
            if let Some(method) = action.kde_prompt() {
                match session_call(
                    "org.kde.LogoutPrompt",
                    "/LogoutPrompt",
                    "org.kde.LogoutPrompt",
                    method,
                ) {
                    Ok(()) => return Ok(()),
                    Err(err) => errors.push(err),
                }
            }
            if let Some(flag) = action.gnome_flag() {
                if command_exists("gnome-session-quit") {
                    return spawn_detached("gnome-session-quit", &[flag]);
                }
            }
            errors.push("o desktop não expõe um diálogo de energia (KDE ou GNOME)".to_owned());
            Err(format!(
                "Não foi possível abrir o diálogo de energia: {}",
                errors.join("; ")
            ))
        }
    }
}

// ---------------------------------------------------------------- rede

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkConnection {
    pub name: String,
    /// `wifi`, `ethernet`, `vpn` ou `mobile`.
    pub kind: String,
    pub device: String,
    /// Interface da rota padrão de menor métrica: é por ela que o tráfego sai.
    pub primary: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WifiNetwork {
    pub ssid: String,
    pub signal: Option<u8>,
    pub secure: bool,
    pub active: bool,
    /// Já existe perfil salvo: conecta sem pedir senha.
    pub known: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkStatus {
    pub available: bool,
    pub unavailable_reason: Option<String>,
    pub connections: Vec<NetworkConnection>,
    pub wifi_hardware: bool,
    pub wifi_enabled: Option<bool>,
    pub networks: Vec<WifiNetwork>,
    pub can_open_settings: bool,
    pub can_open_wifi_settings: bool,
    pub can_open_wired_settings: bool,
    pub can_open_adapter_options: bool,
}

/// Divide uma linha `nmcli -t` respeitando `\:` e `\\`.
pub fn split_terse(line: &str) -> Vec<String> {
    let mut fields = vec![String::new()];
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                let next = chars.next();
                if let (Some(field), Some(next)) = (fields.last_mut(), next) {
                    field.push(next);
                }
            }
            ':' => fields.push(String::new()),
            _ => {
                if let Some(field) = fields.last_mut() {
                    field.push(c);
                }
            }
        }
    }
    fields
}

pub fn connection_kind(nm_type: &str) -> Option<&'static str> {
    match nm_type {
        "802-11-wireless" | "wifi" => Some("wifi"),
        "802-3-ethernet" | "ethernet" => Some("ethernet"),
        "vpn" | "wireguard" => Some("vpn"),
        "gsm" | "cdma" => Some("mobile"),
        // bridge (docker), loopback, tun e afins não são "a conexão" da pessoa.
        _ => None,
    }
}

/// Interface da rota padrão IPv4 de menor métrica (`/proc/net/route`).
pub fn primary_interface(route_table: &str) -> Option<String> {
    route_table
        .lines()
        .skip(1)
        .filter_map(|line| {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() < 8 || cols[1] != "00000000" || cols[7] != "00000000" {
                return None;
            }
            let flags = u32::from_str_radix(cols[3], 16).ok()?;
            // RTF_UP
            if flags & 0x1 == 0 {
                return None;
            }
            let metric: u32 = cols[6].parse().ok()?;
            Some((metric, cols[0].to_owned()))
        })
        .min_by_key(|(metric, _)| *metric)
        .map(|(_, iface)| iface)
}

pub fn parse_active_connections(output: &str, primary: Option<&str>) -> Vec<NetworkConnection> {
    let mut list: Vec<NetworkConnection> = output
        .lines()
        .filter_map(|line| {
            let f = split_terse(line);
            if f.len() < 3 {
                return None;
            }
            let kind = connection_kind(&f[1])?;
            Some(NetworkConnection {
                name: f[0].clone(),
                kind: kind.to_owned(),
                device: f[2].clone(),
                primary: primary.is_some_and(|p| p == f[2]),
            })
        })
        .collect();
    list.sort_by_key(|c| !c.primary);
    list
}

/// `IN-USE,SSID,SIGNAL,SECURITY`. Agrupa pontos de acesso do mesmo SSID.
pub fn parse_wifi_list(output: &str, known: &HashMap<String, String>) -> Vec<WifiNetwork> {
    let mut by_ssid: Vec<WifiNetwork> = Vec::new();
    for line in output.lines() {
        let f = split_terse(line);
        if f.len() < 4 {
            continue;
        }
        let ssid = f[1].trim_end().to_owned();
        if ssid.is_empty() {
            continue;
        }
        let signal = f[2].trim().parse::<u8>().ok().filter(|s| *s <= 100);
        let security = f[3].trim();
        let network = WifiNetwork {
            known: known.contains_key(&ssid),
            ssid,
            signal,
            secure: !security.is_empty() && security != "--",
            active: f[0].trim() == "*",
        };
        match by_ssid.iter_mut().find(|n| n.ssid == network.ssid) {
            Some(existing) => {
                existing.active |= network.active;
                existing.secure |= network.secure;
                if network.signal > existing.signal {
                    existing.signal = network.signal;
                }
            }
            None => by_ssid.push(network),
        }
    }
    by_ssid.sort_by(|a, b| {
        b.active
            .cmp(&a.active)
            .then(b.signal.unwrap_or(0).cmp(&a.signal.unwrap_or(0)))
    });
    by_ssid.truncate(MAX_WIFI_NETWORKS);
    by_ssid
}

/// SSID de perfil salvo → UUID do perfil.
fn known_wifi_profiles() -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Ok(list) = run(
        "nmcli",
        &["-t", "-f", "UUID,TYPE", "connection", "show"],
        QUICK_TIMEOUT,
    ) else {
        return map;
    };
    for line in list.lines() {
        let f = split_terse(line);
        if f.len() < 2 || connection_kind(&f[1]) != Some("wifi") {
            continue;
        }
        if let Ok(ssid) = run(
            "nmcli",
            &[
                "-g",
                "802-11-wireless.ssid",
                "connection",
                "show",
                "uuid",
                &f[0],
            ],
            QUICK_TIMEOUT,
        ) {
            let ssid = ssid.trim().to_owned();
            if !ssid.is_empty() {
                map.entry(ssid).or_insert_with(|| f[0].clone());
            }
        }
    }
    map
}

fn settings_tool() -> Option<(&'static str, &'static [&'static str])> {
    const TOOLS: [(&str, &[&str]); 6] = [
        ("kcmshell6", &["kcm_networkmanagement"]),
        ("kcmshell5", &["kcm_networkmanagement"]),
        ("systemsettings", &["kcm_networkmanagement"]),
        ("gnome-control-center", &["network"]),
        ("nm-connection-editor", &[]),
        ("cinnamon-settings", &["network"]),
    ];
    TOOLS
        .into_iter()
        .find(|(program, _)| command_exists(program))
}

pub fn open_network_settings() -> Result<(), String> {
    let (program, args) = settings_tool()
        .ok_or_else(|| "Nenhuma tela de configuração de rede encontrada no sistema.".to_owned())?;
    spawn_detached(program, args)
}

pub fn network_status(rescan: bool) -> NetworkStatus {
    let can_open_settings = settings_tool().is_some();
    if !command_exists("nmcli") {
        return NetworkStatus {
            unavailable_reason: Some(
                "NetworkManager (nmcli) não encontrado: o Pulse não consegue listar as conexões."
                    .to_owned(),
            ),
            can_open_settings,
            ..Default::default()
        };
    }
    let primary = std::fs::read_to_string("/proc/net/route")
        .ok()
        .and_then(|table| primary_interface(&table));
    let active = match run(
        "nmcli",
        &[
            "-t",
            "-f",
            "NAME,TYPE,DEVICE",
            "connection",
            "show",
            "--active",
        ],
        QUICK_TIMEOUT,
    ) {
        Ok(out) => out,
        Err(err) => {
            return NetworkStatus {
                unavailable_reason: Some(format!("NetworkManager não respondeu: {err}")),
                can_open_settings,
                ..Default::default()
            }
        }
    };
    let wifi_hardware = run("nmcli", &["-t", "-f", "TYPE", "device"], QUICK_TIMEOUT)
        .map(|out| out.lines().any(|l| l.trim() == "wifi"))
        .unwrap_or(false);
    let wifi_enabled = if wifi_hardware {
        run("nmcli", &["radio", "wifi"], QUICK_TIMEOUT)
            .ok()
            .and_then(|out| match out.trim() {
                "enabled" => Some(true),
                "disabled" => Some(false),
                _ => None,
            })
    } else {
        None
    };
    let networks = if wifi_enabled == Some(true) {
        let known = known_wifi_profiles();
        let (flag, timeout) = if rescan {
            ("yes", RESCAN_TIMEOUT)
        } else {
            ("no", QUICK_TIMEOUT)
        };
        run(
            "nmcli",
            &[
                "-t",
                "-f",
                "IN-USE,SSID,SIGNAL,SECURITY",
                "device",
                "wifi",
                "list",
                "--rescan",
                flag,
            ],
            timeout,
        )
        .map(|out| parse_wifi_list(&out, &known))
        .unwrap_or_default()
    } else {
        Vec::new()
    };
    NetworkStatus {
        available: true,
        unavailable_reason: None,
        connections: parse_active_connections(&active, primary.as_deref()),
        wifi_hardware,
        wifi_enabled,
        networks,
        can_open_settings,
        can_open_wifi_settings: false,
        can_open_wired_settings: false,
        can_open_adapter_options: false,
    }
}

pub fn valid_ssid(ssid: &str) -> bool {
    !ssid.trim().is_empty() && ssid.len() <= 32 && !ssid.chars().any(char::is_control)
}

/// Conecta: perfil salvo sobe direto; rede nova pede a senha pelo agente do desktop.
pub fn connect_wifi(ssid: &str) -> Result<(), String> {
    if !valid_ssid(ssid) {
        return Err("Nome de rede inválido.".to_owned());
    }
    let known = known_wifi_profiles();
    let result = match known.get(ssid) {
        Some(uuid) => run(
            "nmcli",
            &["connection", "up", "uuid", uuid],
            CONNECT_TIMEOUT,
        ),
        None => run(
            "nmcli",
            &["device", "wifi", "connect", ssid],
            CONNECT_TIMEOUT,
        ),
    };
    result
        .map(|_| ())
        .map_err(|err| format!("Não foi possível conectar em \"{ssid}\": {err}"))
}

pub fn set_wifi_enabled(enabled: bool) -> Result<(), String> {
    run(
        "nmcli",
        &["radio", "wifi", if enabled { "on" } else { "off" }],
        QUICK_TIMEOUT,
    )
    .map(|_| ())
}

// ---------------------------------------------------------------- brilho

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backlight {
    pub name: String,
    pub current: u32,
    pub max: u32,
}

fn type_rank(kind: &str) -> u8 {
    match kind.trim() {
        "firmware" => 0,
        "platform" => 1,
        _ => 2,
    }
}

fn read_u32(path: &Path) -> Option<u32> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// Backlight da tela interna ligada. Com a tampa fechada o conector fica
/// `disabled` e o controle some, em vez de mexer numa tela apagada.
pub fn find_backlight() -> Option<Backlight> {
    let entries = std::fs::read_dir("/sys/class/backlight").ok()?;
    let mut best: Option<(u8, Backlight)> = None;
    for entry in entries.flatten() {
        let path = entry.path();
        let enabled = std::fs::read_to_string(path.join("device/enabled"))
            .map(|v| v.trim() != "disabled")
            .unwrap_or(true);
        if !enabled {
            continue;
        }
        let (Some(current), Some(max)) = (
            read_u32(&path.join("brightness")),
            read_u32(&path.join("max_brightness")),
        ) else {
            continue;
        };
        if max == 0 {
            continue;
        }
        let rank = type_rank(&std::fs::read_to_string(path.join("type")).unwrap_or_default());
        let candidate = Backlight {
            name: entry.file_name().to_string_lossy().into_owned(),
            current,
            max,
        };
        if best.as_ref().is_none_or(|(r, _)| rank < *r) {
            best = Some((rank, candidate));
        }
    }
    best.map(|(_, b)| b)
}

pub fn brightness_percent(current: u32, max: u32) -> Option<f64> {
    (max > 0).then(|| (f64::from(current.min(max)) * 100.0 / f64::from(max)).round())
}

/// Valor bruto para `percent`. Nunca zero: tela preta sem volta pelo mouse.
pub fn raw_for_percent(percent: f64, max: u32) -> u32 {
    let pct = if percent.is_finite() {
        percent.clamp(1.0, 100.0)
    } else {
        100.0
    };
    ((pct / 100.0 * f64::from(max)).round() as u32).clamp(1, max.max(1))
}

pub fn set_brightness(percent: f64) -> Result<f64, String> {
    let backlight =
        find_backlight().ok_or_else(|| "Nenhuma tela interna com brilho ajustável.".to_owned())?;
    let value = raw_for_percent(percent, backlight.max);
    let conn = zbus::blocking::Connection::system().map_err(|e| e.to_string())?;
    conn.call_method(
        Some("org.freedesktop.login1"),
        "/org/freedesktop/login1/session/auto",
        Some("org.freedesktop.login1.Session"),
        "SetBrightness",
        &("backlight", backlight.name.as_str(), value),
    )
    .map_err(|e| format!("O logind recusou o ajuste de brilho: {e}"))?;
    Ok(brightness_percent(value, backlight.max).unwrap_or(percent))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terse_lines_respect_escaped_colons() {
        assert_eq!(
            split_terse(r"Rede\: casa:802-11-wireless:wlan0"),
            vec!["Rede: casa", "802-11-wireless", "wlan0"]
        );
        assert_eq!(split_terse(r"a\\b:"), vec![r"a\b", ""]);
    }

    #[test]
    fn primary_interface_is_the_lowest_metric_default_route() {
        let table =
            "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\tMTU\tWindow\tIRTT\n\
            wlp0s20f3\t00000000\t0102A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0\n\
            enp4s0\t00000000\t0102A8C0\t0003\t0\t0\t100\t00000000\t0\t0\t0\n\
            enp4s0\t0002A8C0\t00000000\t0001\t0\t0\t100\t00FFFFFF\t0\t0\t0\n";
        assert_eq!(primary_interface(table).as_deref(), Some("enp4s0"));
        assert_eq!(primary_interface("Iface\tDestination\n"), None);
    }

    #[test]
    fn active_connections_skip_bridges_and_put_primary_first() {
        let out = "Lucas-PLUS:802-11-wireless:wlp0s20f3\n\
            Conexão cabeada 1:802-3-ethernet:enp4s0\n\
            docker0:bridge:docker0\n\
            lo:loopback:lo\n";
        let list = parse_active_connections(out, Some("enp4s0"));
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].kind, "ethernet");
        assert!(list[0].primary);
        assert_eq!(list[1].kind, "wifi");
        assert!(!list[1].primary);
    }

    #[test]
    fn wifi_list_groups_access_points_and_marks_known() {
        let out = " :Casa:62:WPA2\n*:Casa:79:WPA2\n :Aberta:40:\n :::\n :Fraca:5:WPA1 WPA2\n";
        let known = HashMap::from([("Casa".to_owned(), "uuid".to_owned())]);
        let list = parse_wifi_list(out, &known);
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].ssid, "Casa");
        assert!(list[0].active && list[0].known && list[0].secure);
        assert_eq!(list[0].signal, Some(79));
        assert_eq!(list[1].ssid, "Aberta");
        assert!(!list[1].secure && !list[1].known);
    }

    #[test]
    fn ssid_validation_rejects_empty_long_and_control_chars() {
        assert!(valid_ssid("Lucas-PLUS"));
        assert!(!valid_ssid("  "));
        assert!(!valid_ssid(&"x".repeat(33)));
        assert!(!valid_ssid("a\nb"));
    }

    #[test]
    fn brightness_never_reaches_zero_and_rounds() {
        assert_eq!(brightness_percent(28800, 96000), Some(30.0));
        assert_eq!(brightness_percent(5, 0), None);
        assert_eq!(raw_for_percent(0.0, 96000), 960);
        assert_eq!(raw_for_percent(50.0, 96000), 48000);
        assert_eq!(raw_for_percent(150.0, 96000), 96000);
        assert_eq!(raw_for_percent(f64::NAN, 10), 10);
        assert_eq!(raw_for_percent(1.0, 10), 1);
    }

    #[test]
    fn power_dialogs_map_to_desktop_prompts() {
        assert_eq!(PowerAction::Shutdown.kde_prompt(), Some("promptShutDown"));
        assert_eq!(PowerAction::Restart.gnome_flag(), Some("--reboot"));
        assert_eq!(PowerAction::Lock.kde_prompt(), None);
    }
}
