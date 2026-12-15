//! "Iniciar com o sistema" do próprio Pulse.
//!
//! - Windows: valor `Pulse` em `HKCU\...\Run` + estado em `StartupApproved`.
//! - Linux: `~/.config/autostart/pulse.desktop` (XDG Autostart). Desativar grava
//!   `Hidden=true` e mantém o `Exec`, no mesmo espírito do `StartupApproved`.
//! - macOS: LaunchAgent em `~/Library/LaunchAgents/com.lagri.pulse.plist`
//!   (implementado, não testado em hardware).

use serde::Serialize;
use std::env;

#[cfg(windows)]
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(windows)]
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(windows)]
const APPROVED_KEY: &str =
    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
#[cfg(windows)]
const VALUE_NAME: &str = "Pulse";

/// Argumento que faz o Pulse abrir direto na bandeja.
const MINIMIZED_ARG: &str = "--minimized-to-tray";

/// Arquivo XDG Autostart do Pulse (o inventário de inicialização o reconhece
/// como "gerenciado pela Visão geral").
#[cfg(target_os = "linux")]
pub const AUTOSTART_FILE_NAME: &str = "pulse.desktop";

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StartupRegistration {
    pub enabled: bool,
    pub command: Option<String>,
}

#[cfg(any(windows, test))]
fn command_value(executable: &str) -> String {
    format!("\"{executable}\" {MINIMIZED_ARG}")
}

#[cfg(windows)]
fn startup_approved_hex(enabled: bool) -> String {
    if enabled {
        return "020000000000000000000000".to_owned();
    }

    // StartupApproved armazena o FILETIME em little-endian depois do estado.
    // Mantemos o valor Run intacto para que o Windows e o usuário possam
    // reativá-lo sem reconstruir a linha de comando.
    let filetime = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| {
            elapsed
                .as_secs()
                .saturating_add(11_644_473_600)
                .saturating_mul(10_000_000)
        })
        .unwrap_or(0);
    let mut bytes = vec![0x03, 0x00, 0x00, 0x00];
    bytes.extend_from_slice(&filetime.to_le_bytes());
    bytes.iter().map(|byte| format!("{byte:02X}")).collect()
}

#[cfg(windows)]
fn is_startup_approved_enabled() -> bool {
    let output = crate::process::hidden_command("reg.exe")
        .args(["query", APPROVED_KEY, "/v", VALUE_NAME])
        .output();
    let Ok(result) = output else { return true };
    if !result.status.success() {
        return true;
    }
    let text = String::from_utf8_lossy(&result.stdout);
    text.split_whitespace()
        .find(|token| {
            token.len() >= 2
                && token.as_bytes()[0].is_ascii_hexdigit()
                && token.as_bytes()[1].is_ascii_hexdigit()
        })
        .and_then(|hex| u8::from_str_radix(&hex[..2], 16).ok())
        .map(|state| state & 1 == 0)
        .unwrap_or(true)
}

#[cfg(windows)]
fn write_startup_approved(enabled: bool) -> Result<(), String> {
    let hex = startup_approved_hex(enabled);
    let result = crate::process::hidden_command("reg.exe")
        .args([
            "add",
            APPROVED_KEY,
            "/v",
            VALUE_NAME,
            "/t",
            "REG_BINARY",
            "/d",
            &hex,
            "/f",
        ])
        .output()
        .map_err(|error| format!("Não foi possível atualizar StartupApproved: {error}"))?;
    if result.status.success() {
        Ok(())
    } else {
        Err(format!(
            "O Windows recusou a atualização de StartupApproved: {}",
            String::from_utf8_lossy(&result.stderr).trim()
        ))
    }
}

#[cfg(windows)]
fn remove_startup_approved() {
    // O estado do `StartupApproved` só existe para a entrada do `Run`: ao
    // migrar para a tarefa, um `03...` órfão desativaria a linha futura.
    let _ = crate::process::hidden_command("reg.exe")
        .args(["delete", APPROVED_KEY, "/v", VALUE_NAME, "/f"])
        .output();
}

#[cfg(windows)]
fn legacy_run_value() -> Option<String> {
    let result = crate::process::hidden_command("reg.exe")
        .args(["query", RUN_KEY, "/v", VALUE_NAME])
        .output()
        .ok()?;
    if !result.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&result.stdout).trim().to_owned())
}

