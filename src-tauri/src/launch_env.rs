//! O Pulse parte sempre do ambiente do logon, não do de quem o abriu.
//!
//! Um processo herda as variáveis de quem o cria, e a Dock e o Runner repassam as
//! do Pulse a tudo que abrem. Reaberto por um terminal ou por um agente de IA, o
//! Pulse guardava as variáveis daquela sessão até ser fechado: um app aberto pela
//! Dock recebia, por exemplo, um `HERMES_HOME` apontando para a pasta de um bot e
//! lia os dados errados.
//!
//! Aberto pelo menu Iniciar, o ambiente já é o do logon e nada muda.

/// Variáveis de quem abriu que continuam valendo: ajustes do próprio Pulse e de
/// diagnóstico, passados de propósito na linha de comando.
const KEPT_PREFIXES: [&str; 3] = ["PULSE_", "WEBVIEW2_", "RUST_"];

#[derive(Debug, Default, PartialEq, Eq)]
struct Changes {
    remove: Vec<String>,
    set: Vec<(String, String)>,
}

/// O que mudar em `current` para chegar a `logon`. Nomes de variável no Windows
/// não diferenciam maiúsculas (`Path` e `PATH` são a mesma).
fn changes(current: &[(String, String)], logon: &[(String, String)]) -> Changes {
    // Sem `SystemRoot` a leitura veio incompleta: melhor o ambiente herdado do que
    // um Pulse que não acha o próprio sistema.
    if !logon
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("SystemRoot"))
    {
        return Changes::default();
    }
    let kept = |name: &str| {
        let upper = name.to_ascii_uppercase();
        // `=C:` e afins guardam a pasta atual de cada unidade; não são variáveis.
        name.starts_with('=') || KEPT_PREFIXES.iter().any(|prefix| upper.starts_with(prefix))
    };
    let find = |list: &[(String, String)], name: &str| {
        list.iter()
            .find(|(other, _)| other.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.clone())
    };
    Changes {
        remove: current
            .iter()
            .filter(|(name, _)| !kept(name) && find(logon, name).is_none())
            .map(|(name, _)| name.clone())
            .collect(),
        set: logon
            .iter()
            .filter(|(name, value)| !kept(name) && find(current, name).as_ref() != Some(value))
            .cloned()
            .collect(),
    }
}

/// Troca o ambiente herdado pelo do logon. Chamar no início de `main`, antes de
/// qualquer thread. Se o Windows não informar o ambiente do logon, nada muda.
#[cfg(windows)]
pub fn restore_logon_environment() {
    let Some(logon) = platform::logon_environment() else {
        return;
    };
    let current: Vec<(String, String)> = std::env::vars_os()
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
        .collect();
    let changes = changes(&current, &logon);
    for name in changes.remove {
        std::env::remove_var(name);
    }
    for (name, value) in changes.set {
        std::env::set_var(name, value);
    }
}

#[cfg(windows)]
mod platform {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{TOKEN_DUPLICATE, TOKEN_QUERY};
    use windows::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    /// Variáveis que o Windows dá a um processo aberto pela área de trabalho deste
    /// usuário (sistema + usuário + sessão), sem nada do processo atual.
    pub fn logon_environment() -> Option<Vec<(String, String)>> {
        // SAFETY: o bloco é uma sequência de textos UTF-16 terminados em zero, com
        // um texto vazio no fim; é lido até esse fim e liberado em seguida.
        unsafe {
            let mut token = HANDLE::default();
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_QUERY | TOKEN_DUPLICATE,
                &mut token,
            )
            .ok()?;
            let mut block = std::ptr::null_mut();
            let created = CreateEnvironmentBlock(&mut block, Some(token), false);
            let _ = CloseHandle(token);
            created.ok()?;
            let mut variables = Vec::new();
            let mut cursor = block as *const u16;
            while *cursor != 0 {
                let length = (0..).take_while(|&i| *cursor.add(i) != 0).count();
                let entry = String::from_utf16_lossy(std::slice::from_raw_parts(cursor, length));
                // O `=` da posição 0 faz parte do nome (`=C:`).
                if let Some(split) = entry.char_indices().skip(1).find(|(_, c)| *c == '=') {
                    variables.push((
                        entry[..split.0].to_string(),
                        entry[split.0 + 1..].to_string(),
                    ));
                }
                cursor = cursor.add(length + 1);
            }
            let _ = DestroyEnvironmentBlock(block);
            Some(variables)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect()
    }

    #[test]
    fn variaveis_de_quem_abriu_saem_e_as_do_usuario_voltam() {
        let logon = vars(&[
            ("SystemRoot", r"C:\WINDOWS"),
            ("HERMES_HOME", r"C:\hermes"),
            ("Path", r"C:\WINDOWS"),
            ("SESSIONNAME", "Console"),
        ]);
        let current = vars(&[
            ("SYSTEMROOT", r"C:\WINDOWS"),
            ("HERMES_HOME", r"C:\hermes\profiles\bot"),
            ("PATH", r"C:\bot\bin;C:\WINDOWS"),
            ("HERMES_SESSION_ID", "abc"),
        ]);
        let changes = changes(&current, &logon);
        assert_eq!(changes.remove, ["HERMES_SESSION_ID"]);
        assert_eq!(
            changes.set,
            vars(&[
                ("HERMES_HOME", r"C:\hermes"),
                ("Path", r"C:\WINDOWS"),
                ("SESSIONNAME", "Console"),
            ])
        );
    }

    #[test]
    fn aberto_pelo_menu_iniciar_nada_muda() {
        let logon = vars(&[("SystemRoot", r"C:\WINDOWS"), ("Path", r"C:\WINDOWS")]);
        let current = vars(&[("SYSTEMROOT", r"C:\WINDOWS"), ("PATH", r"C:\WINDOWS")]);
        assert_eq!(changes(&current, &logon), Changes::default());
    }

    #[test]
    fn ajustes_do_pulse_passados_de_proposito_ficam() {
        let logon = vars(&[("SystemRoot", r"C:\WINDOWS")]);
        let current = vars(&[
            ("SystemRoot", r"C:\WINDOWS"),
            ("=C:", r"C:\pasta"),
            ("PULSE_SPLASH_PREVIEW", "1"),
            ("webview2_additional_browser_arguments", "--x"),
        ]);
        assert_eq!(changes(&current, &logon), Changes::default());
    }

    #[test]
    fn leitura_incompleta_nao_apaga_o_ambiente() {
        let current = vars(&[("SystemRoot", r"C:\WINDOWS"), ("Path", r"C:\WINDOWS")]);
        assert_eq!(changes(&current, &[]), Changes::default());
        assert_eq!(
            changes(&current, &vars(&[("Path", "x")])),
            Changes::default()
        );
    }

    #[cfg(windows)]
    #[test]
    fn ambiente_do_logon_nao_traz_o_que_o_processo_herdou() {
        std::env::set_var("PULSE_TEST_HERDADA", "1");
        let logon = platform::logon_environment().expect("o Windows informa o ambiente do logon");
        std::env::remove_var("PULSE_TEST_HERDADA");
        let has = |name: &str| logon.iter().any(|(n, _)| n.eq_ignore_ascii_case(name));
        assert!(has("SystemRoot") && has("Path") && has("LOCALAPPDATA"));
        assert!(!has("PULSE_TEST_HERDADA"));
    }
}
