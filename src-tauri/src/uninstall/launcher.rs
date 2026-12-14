//! Plano de execução do desinstalador no Windows.
//!
//! O `UninstallString` do registro é uma **linha de comando**, não um caminho.
//! Tratar sempre como caminho de `.exe` produzia o falso erro "o caminho do
//! desinstalador não existe mais" em todo produto MSI (`MsiExec.exe /X{GUID}`),
//! além de quebrar com `%ProgramFiles%` não expandido, nomes sem caminho
//! (`unins000.exe`), `rundll32` e `cmd /c`.
//!
//! Este módulo resolve a linha em (programa, argumentos) com uma ordem fixa:
//!
//! 1. expandir variáveis de ambiente (`REG_EXPAND_SZ`);
//! 2. reconhecer o Windows Installer (`MsiExec`) e apontar para o
//!    `%SystemRoot%\System32\msiexec.exe`, nunca para um arquivo relativo;
//! 3. reconhecer hospedeiros do sistema (`rundll32`, `cmd`, `powershell`);
//! 4. caminho absoluto existente → usar;
//! 5. caminho sem aspas com espaços → remontar tokens até achar arquivo;
//! 6. nome sem diretório → procurar em PATH e nas pastas do sistema;
//! 7. produto MSI com código válido → `msiexec /X{código}` mesmo que o comando
//!    registrado esteja quebrado (o Windows Installer é a fonte da verdade);
//! 8. sobrar nada → desinstalador padrão dentro da própria pasta de instalação.
//!
//! Nenhum passo inventa caminho: o que não existe vira erro declarado com o
//! comando original, para a tela poder explicar em vez de culpar o usuário.

use std::path::Path;

use super::installed::parse_app_id;
use super::residue::UninstallTargets;
use super::session::split_command_line;

/// Como o processo será iniciado. Vai para a UI como texto curto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchMethod {
    WindowsInstaller,
    Native,
    CommandInterpreter,
    Rundll32,
}

impl LaunchMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            LaunchMethod::WindowsInstaller => "windows_installer",
            LaunchMethod::Native => "native",
            LaunchMethod::CommandInterpreter => "command",
            LaunchMethod::Rundll32 => "rundll32",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            LaunchMethod::WindowsInstaller => "Windows Installer",
            LaunchMethod::Native => "Desinstalador do fabricante",
            LaunchMethod::CommandInterpreter => "Comando do fabricante",
            LaunchMethod::Rundll32 => "Desinstalador do sistema",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UninstallLaunch {
    pub program: String,
    pub args: Vec<String>,
    pub method: LaunchMethod,
    /// Explicação do desvio (ex.: usou o MSI porque o comando registrado estava
    /// quebrado). A UI mostra isso como aviso, nunca como sucesso silencioso.
    pub note: Option<String>,
}