#[cfg(windows)]
fn remove_legacy_run_value() {
    let _ = crate::process::hidden_command("reg.exe")
        .args(["delete", RUN_KEY, "/v", VALUE_NAME, "/f"])
        .output();
}

#[cfg(windows)]
fn register_legacy_run(executable: &str) -> Result<(), String> {
    let result = crate::process::hidden_command("reg.exe")
        .args([
            "add",
            RUN_KEY,
            "/v",
            VALUE_NAME,
            "/t",
            "REG_SZ",
            "/d",
            &command_value(executable),
            "/f",
        ])
        .output()
        .map_err(|error| format!("Não foi possível registrar a inicialização: {error}"))?;
    if result.status.success() {
        Ok(())
    } else {
        Err(format!(
            "O Windows recusou o registro de inicialização: {}",
            String::from_utf8_lossy(&result.stderr).trim()
        ))
    }
}

pub fn should_start_minimized(args: &[String]) -> bool {
    args.iter().any(|arg| arg == MINIMIZED_ARG)
}

/* ------------------------------------------------------------------ */
/* Windows: tarefa de logon (fila de inicialização)                    */
/* ------------------------------------------------------------------ */

/// Nome da tarefa no Agendador de Tarefas (o mesmo nome do valor antigo).
#[cfg(any(windows, test))]
pub const TASK_NAME: &str = "Pulse";

/// Atraso do gatilho de logon.
///
/// O `HKCU\...\Run` é percorrido pelo Explorer de forma serial, na ordem em que
/// os valores entraram na chave; com muitos apps, o último da fila só sobe
/// dezenas de segundos depois do logon. A tarefa de logon é disparada pelo
/// serviço do Agendador, antes dessa fila. Os 5 s garantem `explorer.exe` no ar
/// — a Dock reserva a `WorkArea` e esconde a barra nativa — sem devolver a
/// espera ao usuário.
#[cfg(any(windows, test))]
pub const TASK_LOGON_DELAY: &str = "PT5S";

#[cfg(any(windows, test))]
fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// XML da tarefa. Puro (sem tocar no sistema) para poder ser testado.
#[cfg(any(windows, test))]
fn task_xml(executable: &str, user: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.3" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>Pulse — inicia no logon, antes da fila de inicialização do Windows.</Description>
    <URI>\{name}</URI>
  </RegistrationInfo>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <StartWhenAvailable>true</StartWhenAvailable>
    <UseUnifiedSchedulingEngine>true</UseUnifiedSchedulingEngine>
  </Settings>
  <Triggers>
    <LogonTrigger>
      <UserId>{user}</UserId>
      <Delay>{delay}</Delay>
    </LogonTrigger>
  </Triggers>
  <Actions Context="Author">
    <Exec>
      <Command>{executable}</Command>
      <Arguments>{argument}</Arguments>
    </Exec>
  </Actions>
</Task>
"#,
        name = xml_escape(TASK_NAME),
        user = xml_escape(user),
        delay = TASK_LOGON_DELAY,
        executable = xml_escape(executable),
        argument = MINIMIZED_ARG,
    )
}

#[cfg(windows)]
fn task_query() -> Option<String> {
    let result = crate::process::hidden_command("schtasks.exe")
        .args(["/Query", "/TN", TASK_NAME, "/XML"])
        .output()
        .ok()?;
    if !result.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&result.stdout).into_owned())
}

/// `true` quando o Pulse está registrado como tarefa de logon.
#[cfg(windows)]
pub fn logon_task_registered() -> bool {
    task_query().is_some()
}

/// Linha de comando da tarefa, para exibição no inventário de inicialização.
#[cfg(windows)]
pub fn logon_task_command() -> Option<String> {
    env::current_exe()
        .ok()
        .map(|executable| command_value(&executable.to_string_lossy()))
}

#[cfg(windows)]
fn current_task_user() -> Result<String, String> {
    let user = env::var("USERNAME")
        .map_err(|_| "Não foi possível identificar o usuário do logon.".to_string())?;
    match env::var("USERDOMAIN") {
        Ok(domain) if !domain.is_empty() => Ok(format!("{domain}\\{user}")),
        _ => Ok(user),
    }
}

#[cfg(windows)]
fn task_xml_path() -> std::path::PathBuf {
    crate::storage::paths::pulse_local_dir().join("startup-task.xml")
}

#[cfg(windows)]
fn create_logon_task(executable: &str) -> Result<(), String> {
    let user = current_task_user()?;
    let xml = task_xml(executable, &user);
    let path = task_xml_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("Não foi possível preparar a pasta de dados: {error}"))?;
    }
    // `schtasks /XML` exige Unicode: UTF-16LE com BOM.
    let mut bytes = vec![0xFF, 0xFE];
    bytes.extend(xml.encode_utf16().flat_map(u16::to_le_bytes));
    std::fs::write(&path, bytes)
        .map_err(|error| format!("Não foi possível gravar o XML da tarefa: {error}"))?;

    let result = crate::process::hidden_command("schtasks.exe")
        .args(["/Create", "/TN", TASK_NAME, "/XML"])
        .arg(&path)
        .arg("/F")
        .output()
        .map_err(|error| format!("Não foi possível criar a tarefa de logon: {error}"))?;

    if result.status.success() && task_query().is_some() {
        return Ok(());
    }

    let stderr = String::from_utf8_lossy(&result.stderr).trim().to_owned();
    let detail = if stderr.is_empty() {
        String::from_utf8_lossy(&result.stdout).trim().to_owned()
    } else {
        stderr
    };
    Err(format!("O Windows recusou a tarefa de logon: {detail}"))
}

#[cfg(windows)]
fn delete_logon_task() -> Result<(), String> {
    if task_query().is_none() {
        return Ok(());
    }
    let result = crate::process::hidden_command("schtasks.exe")
        .args(["/Delete", "/TN", TASK_NAME, "/F"])
        .output()
        .map_err(|error| format!("Não foi possível remover a tarefa de logon: {error}"))?;
    if result.status.success() || task_query().is_none() {
        Ok(())
    } else {
        Err(format!(
            "O Windows recusou remover a tarefa de logon: {}",
            String::from_utf8_lossy(&result.stderr).trim()
        ))
    }
}

/// Migra o autostart antigo (`HKCU\...\Run`) para a tarefa de logon.
///
/// Silenciosa e idempotente: só age quando o valor legado existe, está
/// habilitado e a tarefa ainda não foi criada. Se a criação falhar (política de
/// grupo, por exemplo), o legado continua no lugar e nada muda para o usuário.
pub fn migrate_legacy_registration() {
    #[cfg(windows)]
    {
        if logon_task_registered() {
            return;
        }
        if legacy_run_value().is_none() {
            return;
        }
        // Respeita o "desativado no Gerenciador de Tarefas": migrar não pode
        // religar um autostart que o usuário desligou.
        if !is_startup_approved_enabled() {
            return;
        }
        let Ok(executable) = env::current_exe() else {
            return;
        };
        let executable = executable.to_string_lossy().into_owned();
        let started = std::time::Instant::now();
        let result = create_logon_task(&executable);
        crate::debug::record_result(
            "startup_migrate_logon_task",
            started.elapsed().as_millis(),
            &result,
            "Falha ao migrar o autostart para a tarefa de logon; HKCU\\Run mantido",
        );
        if result.is_ok() {
            remove_legacy_run_value();
            remove_startup_approved();
            crate::custom_dock::shell_log::info(
                "startup",
                "tarefa de logon criada; HKCU\\Run removido",
            );
        }
    }
}

#[cfg(windows)]
#[tauri::command]
pub fn get_startup_registration() -> StartupRegistration {
    if logon_task_registered() {
        return StartupRegistration {
            enabled: true,
            command: logon_task_command(),
        };
    }

    match legacy_run_value() {
        Some(command) => StartupRegistration {
            enabled: is_startup_approved_enabled(),
            command: Some(command),
        },
        None => StartupRegistration {
            enabled: false,
            command: None,
        },
    }
}