impl UninstallLaunch {
    pub fn command_line(&self) -> String {
        if self.args.is_empty() {
            return self.program.clone();
        }
        format!("{} {}", self.program, quote_args(&self.args))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchError {
    /// A chave não declara `UninstallString` e não há como derivar um.
    Missing,
    /// A string existe, mas não forma um comando utilizável.
    Invalid(String),
    /// O caminho registrado não existe e nenhum fallback se aplicou.
    ProgramNotFound { program: String, command: String },
}

impl LaunchError {
    pub fn message(&self) -> String {
        match self {
            LaunchError::Missing => {
                "Este programa não declara um desinstalador. Use Configurações > Aplicativos do Windows."
                    .to_string()
            }
            LaunchError::Invalid(reason) => reason.clone(),
            LaunchError::ProgramNotFound { program, command } => format!(
                "O comando registrado aponta para um arquivo que não existe mais \
                 ({program}). Comando original: {command}"
            ),
        }
    }
}

/// Prévia serializável para a tela: o que será executado antes do clique.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UninstallLaunchPreview {
    pub method: String,
    pub method_label: String,
    pub program: Option<String>,
    pub args: Vec<String>,
    /// `None` quando o plano está pronto; mensagem de erro quando não está.
    pub detail: Option<String>,
}

/// Expande `%VAR%` sem tocar no resto. Variável desconhecida fica literal: a
/// mensagem de erro preserva o comando como o instalador gravou.
pub fn expand_env_with<F>(input: &str, env: F) -> String
where
    F: Fn(&str) -> Option<String>,
{
    let chars: Vec<char> = input.chars().collect();
    let mut output = String::with_capacity(input.len());
    let mut index = 0usize;
    while index < chars.len() {
        if chars[index] == '%' {
            if let Some(close) = (index + 1..chars.len()).find(|&position| chars[position] == '%') {
                if close > index + 1 {
                    let name: String = chars[index + 1..close].iter().collect();
                    if let Some(value) = env(&name) {
                        output.push_str(&value);
                        index = close + 1;
                        continue;
                    }
                }
            }
        }
        output.push(chars[index]);
        index += 1;
    }
    output
}

fn quote_args(args: &[String]) -> String {
    args.iter()
        .map(|arg| {
            if arg.is_empty() || arg.contains(' ') || arg.contains('\t') || arg.contains('"') {
                format!("\"{}\"", arg.replace('"', "\\\""))
            } else {
                arg.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn basename_lower(program: &str) -> String {
    program
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(program)
        .trim()
        .to_ascii_lowercase()
}

/// `{559D9729-CCC7-4408-B7FF-B91D9551ABD6}` → código de produto MSI, quando o
/// nome da subchave é um GUID bem formado. Qualquer outra coisa vira `None`.
pub fn product_code_from_key(subkey: &str) -> Option<String> {
    let leaf = subkey.rsplit('\\').next()?.trim();
    let inner = leaf.strip_prefix('{')?.strip_suffix('}')?;
    let groups: Vec<&str> = inner.split('-').collect();
    let sizes = [8usize, 4, 4, 4, 12];
    if groups.len() != sizes.len() {
        return None;
    }
    let valid = groups
        .iter()
        .zip(sizes)
        .all(|(group, size)| group.len() == size && group.chars().all(|c| c.is_ascii_hexdigit()));
    valid.then(|| leaf.to_string())
}

fn is_guid(text: &str) -> bool {
    text.starts_with('{') && product_code_from_key(text).is_some()
}

/// `%SystemRoot%` ausente não pode virar caminho relativo: `System32` é sempre
/// o fallback do próprio Windows.
fn system_root<F>(env: &F) -> String
where
    F: Fn(&str) -> Option<String>,
{
    env("SystemRoot")
        .or_else(|| env("windir"))
        .filter(|value| !value.trim().is_empty())
        .map(|value| value.trim_end_matches(['\\', '/']).to_string())
        .unwrap_or_else(|| "C:\\Windows".to_string())
}

fn search_dirs<F>(env: &F, install_location: Option<&str>) -> Vec<String>
where
    F: Fn(&str) -> Option<String>,
{
    let root = system_root(env);
    let mut dirs = vec![format!("{root}\\System32"), format!("{root}\\SysWOW64")];
    if let Some(path) = env("PATH") {
        dirs.extend(
            path.split(';')
                .map(str::trim)
                .filter(|entry| !entry.is_empty())
                .map(|entry| entry.trim_matches('"').to_string()),
        );
    }
    for name in [
        "ProgramFiles",
        "ProgramFiles(x86)",
        "LOCALAPPDATA",
        "ProgramData",
    ] {
        if let Some(value) = env(name) {
            if !value.trim().is_empty() {
                dirs.push(value.trim_end_matches(['\\', '/']).to_string());
            }
        }
    }
    if let Some(location) = install_location {
        if !location.trim().is_empty() {
            dirs.push(location.trim_end_matches(['\\', '/']).to_string());
        }
    }
    dirs
}

fn find_in_dirs<E>(name: &str, dirs: &[String], is_file: &E) -> Option<String>
where
    E: Fn(&Path) -> bool,
{
    let has_extension = Path::new(name).extension().is_some();
    for dir in dirs {
        let candidate = format!("{dir}\\{name}");
        if is_file(Path::new(&candidate)) {
            return Some(candidate);
        }
        if !has_extension {
            let with_exe = format!("{candidate}.exe");
            if is_file(Path::new(&with_exe)) {
                return Some(with_exe);
            }
        }
    }
    None
}

fn is_uninstaller_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".exe")
        && (lower == "uninstall.exe"
            || lower == "uninst.exe"
            || lower == "uninstaller.exe"
            || lower.starts_with("unins")
            || lower.starts_with("uninstall"))
}

fn find_uninstaller_in_folder<L>(location: &str, list: &L) -> Option<String>
where
    L: Fn(&Path) -> Vec<String>,
{
    let mut names: Vec<String> = list(Path::new(location))
        .into_iter()
        .filter(|name| is_uninstaller_name(name))
        .collect();
    names.sort_by_key(|name| (name.len(), name.to_ascii_lowercase()));
    names
        .first()
        .map(|name| format!("{}\\{name}", location.trim_end_matches(['\\', '/'])))
}

fn default_list(path: &Path) -> Vec<String> {
    match std::fs::read_dir(path) {
        Ok(entries) => entries
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .collect(),
        Err(_) => Vec::new(),
    }
}

/// Normaliza os switches do Windows Installer: `/I` (manutenção) não desinstala
/// nada — quando o objetivo é remover, `/X` é o switch correto.
fn normalize_msi_args(
    args: Vec<String>,
    product_code: Option<&str>,
) -> (Vec<String>, Option<String>) {
    let mut note = None;
    let mut normalized: Vec<String> = Vec::with_capacity(args.len());
    let mut has_switch = false;
    for arg in args {
        let lower = arg.trim().to_ascii_lowercase();
        let is_install = lower == "/i" || lower.starts_with("/i{") || lower.starts_with("/i=");
        let is_uninstall = lower == "/x" || lower.starts_with("/x{") || lower.starts_with("/x=");
        if is_install {
            let payload = arg.trim()[2..].to_string();
            if payload.is_empty() {
                // `/I` sozinho não identifica produto: quem manda é o código
                // da chave. Cai no preenchimento abaixo.
                continue;
            }
            has_switch = true;
            normalized.push(format!("/X{payload}"));
            note = Some(
                "O comando registrado era de manutenção (/I). O Pulse pediu a desinstalação (/X)."
                    .to_string(),
            );
            continue;
        }
        if is_uninstall {
            let payload = arg.trim()[2..].to_string();
            if payload.is_empty() {
                continue;
            }
            has_switch = true;
            normalized.push(format!("/X{payload}"));
            continue;
        }
        normalized.push(arg);
    }
    if !has_switch {
        if let Some(code) = product_code {
            normalized.insert(0, format!("/X{code}"));
            note = Some(
                "O comando registrado não trazia o produto MSI; o Pulse desinstalou pelo código do Windows Installer."
                    .to_string(),
            );
        }
    }
    (normalized, note)
}

fn msi_plan<F, E>(
    env: &F,
    is_file: &E,
    product_code: Option<&str>,
    note: Option<String>,
) -> Option<UninstallLaunch>
where
    F: Fn(&str) -> Option<String>,
    E: Fn(&Path) -> bool,
{
    let code = product_code?;
    let root = system_root(env);
    let candidate = format!("{root}\\System32\\msiexec.exe");
    let program = if is_file(Path::new(&candidate)) {
        candidate
    } else {
        "msiexec.exe".to_string()
    };
    Some(UninstallLaunch {
        program,
        args: vec![format!("/X{code}")],
        method: LaunchMethod::WindowsInstaller,
        note,
    })
}

/// Núcleo puro (com `env`, `is_file` e `list` injetáveis) — é o que os testes
/// exercitam sem depender da máquina. `is_file` responde se o caminho é um
/// **arquivo** existente: diretório não serve como programa.
pub fn plan_with<F, E, L>(
    uninstall_string: Option<&str>,
    install_location: Option<&str>,
    is_msi: bool,
    product_code: Option<&str>,
    env: &F,
    is_file: &E,
    list: &L,
) -> Result<UninstallLaunch, LaunchError>
where
    F: Fn(&str) -> Option<String>,
    E: Fn(&Path) -> bool,
    L: Fn(&Path) -> Vec<String>,
{
    let raw = expand_env_with(uninstall_string.unwrap_or_default().trim(), env);
    let product_code = product_code.filter(|code| is_guid(code));

    if raw.is_empty() {
        if is_msi {
            if let Some(launch) = msi_plan(env, is_file, product_code, None) {
                return Ok(launch);
            }
        }
        if let Some(location) = install_location {
            if let Some(program) = find_uninstaller_in_folder(location, list) {
                return Ok(UninstallLaunch {
                    program,
                    args: Vec::new(),
                    method: LaunchMethod::Native,
                    note: Some(
                        "O programa não declara desinstalador; o Pulse usou o desinstalador da própria pasta."
                            .to_string(),
                    ),
                });
            }
        }
        return Err(LaunchError::Missing);
    }

    // Algumas chaves gravam só o código do produto.
    if is_guid(raw.trim()) {
        return msi_plan(env, is_file, Some(raw.trim()), None)
            .ok_or_else(|| LaunchError::Invalid("Código de produto MSI inválido.".to_string()));
    }

    let Some((program, args)) = split_command_line(&raw) else {
        return Err(LaunchError::Invalid(
            "O comando de desinstalação registrado é inválido.".to_string(),
        ));
    };
    let program = program.trim().trim_matches('"').to_string();
    if program.is_empty() {
        return Err(LaunchError::Invalid(
            "O comando de desinstalação registrado está vazio.".to_string(),
        ));
    }

    let base = basename_lower(&program);

    if base == "msiexec" || base == "msiexec.exe" {
        let (args, note) = normalize_msi_args(args, product_code);
        if args.is_empty() {
            return Err(LaunchError::Invalid(
                "O Windows Installer foi registrado sem o código do produto. Use Configurações > Aplicativos do Windows para desinstalar."
                    .to_string(),
            ));
        }
        let root = system_root(env);
        let candidate = format!("{root}\\System32\\msiexec.exe");
        let program = if is_file(Path::new(&candidate)) {
            candidate
        } else {
            "msiexec.exe".to_string()
        };
        return Ok(UninstallLaunch {
            program,
            args,
            method: LaunchMethod::WindowsInstaller,
            note,
        });
    }

    if base == "rundll32" || base == "rundll32.exe" {
        let root = system_root(env);
        let candidate = format!("{root}\\System32\\rundll32.exe");
        let program = if is_file(Path::new(&candidate)) {
            candidate
        } else {
            "rundll32.exe".to_string()
        };
        return Ok(UninstallLaunch {
            program,
            args,
            method: LaunchMethod::Rundll32,
            note: None,
        });
    }

    if base == "cmd" || base == "cmd.exe" {
        let program =
            env("ComSpec").unwrap_or_else(|| format!("{}\\System32\\cmd.exe", system_root(env)));
        let mut rebuilt = Vec::with_capacity(2);
        if let Some(switch) = args.first() {
            if switch.eq_ignore_ascii_case("/c") || switch.eq_ignore_ascii_case("/k") {
                rebuilt.push(switch.clone());
                if args.len() > 1 {
                    rebuilt.push(quote_args(&args[1..]));
                }
            } else {
                rebuilt.push("/c".to_string());
                rebuilt.push(quote_args(&args));
            }
        }
        return Ok(UninstallLaunch {
            program,
            args: rebuilt,
            method: LaunchMethod::CommandInterpreter,
            note: None,
        });
    }

    if is_file(Path::new(&program)) {
        return Ok(UninstallLaunch {
            program,
            args,
            method: LaunchMethod::Native,
            note: None,
        });
    }

    // Caminho sem aspas com espaços: `C:\Program Files\App\unins.exe /q`.
    // Só arquivo serve: `C:\Program Files` existe como diretório e, aceito por
    // `exists()`, virava o "programa" (Steam/Uplay, sem aspas no registro).
    let mut tokens = vec![program.clone()];
    tokens.extend(args.iter().cloned());
    for take in 2..=tokens.len().min(10) {
        let candidate = tokens[..take].join(" ");
        if is_file(Path::new(&candidate)) {
            return Ok(UninstallLaunch {
                program: candidate,
                args: tokens[take..].to_vec(),
                method: LaunchMethod::Native,
                note: None,
            });
        }
        // Um switch nunca faz parte do caminho.
        if tokens[take - 1].starts_with('/') || tokens[take - 1].starts_with('-') {
            break;
        }
    }

    // Nome sem diretório: `unins000.exe`, `Update.exe --uninstall`.
    if !program.contains('\\') && !program.contains('/') {
        let dirs = search_dirs(env, install_location);
        if let Some(found) = find_in_dirs(&program, &dirs, is_file) {
            return Ok(UninstallLaunch {
                program: found,
                args,
                method: LaunchMethod::Native,
                note: None,
            });
        }
    }

    if is_msi {
        if let Some(launch) = msi_plan(
            env,
            is_file,
            product_code,
            Some(
                "O comando registrado estava quebrado; o Pulse desinstalou pelo Windows Installer."
                    .to_string(),
            ),
        ) {
            return Ok(launch);
        }
    }

    if let Some(location) = install_location {
        if let Some(found) = find_uninstaller_in_folder(location, list) {
            return Ok(UninstallLaunch {
                program: found,
                args,
                method: LaunchMethod::Native,
                note: Some(
                    "O caminho registrado não existe; o Pulse usou o desinstalador da própria pasta."
                        .to_string(),
                ),
            });
        }
    }

    Err(LaunchError::ProgramNotFound {
        program,
        command: raw,
    })
}

pub fn plan(
    uninstall_string: Option<&str>,
    install_location: Option<&str>,
    is_msi: bool,
    product_code: Option<&str>,
) -> Result<UninstallLaunch, LaunchError> {
    plan_with(
        uninstall_string,
        install_location,
        is_msi,
        product_code,
        &|name| std::env::var(name).ok(),
        &|path| path.is_file(),
        &default_list,
    )
}

/// Plano a partir dos alvos da sessão. O código do produto sai do `app_id`
/// (caminho real da chave), não do nome exibido.
pub fn plan_for_targets(targets: &UninstallTargets) -> Result<UninstallLaunch, LaunchError> {
    let code =
        parse_app_id(&targets.app_id).and_then(|(_, _, subkey)| product_code_from_key(&subkey));
    plan(
        targets.uninstall_string.as_deref(),
        targets.install_location.as_deref(),
        targets.is_msi,
        code.as_deref(),
    )
}

pub fn preview_for_targets(targets: &UninstallTargets) -> UninstallLaunchPreview {
    match plan_for_targets(targets) {
        Ok(launch) => UninstallLaunchPreview {
            method: launch.method.as_str().to_string(),
            method_label: launch.method.label().to_string(),
            program: Some(launch.program),
            args: launch.args,
            detail: launch.note,
        },
        Err(error) => UninstallLaunchPreview {
            method: "unknown".to_string(),
            method_label: "Método não resolvido".to_string(),
            program: None,
            args: Vec::new(),
            detail: Some(error.message()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn no_env(_: &str) -> Option<String> {
        None
    }

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        move |name| map.get(name).cloned()
    }

    fn only(paths: &'static [&'static str]) -> impl Fn(&Path) -> bool {
        move |candidate| paths.iter().any(|path| Path::new(path) == candidate)
    }

    const NO_PATHS: &[&str] = &[];

    fn nothing(_: &Path) -> Vec<String> {
        Vec::new()
    }

    fn files(names: &'static [&'static str]) -> impl Fn(&Path) -> Vec<String> {
        move |_| names.iter().map(|name| name.to_string()).collect()
    }

    fn produto_msi() -> &'static str {
        "{559D9729-CCC7-4408-B7FF-B91D9551ABD6}"
    }

    #[test]
    fn msiexec_aponta_para_o_system32_e_preserva_o_produto() {
        let launch = plan_with(
            Some(r"MsiExec.exe /X{559D9729-CCC7-4408-B7FF-B91D9551ABD6}"),
            None,
            true,
            Some(produto_msi()),
            &env(&[("SystemRoot", r"C:\Windows")]),
            &only(&[r"C:\Windows\System32\msiexec.exe"]),
            &nothing,
        )
        .expect("MSI precisa ser resolvido");
        assert_eq!(launch.program, r"C:\Windows\System32\msiexec.exe");
        assert_eq!(launch.args, vec![format!("/X{}", produto_msi())]);
        assert_eq!(launch.method, LaunchMethod::WindowsInstaller);
    }

    #[test]
    fn msiexec_com_i_vira_x_porque_o_objetivo_e_desinstalar() {
        let launch = plan_with(
            Some(&format!("MsiExec.exe /I{}", produto_msi())),
            None,
            true,
            Some(produto_msi()),
            &no_env,
            &only(NO_PATHS),
            &nothing,
        )
        .expect("deve planejar");
        assert_eq!(launch.args, vec![format!("/X{}", produto_msi())]);
        assert!(launch.note.is_some());
    }

    #[test]
    fn variavel_de_ambiente_e_expandida() {
        let launch = plan_with(
            Some(r#""%ProgramFiles%\Foto\unins000.exe" /SILENT"#),
            None,
            false,
            None,
            &env(&[("ProgramFiles", r"C:\Program Files")]),
            &only(&[r"C:\Program Files\Foto\unins000.exe"]),
            &nothing,
        )
        .expect("deve expandir");
        assert_eq!(launch.program, r"C:\Program Files\Foto\unins000.exe");
        assert_eq!(launch.args, vec!["/SILENT".to_string()]);
    }

    #[test]
    fn msi_quebrado_cai_no_windows_installer() {
        let launch = plan_with(
            Some(r"C:\Sumiu\unins000.exe"),
            None,
            true,
            Some(produto_msi()),
            &env(&[("SystemRoot", r"C:\Windows")]),
            &only(&[r"C:\Windows\System32\msiexec.exe"]),
            &nothing,
        )
        .expect("fallback MSI");
        assert_eq!(launch.method, LaunchMethod::WindowsInstaller);
        assert!(launch.args[0].starts_with("/X{"));
    }

    #[test]
    fn nome_sem_caminho_e_encontrado_no_path() {
        let launch = plan_with(
            Some("setup.exe --uninstall"),
            None,
            false,
            None,
            &env(&[("SystemRoot", r"C:\Windows"), ("PATH", r"D:\Ferramentas")]),
            &only(&[r"D:\Ferramentas\setup.exe"]),
            &nothing,
        )
        .expect("deve achar no PATH");
        assert_eq!(launch.program, r"D:\Ferramentas\setup.exe");
        assert_eq!(launch.args, vec!["--uninstall".to_string()]);
    }

    #[test]
    fn desinstalador_na_pasta_de_instalacao_e_o_ultimo_recurso() {
        let launch = plan_with(
            Some(r"C:\Sumiu\unins000.exe"),
            Some(r"C:\Program Files\Foto"),
            false,
            None,
            &no_env,
            &only(NO_PATHS),
            &files(&["Uninstall.exe", "leia-me.txt"]),
        )
        .expect("fallback da pasta");
        assert_eq!(launch.program, r"C:\Program Files\Foto\Uninstall.exe");
    }

    #[test]
    fn caminho_sem_aspas_com_espacos_nao_para_no_diretorio() {
        // Regressão do QA: `…\Program Files (x86)\Steam\uninstall.exe` sem aspas.
        // `…\Program Files` é diretório irmão real e era devolvido como programa
        // (tokens[..2] existe). Usa o filesystem real via `plan`.
        let base = Path::new("target").join("fu-qa-91-caminho-com-espacos");
        let irmao = base.join("Program Files");
        let dir = base.join("Program Files (x86)").join("Steam");
        std::fs::create_dir_all(&irmao).expect("criar pasta irmã");
        std::fs::create_dir_all(&dir).expect("criar pasta");
        let exe = dir.join("uninstall.exe");
        std::fs::write(&exe, b"").expect("criar executavel");

        let command = format!("{} /S", exe.display());
        let launch = plan(Some(&command), None, false, None).expect("resolver o caminho sem aspas");

        assert_eq!(Path::new(&launch.program), exe.as_path());
        assert_eq!(launch.args, vec!["/S".to_string()]);
        assert_eq!(launch.method, LaunchMethod::Native);

        std::fs::remove_dir_all(&base).ok();
    }

    #[test]
    fn comando_inexistente_sem_fallback_explica_o_original() {
        let error = plan_with(
            Some(r"C:\Sumiu\unins000.exe /q"),
            None,
            false,
            None,
            &no_env,
            &only(NO_PATHS),
            &nothing,
        )
        .expect_err("precisa falhar");
        assert!(error.message().contains(r"C:\Sumiu\unins000.exe"));
    }

    #[test]
    fn cmd_e_reconstruido_com_um_unico_comando() {
        let launch = plan_with(
            Some(r#"cmd.exe /c "C:\Program Files\Foto\unins.exe" /S"#),
            None,
            false,
            None,
            &env(&[("SystemRoot", r"C:\Windows")]),
            &only(&[r"C:\Windows\System32\cmd.exe"]),
            &nothing,
        )
        .expect("cmd deve ser resolvido");
        assert_eq!(launch.method, LaunchMethod::CommandInterpreter);
        assert_eq!(launch.args[0], "/c");
        assert!(launch.args[1].contains("unins.exe"));
    }

    #[test]
    fn produto_code_aceita_apenas_guid() {
        assert_eq!(
            product_code_from_key(&format!(
                r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{}",
                produto_msi()
            )),
            Some(produto_msi().to_string())
        );
        assert!(product_code_from_key("HKLM|NaoEUmGuid|64").is_none());
        assert!(product_code_from_key("{1234}").is_none());
    }
}