#[cfg(windows)]
#[tauri::command]
pub fn set_startup_registration(enabled: bool) -> Result<StartupRegistration, String> {
    if enabled {
        let executable = env::current_exe()
            .map_err(|error| format!("Não foi possível localizar o executável do Pulse: {error}"))?
            .to_string_lossy()
            .into_owned();

        match create_logon_task(&executable) {
            Ok(()) => {
                remove_legacy_run_value();
                remove_startup_approved();
            }
            Err(error) => {
                // Política de grupo pode proibir tarefas agendadas: o `Run`
                // antigo segue funcionando (só volta para o fim da fila).
                crate::debug::record_failure(
                    "startup_logon_task",
                    0,
                    crate::debug::Failure::new("Tarefa de logon indisponível; usando HKCU\\Run")
                        .stage("schtasks_create")
                        .detail(error.as_str()),
                );
                register_legacy_run(&executable)?;
                write_startup_approved(true)?;
            }
        }
    } else {
        delete_logon_task()?;
        remove_legacy_run_value();
        remove_startup_approved();
    }

    Ok(get_startup_registration())
}

/* ------------------------------------------------------------------ */
/* Linux / macOS                                                       */
/* ------------------------------------------------------------------ */

/// Executável a registrar. Num AppImage o `current_exe` aponta para o ponto de
/// montagem temporário (`/tmp/.mount_xxx`), que some ao fechar o app; o
/// caminho estável é o do próprio arquivo, exposto em `$APPIMAGE`.
#[cfg(unix)]
fn stable_executable() -> Result<String, String> {
    if let Some(appimage) = env::var_os("APPIMAGE").filter(|value| !value.is_empty()) {
        return Ok(std::path::PathBuf::from(appimage)
            .to_string_lossy()
            .into_owned());
    }
    env::current_exe()
        .map(|path| path.to_string_lossy().into_owned())
        .map_err(|error| format!("Não foi possível localizar o executável do Pulse: {error}"))
}

#[cfg(target_os = "linux")]
mod xdg {
    //! Entrada XDG Autostart do Pulse.

    use super::MINIMIZED_ARG;
    use std::path::PathBuf;

    pub const FILE_NAME: &str = super::AUTOSTART_FILE_NAME;

    pub fn autostart_dir() -> Option<PathBuf> {
        dirs::config_dir().map(|dir| dir.join("autostart"))
    }

    /// Cita um argumento de `Exec` conforme a Desktop Entry Specification:
    /// entre aspas duplas quando há caractere reservado, com `"`, `` ` ``, `$`
    /// e `\` escapados por `\`. Como o valor do arquivo também é uma string
    /// com escapes, cada `\` resultante é dobrado.
    pub fn quote_exec_arg(arg: &str) -> String {
        let reserved = |ch: char| {
            ch.is_whitespace()
                || matches!(
                    ch,
                    '"' | '\''
                        | '\\'
                        | '>'
                        | '<'
                        | '~'
                        | '|'
                        | '&'
                        | ';'
                        | '$'
                        | '*'
                        | '?'
                        | '#'
                        | '('
                        | ')'
                        | '`'
                )
        };
        let percent_escaped = arg.replace('%', "%%");
        if !percent_escaped.chars().any(reserved) {
            return percent_escaped;
        }
        let mut quoted = String::from("\"");
        for ch in percent_escaped.chars() {
            match ch {
                '"' | '`' | '$' => {
                    quoted.push_str("\\\\");
                    quoted.push(ch);
                }
                '\\' => quoted.push_str("\\\\\\\\"),
                _ => quoted.push(ch),
            }
        }
        quoted.push('"');
        quoted
    }

    pub fn exec_line(executable: &str) -> String {
        format!("{} {MINIMIZED_ARG}", quote_exec_arg(executable))
    }

    pub fn desktop_entry(executable: &str, enabled: bool) -> String {
        let mut entry = String::from("[Desktop Entry]\n");
        entry.push_str("Type=Application\n");
        entry.push_str("Name=Pulse\n");
        entry.push_str("Comment=Monitor do sistema Pulse, iniciado na bandeja\n");
        entry.push_str(&format!("Exec={}\n", exec_line(executable)));
        entry.push_str("Icon=pulse\n");
        entry.push_str("Terminal=false\n");
        entry.push_str("X-GNOME-Autostart-enabled=true\n");
        // Desativar mantém o `Exec`: reativar não depende de reconstruir nada.
        entry.push_str(if enabled {
            "Hidden=false\n"
        } else {
            "Hidden=true\n"
        });
        entry
    }

    /// Lê `Exec`, `Hidden` e `X-GNOME-Autostart-enabled` do grupo
    /// `[Desktop Entry]`.
    pub fn parse_registration(text: &str) -> (bool, Option<String>) {
        let mut in_entry = false;
        let mut exec = None;
        let mut hidden = false;
        let mut gnome_disabled = false;
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('[') {
                in_entry = line == "[Desktop Entry]";
                continue;
            }
            if !in_entry {
                continue;
            }
            if let Some((key, value)) = line.split_once('=') {
                match key.trim() {
                    "Exec" => exec = Some(value.trim().to_string()),
                    "Hidden" => hidden = value.trim().eq_ignore_ascii_case("true"),
                    "X-GNOME-Autostart-enabled" => {
                        gnome_disabled = value.trim().eq_ignore_ascii_case("false")
                    }
                    _ => {}
                }
            }
        }
        let enabled = exec.is_some() && !hidden && !gnome_disabled;
        (enabled, exec)
    }
}

#[cfg(target_os = "linux")]
#[tauri::command]
pub fn get_startup_registration() -> StartupRegistration {
    let Some(path) = xdg::autostart_dir().map(|dir| dir.join(xdg::FILE_NAME)) else {
        return StartupRegistration {
            enabled: false,
            command: None,
        };
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            let (enabled, command) = xdg::parse_registration(&text);
            StartupRegistration { enabled, command }
        }
        Err(_) => StartupRegistration {
            enabled: false,
            command: None,
        },
    }
}

#[cfg(target_os = "linux")]
#[tauri::command]
pub fn set_startup_registration(enabled: bool) -> Result<StartupRegistration, String> {
    let dir = xdg::autostart_dir().ok_or_else(|| {
        "Não foi possível localizar a pasta de configuração do usuário".to_string()
    })?;
    let path = dir.join(xdg::FILE_NAME);
    if !enabled && !path.exists() {
        // Nada registrado: desativar é um no-op honesto, não cria arquivo.
        return Ok(get_startup_registration());
    }
    let executable = stable_executable()?;
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("Não foi possível criar {}: {error}", dir.display()))?;
    std::fs::write(&path, xdg::desktop_entry(&executable, enabled))
        .map_err(|error| format!("Não foi possível gravar {}: {error}", path.display()))?;
    Ok(get_startup_registration())
}

#[cfg(target_os = "macos")]
mod launch_agent {
    //! LaunchAgent do Pulse. TODO(macos): validar em hardware.

    use super::MINIMIZED_ARG;
    use std::path::PathBuf;

    pub const LABEL: &str = "com.lagri.pulse";

    pub fn plist_path() -> Option<PathBuf> {
        dirs::home_dir().map(|home| {
            home.join("Library")
                .join("LaunchAgents")
                .join(format!("{LABEL}.plist"))
        })
    }

    fn xml_escape(text: &str) -> String {
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    }

    pub fn plist(executable: &str) -> String {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
<plist version=\"1.0\">\n<dict>\n\
  <key>Label</key>\n  <string>{LABEL}</string>\n\
  <key>ProgramArguments</key>\n  <array>\n    <string>{}</string>\n    <string>{MINIMIZED_ARG}</string>\n  </array>\n\
  <key>RunAtLoad</key>\n  <true/>\n\
  <key>ProcessType</key>\n  <string>Interactive</string>\n\
</dict>\n</plist>\n",
            xml_escape(executable)
        )
    }
}

#[cfg(target_os = "macos")]
#[tauri::command]
pub fn get_startup_registration() -> StartupRegistration {
    match launch_agent::plist_path().and_then(|path| std::fs::read_to_string(path).ok()) {
        Some(text) => StartupRegistration {
            enabled: true,
            command: text
                .split("<string>")
                .nth(2)
                .and_then(|rest| rest.split("</string>").next())
                .map(|exe| format!("{exe} {MINIMIZED_ARG}")),
        },
        None => StartupRegistration {
            enabled: false,
            command: None,
        },
    }
}

/// No macOS desativar remove o plist do próprio Pulse: o arquivo é do app e
/// `launchd` não tem o equivalente do `Hidden=true`.
#[cfg(target_os = "macos")]
#[tauri::command]
pub fn set_startup_registration(enabled: bool) -> Result<StartupRegistration, String> {
    let path = launch_agent::plist_path()
        .ok_or_else(|| "Não foi possível localizar a pasta pessoal".to_string())?;
    if enabled {
        let executable = stable_executable()?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|error| format!("Não foi possível criar {}: {error}", dir.display()))?;
        }
        std::fs::write(&path, launch_agent::plist(&executable))
            .map_err(|error| format!("Não foi possível gravar {}: {error}", path.display()))?;
    } else if path.exists() {
        std::fs::remove_file(&path)
            .map_err(|error| format!("Não foi possível remover {}: {error}", path.display()))?;
    }
    Ok(get_startup_registration())
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
#[tauri::command]
pub fn get_startup_registration() -> StartupRegistration {
    StartupRegistration {
        enabled: false,
        command: None,
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
#[tauri::command]
pub fn set_startup_registration(_enabled: bool) -> Result<StartupRegistration, String> {
    Err("Iniciar com o sistema não é suportado nesta plataforma".to_string())
}

#[cfg(test)]
mod tests {
    use super::{command_value, should_start_minimized};

    #[test]
    fn startup_command_quotes_executables_with_spaces() {
        assert_eq!(
            command_value(r"C:\Program Files\Pulse\pulse-windows.exe"),
            r#""C:\Program Files\Pulse\pulse-windows.exe" --minimized-to-tray"#
        );
    }

    #[test]
    fn detects_the_start_minimized_argument() {
        assert!(should_start_minimized(&[
            "pulse.exe".into(),
            "--minimized-to-tray".into()
        ]));
        assert!(!should_start_minimized(&["pulse.exe".into()]));
    }

    #[test]
    fn logon_task_xml_keeps_the_tray_argument_and_the_delay() {
        let xml = super::task_xml(r"C:\Program Files\Pulse\pulse-windows.exe", r"DEV-PC\dev");
        assert!(xml.contains("<Delay>PT5S</Delay>"));
        assert!(xml.contains("<Arguments>--minimized-to-tray</Arguments>"));
        assert!(xml.contains(r"<Command>C:\Program Files\Pulse\pulse-windows.exe</Command>"));
        assert!(xml.contains(r"<UserId>DEV-PC\dev</UserId>"));
        assert!(xml.contains("<RunLevel>LeastPrivilege</RunLevel>"));
    }

    #[test]
    fn logon_task_xml_escapes_the_executable_path() {
        let xml = super::task_xml(r"C:\My Apps\A&B<pulse>.exe", "user");
        assert!(xml.contains(r"C:\My Apps\A&amp;B&lt;pulse&gt;.exe"));
    }

    #[cfg(windows)]
    #[test]
    fn disabled_startup_approval_keeps_a_filetime() {
        let value = super::startup_approved_hex(false);
        assert!(value.starts_with("03000000"));
        assert_ne!(&value[8..], "0000000000000000");
    }

    #[cfg(target_os = "linux")]
    mod linux {
        use super::super::xdg;

        #[test]
        fn exec_line_quotes_reserved_characters() {
            assert_eq!(
                xdg::exec_line("/usr/bin/pulse"),
                "/usr/bin/pulse --minimized-to-tray"
            );
            assert_eq!(
                xdg::exec_line("/opt/My Apps/pulse"),
                "\"/opt/My Apps/pulse\" --minimized-to-tray"
            );
            assert_eq!(xdg::quote_exec_arg("/a/100%"), "/a/100%%");
            assert_eq!(xdg::quote_exec_arg("/a b/$x"), "\"/a b/\\\\$x\"");
        }

        #[test]
        fn desktop_entry_round_trips_state() {
            let enabled = xdg::desktop_entry("/usr/bin/pulse", true);
            assert_eq!(
                xdg::parse_registration(&enabled),
                (true, Some("/usr/bin/pulse --minimized-to-tray".to_string()))
            );
            let disabled = xdg::desktop_entry("/usr/bin/pulse", false);
            let (state, exec) = xdg::parse_registration(&disabled);
            assert!(!state);
            assert!(exec.is_some(), "desativar mantém o Exec");
        }

        #[test]
        fn ignores_keys_outside_desktop_entry_group() {
            let text = "[Desktop Action x]\nExec=/bin/false\nHidden=true\n\n[Desktop Entry]\nExec=/bin/true\n";
            assert_eq!(
                xdg::parse_registration(text),
                (true, Some("/bin/true".to_string()))
            );
            let gnome_off = "[Desktop Entry]\nExec=/bin/true\nX-GNOME-Autostart-enabled=false\n";
            assert!(!xdg::parse_registration(gnome_off).0);
        }
    }
}
