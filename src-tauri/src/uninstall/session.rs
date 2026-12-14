//! Sessão de desinstalação: da seleção do app à limpeza de resíduos.
//!
//! ## Whitelist como barreira de segurança
//!
//! O front-end envia **identificadores de itens que o próprio backend ofereceu**
//! e nunca caminhos livres. `cleanup` recusa qualquer id fora da sessão. Um
//! `invoke` forjado a partir do console do WebView2 não consegue transformar o
//! Pulse em um `reg delete` ou `rm -rf` genérico.
//!
//! ## Verificação de snapshot
//!
//! Entre a varredura e a limpeza o uninstaller pode ter criado arquivos (log de
//! desinstalação, cache). `matches_snapshot` compara o conjunto de filhos com o
//! visto na varredura e recusa a remoção quando algo **novo** apareceu: é
//! exatamente o cenário em que apagar por engano destruiria dado novo.

use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;

#[cfg(windows)]
use super::installed::parse_app_id;
use super::installed::{self, InstalledApp};
#[cfg(windows)]
use super::launcher;
use super::launcher::UninstallLaunchPreview;
use super::platform::{self, RestorePointOutcome};
#[cfg(windows)]
use super::registry::RegHandle;
use super::residue::{self, SnapshotEntry, UninstallTargets};

/// Teto de espera do desinstalador. Passado isso, o Pulse **não** mata o
/// processo — matar um instalador no meio deixa o sistema inconsistente.
pub(super) const UNINSTALLER_TIMEOUT: Duration = Duration::from_secs(900);
/// Espera extra pela removal da chave de desinstalação: muitos instaladores
/// terminam o processo antes de limpar o registro.
pub(super) const REGISTRY_SETTLE_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Clone)]
pub struct Session {
    token: String,
    app_id: String,
    #[cfg(unix)]
    app: InstalledApp,
    targets: UninstallTargets,
    registry_snapshot: Vec<SnapshotEntry>,
    folder_snapshot: Vec<SnapshotEntry>,
    created_at: Instant,
    restore_point: Option<RestorePointOutcome>,
}

static SESSIONS: Mutex<Vec<Session>> = Mutex::new(Vec::new());

/// Sessões são de uso único: uma desinstalação não pode vazar para a próxima.
const MAX_SESSIONS: usize = 8;

/// Identificador de sessão único por chamada: dois apps abertos na mesma
/// milissegada não podem colidir.
fn new_token() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    format!(
        "{}-{}-{}",
        now_unix_ms(),
        COUNTER.fetch_add(1, Ordering::Relaxed),
        std::process::id()
    )
}

fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

pub fn find_app(app_id: &str) -> Option<InstalledApp> {
    installed::collect_cached()
        .apps
        .into_iter()
        .find(|app| app.id == app_id)
}

fn register_session(session: Session) {
    if let Ok(mut guard) = SESSIONS.lock() {
        // Expiração por tempo: um app reinstalado entre a varredura e a limpeza
        // precisa gerar um snapshot novo, não reaproveitar o antigo.
        guard.retain(|item| item.created_at.elapsed() < Duration::from_secs(1800));
        guard.push(session);
        let overflow = guard.len().saturating_sub(MAX_SESSIONS);
        guard.drain(0..overflow);
    }
}

fn take_session(token: &str) -> Option<Session> {
    let mut guard = SESSIONS.lock().ok()?;
    let position = guard.iter().position(|item| item.token == token)?;
    Some(guard.remove(position))
}

fn touch_session(session: &Session) {
    if let Ok(mut guard) = SESSIONS.lock() {
        guard.retain(|item| item.created_at.elapsed() < Duration::from_secs(1800));
        guard.push(Session {
            token: session.token.clone(),
            app_id: session.app_id.clone(),
            #[cfg(unix)]
            app: session.app.clone(),
            targets: session.targets.clone(),
            registry_snapshot: session.registry_snapshot.clone(),
            folder_snapshot: session.folder_snapshot.clone(),
            created_at: Instant::now(),
            restore_point: session.restore_point.clone(),
        });
        let overflow = guard.len().saturating_sub(MAX_SESSIONS);
        guard.drain(0..overflow);
    }
}

fn take_snapshot(targets: &UninstallTargets) -> (Vec<SnapshotEntry>, Vec<SnapshotEntry>) {
    let registry = residue::snapshot_registry(&targets.registry_keys);
    let folders = targets
        .folders
        .iter()
        .map(|folder| residue::snapshot_folder(Path::new(&folder.path)))
        .collect();
    (registry, folders)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UninstallSession {
    pub token: String,
    pub targets: UninstallTargets,
    /// Como o desinstalador será executado (ou o motivo de não dar para
    /// executar), calculado antes do clique — a tela mostra o método real em
    /// vez de descobrir o problema depois.
    pub launch: UninstallLaunchPreview,
    pub elevated: bool,
    pub restore_point_supported: bool,
    pub restore_point_unavailable_reason: Option<String>,
    pub started_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UninstallerOutcome {
    pub started: bool,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    /// `true` quando o próprio Windows deixou de listar o app — prova de que o
    /// desinstalador terminou de verdade.
    pub entry_removed: bool,
    pub detection_note: Option<String>,
    pub messages: Vec<String>,
    pub restore_point: Option<RestorePointOutcome>,
    pub targets: UninstallTargets,
    pub finished_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupItemResult {
    pub id: String,
    pub path: String,
    pub removed: bool,
    pub freed_bytes: Option<u64>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupReport {
    pub registry_selected: usize,
    pub registry_removed: usize,
    pub folder_selected: usize,
    pub folder_removed: usize,
    pub freed_bytes: u64,
    pub items: Vec<CleanupItemResult>,
    pub finished_at_unix_ms: u64,
}

/// Divide uma linha de comando do Windows em programa + argumentos.
///
/// Implementado aqui, e não com `CommandLineToArgvW`, por dois motivos: é
/// lógica pura (testável) e não exige gerenciar a memória que a API aloca.
/// Regras: aspas duplas agrupam, `\"` e `\\` são escape dentro de aspas.
pub fn split_command_line(line: &str) -> Option<(String, Vec<String>)> {
    let characters: Vec<char> = line.trim().chars().collect();
    let mut parts: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut index = 0usize;
    let mut produced = false;

    while index < characters.len() {
        let character = characters[index];
        if in_quotes {
            match character {
                '\\' => {
                    let mut backslashes = 0usize;
                    while index < characters.len() && characters[index] == '\\' {
                        backslashes += 1;
                        index += 1;
                    }
                    if index < characters.len() && characters[index] == '"' {
                        for _ in 0..(backslashes / 2) {
                            current.push('\\');
                        }
                        if backslashes.is_multiple_of(2) {
                            in_quotes = false;
                            index += 1;
                        } else {
                            current.push('"');
                            index += 1;
                        }
                    } else {
                        for _ in 0..backslashes {
                            current.push('\\');
                        }
                    }
                    continue;
                }
                '"' => {
                    in_quotes = false;
                    index += 1;
                    produced = true;
                    continue;
                }
                _ => {
                    current.push(character);
                    index += 1;
                    continue;
                }
            }
        }
        match character {
            '"' => {
                in_quotes = true;
                produced = true;
                index += 1;
            }
            character if character.is_whitespace() => {
                if produced {
                    parts.push(std::mem::take(&mut current));
                    produced = false;
                }
                index += 1;
            }
            _ => {
                current.push(character);
                produced = true;
                index += 1;
            }
        }
    }
    if in_quotes {
        return None;
    }
    if produced {
        parts.push(current);
    }
    if parts.is_empty() {
        return None;
    }
    let program = parts.remove(0);
    if program.trim().is_empty() {
        return None;
    }
    Some((program, parts))
}

/// Códigos NTSTATUS: são `u32` com o bit alto ligado, então só compilam como
/// `i32` via cast explícito — e `cast` não é válido em padrão de `match`.
const STATUS_DLL_NOT_FOUND: i32 = 0xC0000135u32 as i32;
const STATUS_ENTRYPOINT_NOT_FOUND: i32 = 0xC0000139u32 as i32;
const STATUS_IMAGE_MACHINE_MISMATCH: i32 = 0xC000007Bu32 as i32;

/// Códigos de saída do Windows Installer e do Windows em geral. Traduzir
/// aqui evita que a UI mostre "erro 1603" para o usuário.
pub fn describe_exit_code(exit_code: i32) -> Vec<String> {
    match exit_code {
        0 => vec!["O desinstalador terminou com sucesso".to_string()],
        1603 | 1618 | 1619 => vec![
            format!("O Windows Installer falhou (código {})", exit_code),
            "O fabricante pode exigir a versão anterior do produto instalada ou o cancelamento do reinício pendente.".to_string(),
        ],
        3010 => vec![
            "O produto foi removido, mas o Windows precisa reiniciar para concluir".to_string(),
        ],
        1602 => vec!["O usuário cancelou a desinstalação".to_string()],
        1605 => vec!["O produto não está instalado segundo o Windows Installer".to_string()],
        STATUS_DLL_NOT_FOUND => {
            vec!["Falta um componente do Windows para executar o desinstalador".to_string()]
        }
        STATUS_ENTRYPOINT_NOT_FOUND | STATUS_IMAGE_MACHINE_MISMATCH => vec![
            "O desinstalador é de uma arquitetura diferente da deste computador".to_string(),
        ],
        other => vec![format!("O desinstalador terminou com código {}", other)],
    }
}

/// Prévia do plano de execução. No Windows vem do `launcher` (MSI, caminho
/// com variável de ambiente, nome sem diretório); fora dele o gerenciador de
/// pacotes do sistema é quem desinstala.
#[cfg(windows)]
fn launch_preview(targets: &UninstallTargets) -> UninstallLaunchPreview {
    launcher::preview_for_targets(targets)
}

#[cfg(unix)]
fn launch_preview(_targets: &UninstallTargets) -> UninstallLaunchPreview {
    UninstallLaunchPreview {
        method: "package_manager".to_string(),
        method_label: "Gerenciador do sistema".to_string(),
        program: None,
        args: Vec::new(),
        detail: None,
    }
}

#[tauri::command]
pub async fn start_uninstall_session(app_id: String) -> Result<UninstallSession, String> {
    // Uma única enumeração do inventário: procurar o app e varrer os resíduos
    // são o mesmo trabalho. Três varreduras completas por sessão travariam a UI.
    let scan_id = app_id.clone();
    let scanned = tauri::async_runtime::spawn_blocking(move || {
        let app = find_app(&scan_id)?;
        if let Some(reason) = &app.protected_reason {
            return Some(Err(format!(
                "O Pulse não desinstala {}: {reason}.",
                app.display_name
            )));
        }
        let targets = residue::scan(&app);
        Some(Ok((app, targets)))
    })
    .await
    .map_err(|_| "A análise de resíduos foi interrompida".to_string())?;
    let (app, targets) = match scanned {
        Some(Ok(pair)) => pair,
        Some(Err(reason)) => return Err(reason),
        None => {
            return Err("Este programa não está mais registrado. Atualize a lista.".to_string());
        }
    };
    #[cfg(not(unix))]
    let _ = app;

    // O snapshot percorre até 20 mil itens por pasta: em thread de I/O, nunca
    // no runtime do Tauri (AGENTS.md §3.1).
    let snapshot_targets = targets.clone();
    let (registry_snapshot, folder_snapshot) =
        tauri::async_runtime::spawn_blocking(move || take_snapshot(&snapshot_targets))
            .await
            .unwrap_or((Vec::new(), Vec::new()));
    let capabilities = platform::capabilities();
    let app_id = targets.app_id.clone();
    let token = new_token();
    let launch = launch_preview(&targets);

    let session = UninstallSession {
        token: token.clone(),
        targets,
        launch,
        elevated: capabilities.elevated,
        restore_point_supported: capabilities.restore_point_supported,
        restore_point_unavailable_reason: capabilities.restore_point_unavailable_reason,
        started_at_unix_ms: now_unix_ms(),
    };

    register_session(Session {
        token,
        app_id,
        #[cfg(unix)]
        app,
        targets: session.targets.clone(),
        registry_snapshot,
        folder_snapshot,
        created_at: Instant::now(),
        restore_point: None,
    });

    Ok(session)
}

/// Etapas 1 e 2 do modal: grava o ponto de restauração (se pedido) e roda o
/// desinstalador padrão do fabricante (ou gerenciador no Linux/macOS),
/// aguardando o fim de verdade.
#[tauri::command]
pub async fn run_app_uninstaller(
    session_token: String,
    create_restore_point: Option<bool>,
) -> Result<UninstallerOutcome, String> {
    let mut session = take_session(&session_token)
        .ok_or_else(|| "Sessão de desinstalação expirou. Abra a lista novamente.".to_string())?;

    let wants_restore_point = create_restore_point.unwrap_or(false);
    let restore_point = if wants_restore_point {
        let description = format!(
            "Pulse antes de desinstalar {}",
            session.targets.display_name
        );
        Some(
            tauri::async_runtime::spawn_blocking(move || {
                platform::create_restore_point(&description)
            })
            .await
            .map_err(|_| "A criação do ponto de restauração foi interrompida".to_string())?,
        )
    } else {
        None
    };

    #[cfg(windows)]
    let (exit_code, timed_out, entry_removed, detection_note, messages, targets) = {
        let launch = match launcher::plan_for_targets(&session.targets) {
            Ok(launch) => launch,
            Err(error) => {
                touch_session(&session);
                return Err(error.message());
            }
        };
        let mut prelude: Vec<String> = Vec::new();
        if let Some(note) = &launch.note {
            prelude.push(note.clone());
        }
        prelude.push(format!("Comando: {}", launch.command_line()));

        let started_at = Instant::now();
        let running_app_id = session.app_id.clone();
        let program = launch.program.clone();
        let args = launch.args.clone();
        let outcome = tauri::async_runtime::spawn_blocking(move || {
            wait_for_uninstaller(&program, &args, started_at, &running_app_id)
        })
        .await
        .map_err(|_| "A execução do desinstalador foi interrompida".to_string())?;

        if !outcome.started {
            session.restore_point = restore_point;
            touch_session(&session);
            return Err(outcome
                .detection_note
                .unwrap_or_else(|| "O desinstalador não pôde ser iniciado.".to_string()));
        }

        let RunOutcome {
            started: _,
            exit_code,
            timed_out,
            entry_removed,
            detection_note,
            messages: run_messages,
        } = outcome;
        let mut messages = prelude;
        messages.extend(run_messages);

        let app_id = session.app_id.clone();
        // Atualiza o inventário e revarre os resíduos: o que sobrou só é conhecido
        // depois que o desinstalador terminou.
        installed::invalidate_cache();
        let fresh = tauri::async_runtime::spawn_blocking(move || {
            find_app(&app_id).map(|app| residue::scan(&app))
        })
        .await
        .unwrap_or(None);

        // Sem varredura nova (o uninstaller removeu a chave), a lista fica vazia em
        // vez de repetir a antiga: oferecer de novo o que já foi removido seria
        // mentira.
        let targets = fresh.unwrap_or_else(|| UninstallTargets {
            registry_keys: Vec::new(),
            folders: Vec::new(),
            skipped_reason: Some(
                "O programa não está mais registrado; não há resíduos a analisar.".to_string(),
            ),
            ..session.targets.clone()
        });
        (
            exit_code,
            timed_out,
            entry_removed,
            detection_note,
            messages,
            targets,
        )
    };

    #[cfg(unix)]
    let (exit_code, timed_out, entry_removed, detection_note, messages, targets) = {
        let app_for_run = session.app.clone();
        let outcome =
            tauri::async_runtime::spawn_blocking(move || super::uninstall_unix::run(&app_for_run))
                .await
                .map_err(|_| "A execução do desinstalador foi interrompida".to_string())?;

        if !outcome.started {
            session.restore_point = restore_point;
            touch_session(&session);
            return Err(outcome
                .detection_note
                .unwrap_or_else(|| "O desinstalador não pôde ser iniciado.".to_string()));
        }

        // Atualiza o inventário e revarre os resíduos reais que ficaram na pasta
        // pessoal: no Linux/macOS o gerenciador remove o app mas preserva os
        // dados do usuário, que precisam ser reanalisados usando o app da sessão.
        installed::invalidate_cache();
        let app_for_rescan = session.app.clone();
        let targets = tauri::async_runtime::spawn_blocking(move || residue::scan(&app_for_rescan))
            .await
            .unwrap_or_else(|_| UninstallTargets {
                registry_keys: Vec::new(),
                folders: Vec::new(),
                skipped_reason: Some(
                    "A reanálise de resíduos após a desinstalação foi interrompida.".to_string(),
                ),
                ..session.targets.clone()
            });
        (
            outcome.exit_code,
            outcome.timed_out,
            outcome.entry_removed,
            outcome.detection_note,
            outcome.messages,
            targets,
        )
    };

    let snapshot_targets = targets.clone();
    let (registry_snapshot, folder_snapshot) =
        tauri::async_runtime::spawn_blocking(move || take_snapshot(&snapshot_targets))
            .await
            .unwrap_or((Vec::new(), Vec::new()));

    session.targets = targets.clone();
    session.registry_snapshot = registry_snapshot;
    session.folder_snapshot = folder_snapshot;
    session.restore_point = restore_point.clone();
    touch_session(&session);

    Ok(UninstallerOutcome {
        started: true,
        exit_code,
        timed_out,
        entry_removed,
        detection_note,
        messages,
        restore_point,
        targets,
        finished_at_unix_ms: now_unix_ms(),
    })
}

/// Alguns instaladores registram o `UninstallString` sem aspas
/// (`C:\Program Files\App\unins.exe /q`). O parser, corretamente, devolve
/// `C:\Program` como programa — então remontamos os tokens enquanto o arquivo
/// não existir, em vez de tentar executar um caminho que não existe.
pub fn resolve_uninstaller_program(
    program: String,
    args: Vec<String>,
) -> (Option<String>, Vec<String>) {
    if Path::new(&program).exists() {
        return (Some(program), args);
    }
    let mut tokens = vec![program];
    tokens.extend(args);
    for take in 2..=tokens.len().min(6) {
        let candidate = tokens[..take].join(" ");
        if Path::new(&candidate).exists() {
            return (Some(candidate), tokens[take..].to_vec());
        }
    }
    (None, tokens)
}

#[cfg(windows)]
struct RunOutcome {
    started: bool,
    exit_code: Option<i32>,
    timed_out: bool,
    entry_removed: bool,
    detection_note: Option<String>,
    messages: Vec<String>,
}

#[cfg(windows)]
fn wait_for_uninstaller(
    program: &str,
    args: &[String],
    started_at: Instant,
    app_id: &str,
) -> RunOutcome {
    let mut command = std::process::Command::new(program);
    command.args(args);
    // O desinstalador é interativo por definição; nada de `CREATE_NO_WINDOW`.
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            // Se o spawn falhou (ex.: erro 740 ERROR_ELEVATION_REQUIRED, PermissionDenied ou
            // qualquer restrição de contexto), tenta invocar com elevação administrativa (UAC).
            let elevated = wait_for_elevated_uninstaller(program, args, started_at, app_id);
            if elevated.started {
                return elevated;
            }
            // Se o usuário cancelou o UAC ou houve erro específico na tentativa de elevação,
            // reporta a nota gerada pelo fallback.
            if let Some(ref note) = elevated.detection_note {
                if note.contains("UAC")
                    || note.contains("administrador")
                    || note.contains("elevação")
                {
                    return elevated;
                }
            }
            return RunOutcome {
                started: false,
                exit_code: None,
                timed_out: false,
                entry_removed: false,
                detection_note: Some(format!(
                    "Não foi possível executar {}: {}",
                    program,
                    describe_spawn_error(&error, program)
                )),
                messages: Vec::new(),
            };
        }
    };

    let mut exit_code = None;
    let mut timed_out = false;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                exit_code = status.code();
                break;
            }
            Ok(None) => {}
            Err(_) => {
                return RunOutcome {
                    started: true,
                    exit_code: None,
                    timed_out: false,
                    entry_removed: false,
                    detection_note: Some(
                        "O desinstalador foi encerrado de forma inesperada.".to_string(),
                    ),
                    messages: Vec::new(),
                }
            }
        }
        if started_at.elapsed() >= UNINSTALLER_TIMEOUT {
            timed_out = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(700));
    }

    let mut messages = exit_code.map(describe_exit_code).unwrap_or_default();
    if timed_out {
        messages.push(
            "O desinstalador continua em execução e o Pulse parou de aguardá-lo. Confira na tela se a remoção terminou.".to_string(),
        );
    }

    let entry_removed = if timed_out {
        false
    } else {
        wait_for_entry_removal(app_id)
    };
    let detection_note = if entry_removed || timed_out {
        None
    } else {
        Some(
            "A janela do desinstalador fechou, mas o Windows ainda lista este programa. A limpeza de resíduos não foi recomendada.".to_string(),
        )
    };

    RunOutcome {
        started: true,
        exit_code,
        timed_out,
        entry_removed,
        detection_note,
        messages,
    }
}

pub fn is_elevation_required_error(error: &std::io::Error) -> bool {
    // Código Win32 740 = ERROR_ELEVATION_REQUIRED
    error.raw_os_error() == Some(740) || error.kind() == std::io::ErrorKind::PermissionDenied
}

pub fn format_command_line_args(args: &[String]) -> String {
    args.iter()
        .map(|arg| {
            if arg.contains(' ') || arg.contains('\t') || arg.contains('"') || arg.is_empty() {
                let escaped = arg.replace('"', "\\\"");
                format!("\"{}\"", escaped)
            } else {
                arg.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(windows)]
fn wait_for_elevated_uninstaller(
    program: &str,
    args: &[String],
    started_at: Instant,
    app_id: &str,
) -> RunOutcome {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let verb: Vec<u16> = std::ffi::OsStr::new("runas")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let file: Vec<u16> = std::ffi::OsStr::new(program)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let formatted_args = format_command_line_args(args);
    let params: Vec<u16> = std::ffi::OsStr::new(&formatted_args)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let dir: Option<Vec<u16>> = std::path::Path::new(program).parent().map(|p| {
        p.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    });

    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: if formatted_args.is_empty() {
            PCWSTR::null()
        } else {
            PCWSTR(params.as_ptr())
        },
        lpDirectory: dir
            .as_ref()
            .map_or_else(PCWSTR::null, |dir_utf16| PCWSTR(dir_utf16.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };

    if let Err(err) = unsafe { ShellExecuteExW(&mut info) } {
        let code = err.code().0 as u32;
        let note =
            if code == 1223 || code == 0x8007_04C7 || err.code() == ERROR_CANCELLED.to_hresult() {
                "A solicitação de permissão de administrador (UAC) foi cancelada pelo usuário."
                    .to_string()
            } else {
                format!(
                    "Não foi possível executar {} com elevação: {}",
                    program, err
                )
            };
        return RunOutcome {
            started: false,
            exit_code: None,
            timed_out: false,
            entry_removed: false,
            detection_note: Some(note),
            messages: Vec::new(),
        };
    }

    let h_process = info.hProcess;
    let mut exit_code = None;
    let mut timed_out = false;

    if !h_process.is_invalid() {
        loop {
            let wait_res = unsafe { WaitForSingleObject(h_process, 700) };
            if wait_res == WAIT_OBJECT_0 {
                let mut code: u32 = 0;
                if unsafe { GetExitCodeProcess(h_process, &mut code) }.is_ok() {
                    exit_code = Some(code as i32);
                }
                break;
            }
            if started_at.elapsed() >= UNINSTALLER_TIMEOUT {
                timed_out = true;
                break;
            }
        }
        unsafe {
            let _ = CloseHandle(h_process);
        }
    } else {
        // Se hProcess for inválido (processo delegado pelo shell), aguarda pela chave de registro
        let deadline = started_at + UNINSTALLER_TIMEOUT;
        loop {
            if !app_entry_exists(app_id) {
                break;
            }
            if Instant::now() >= deadline {
                timed_out = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(700));
        }
    }

    let mut messages = exit_code.map(describe_exit_code).unwrap_or_default();
    if timed_out {
        messages.push(
            "O desinstalador continua em execução e o Pulse parou de aguardá-lo. Confira na tela se a remoção terminou.".to_string(),
        );
    }

    let entry_removed = if timed_out {
        false
    } else {
        wait_for_entry_removal(app_id)
    };
    let detection_note = if entry_removed || timed_out {
        None
    } else {
        Some(
            "A janela do desinstalador fechou, mas o Windows ainda lista este programa. A limpeza de resíduos não foi recomendada.".to_string(),
        )
    };

    RunOutcome {
        started: true,
        exit_code,
        timed_out,
        entry_removed,
        detection_note,
        messages,
    }
}

#[cfg(windows)]
fn describe_spawn_error(error: &std::io::Error, program: &str) -> String {
    use std::io::ErrorKind;
    match error.kind() {
        ErrorKind::NotFound => format!(
            "o arquivo '{}' não existe mais (o instalador foi removido)",
            program
        ),
        ErrorKind::PermissionDenied => {
            "o Windows exigiu elevação e a permissão não foi concedida".to_string()
        }
        _ => format!("{}", error),
    }
}

/// Enquanto o item ainda estiver registrado, afirmar "terminou" seria mentira:
/// a remoção da chave é a única prova observável de conclusão.
#[cfg(windows)]
fn wait_for_entry_removal(app_id: &str) -> bool {
    let deadline = Instant::now() + REGISTRY_SETTLE_TIMEOUT;
    loop {
        if !app_entry_exists(app_id) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(1200));
    }
}

/// Existence check sem custo de inventário: usa a última chave conhecida pelo
/// chamador. Mantido separado para que o poll não reenumere o sistema.
pub fn app_entry_exists(app_id: &str) -> bool {
    #[cfg(windows)]
    {
        match parse_app_id(app_id) {
            Some((hive, view, subkey)) => RegHandle::exists(hive, &subkey, view),
            None => false,
        }
    }
    #[cfg(unix)]
    {
        super::uninstall_unix::is_present(app_id)
    }
}

#[tauri::command]
pub async fn cleanup_uninstall_residue(
    session_token: String,
    registry_ids: Vec<String>,
    folder_paths: Vec<String>,
) -> Result<CleanupReport, String> {
    let session = take_session(&session_token)
        .ok_or_else(|| "Sessão de desinstalação expirou. Abra a lista novamente.".to_string())?;

    let computation = tauri::async_runtime::spawn_blocking({
        let session = session.clone();
        move || cleanup_with_session(&session, registry_ids, folder_paths)
    })
    .await;

    match computation {
        Ok(Ok((report, refreshed_folders, refreshed_registry))) => {
            let mut updated = session;
            updated.folder_snapshot = refreshed_folders;
            updated.registry_snapshot = refreshed_registry;
            touch_session(&updated);
            Ok(report)
        }
        // Item recusado não pode derrubar a sessão: o usuário corrigiu a marcação
        // e tenta de novo sem reabrir a lista.
        Ok(Err(message)) => {
            touch_session(&session);
            Err(message)
        }
        Err(_) => {
            touch_session(&session);
            Err("A limpeza foi interrompida".to_string())
        }
    }
}

/// Cada id recebido do front precisa existir **na sessão** e no snapshot: é a
/// barreira contra um `invoke` forjado com caminho de sistema.
type CleanupComputation = (CleanupReport, Vec<SnapshotEntry>, Vec<SnapshotEntry>);

fn cleanup_with_session(
    session: &Session,
    registry_ids: Vec<String>,
    folder_paths: Vec<String>,
) -> Result<CleanupComputation, String> {
    let deadline = residue::now_deadline();
    let shell_patterns = residue::shell_folder_patterns();
    let other_dirs = residue::other_install_dirs_excluding(&session.app_id);
    let mut items: Vec<CleanupItemResult> = Vec::new();
    let mut registry_removed = 0usize;
    let mut folder_removed = 0usize;
    let mut freed_bytes = 0u64;
    let mut refreshed_folders = session.folder_snapshot.clone();
    let mut refreshed_registry = session.registry_snapshot.clone();
    let registry_selected = registry_ids.len();
    let folder_selected = folder_paths.len();

    for id in registry_ids {
        let Some(key) = session
            .targets
            .registry_keys
            .iter()
            .find(|key| key.id == id)
        else {
            return Err(format!(
                "A chave {} não faz parte desta sessão de desinstalação",
                id
            ));
        };
        let snapshot = session
            .folder_snapshot
            .iter()
            .chain(session.registry_snapshot.iter())
            .find(|entry| entry.id == id);
        if snapshot.is_none() {
            return Err(format!(
                "A chave {} não foi registrada na varredura desta sessão",
                id
            ));
        }
        let result = residue::remove_registry_key(key);
        let removed = result.is_ok();
        if removed {
            registry_removed += 1;
            // Reenviar o mesmo id não pode contar duas remoções.
            if let Some(entry) = refreshed_registry.iter_mut().find(|entry| entry.id == id) {
                entry.existed = false;
            }
        }
        items.push(CleanupItemResult {
            id: id.clone(),
            path: key.path.clone(),
            removed,
            freed_bytes: None,
            message: match result {
                Ok(()) => "Chave removida".to_string(),
                Err(message) => message,
            },
        });
    }

    for path in folder_paths {
        let normalized = residue::normalize(Path::new(&path));
        let Some(root) = session
            .targets
            .folders
            .iter()
            .find(|folder| is_inside_tree(&folder.path, &normalized))
            .cloned()
        else {
            return Err(format!(
                "{} não pertence a nenhum item analisado nesta sessão",
                path
            ));
        };
        if let Some(reason) = &root.blocked_reason {
            return Err(format!("{}: {}", normalized, reason));
        }
        if let Some(reason) =
            residue::folder_deletion_veto(&normalized, &shell_patterns, &other_dirs)
        {
            return Err(format!("{}: {}", normalized, reason));
        }
        // O snapshot é da raiz: remover uma subpasta isolada exigiria um
        // snapshot próprio, e comparar o da raiz com a subpasta nunca casaria.
        // Preferimos recusar com motivo explícito a aceitar uma remoção sem
        // prova.
        if normalized != residue::normalize(Path::new(&root.path)) {
            return Err(format!(
                "{} está dentro de um item já analisado; marque a pasta raiz para remover a subárvore",
                normalized
            ));
        }
        let current = residue::snapshot_folder(Path::new(&normalized));
        let allowed = session
            .folder_snapshot
            .iter()
            .find(|entry| entry.id == root.path)
            .map(|snapshot| residue::matches_snapshot(snapshot, &current))
            .unwrap_or(false);
        if !allowed {
            let incomplete = session
                .folder_snapshot
                .iter()
                .find(|entry| entry.id == root.path)
                .map(|entry| !entry.complete)
                .unwrap_or(false);
            return Err(if incomplete {
                format!(
                    "{} tem conteúdo acima do limite de análise; o Pulse não apaga o que não conseguiu ver por completo",
                    normalized
                )
            } else {
                format!(
                    "{} mudou depois da varredura; revise a lista antes de remover",
                    normalized
                )
            });
        }
        // A raiz consumida some do snapshot: reenviar o mesmo item na próxima
        // chamada precisa falhar em vez de apagar de novo.
        if let Some(entry) = refreshed_folders
            .iter_mut()
            .find(|entry| entry.id == root.path)
        {
            entry.existed = false;
        }

        match residue::remove_folder(
            Path::new(&normalized),
            deadline,
            &shell_patterns,
            &other_dirs,
        ) {
            Ok(freed) => {
                folder_removed += 1;
                freed_bytes = freed_bytes.saturating_add(freed);
                items.push(CleanupItemResult {
                    id: normalized.clone(),
                    path: normalized,
                    removed: true,
                    freed_bytes: Some(freed),
                    message: "Pasta removida".to_string(),
                });
            }
            Err(message) => items.push(CleanupItemResult {
                id: path.clone(),
                path: normalized,
                removed: false,
                freed_bytes: None,
                message,
            }),
        }
    }

    let report = CleanupReport {
        registry_selected,
        registry_removed,
        folder_selected,
        folder_removed,
        freed_bytes,
        items,
        finished_at_unix_ms: now_unix_ms(),
    };
    Ok((report, refreshed_folders, refreshed_registry))
}

/// `true` quando `candidate` é a própria raiz ou está dentro dela. É o que
/// impede o front de pedir a remoção de uma pasta de sistema a partir de uma
/// raiz analisada.
pub fn is_inside_tree(root: &str, candidate: &str) -> bool {
    #[cfg(windows)]
    {
        is_inside_tree_windows(root, candidate)
    }
    #[cfg(unix)]
    {
        residue::unix::is_inside_tree(root, candidate)
    }
}

pub fn is_inside_tree_windows(root: &str, candidate: &str) -> bool {
    let root = residue::normalize_windows(Path::new(root)).to_lowercase();
    let candidate = residue::normalize_windows(Path::new(candidate)).to_lowercase();
    if root.is_empty() || candidate.is_empty() {
        return false;
    }
    candidate == root
        || (candidate.len() > root.len()
            && candidate.starts_with(&root)
            && candidate.as_bytes().get(root.len()) == Some(&b'\\'))
}

#[tauri::command]
pub fn cancel_uninstall_session(session_token: String) -> bool {
    if let Ok(mut guard) = SESSIONS.lock() {
        let before = guard.len();
        guard.retain(|session| session.token != session_token);
        return guard.len() != before;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_de_comando_com_caminho_espacado() {
        let (program, args) = split_command_line(r#""C:\Program Files\Foto\unins000.exe" /SILENT"#)
            .expect("deve separar");
        assert_eq!(program, r"C:\Program Files\Foto\unins000.exe");
        assert_eq!(args, vec!["/SILENT".to_string()]);
    }

    #[test]
    fn split_de_comando_msi() {
        let (program, args) =
            split_command_line(r#"MsiExec.exe /X{ABCD-1234} /qn"#).expect("deve separar");
        assert_eq!(program, "MsiExec.exe");
        assert_eq!(args, vec!["/X{ABCD-1234}".to_string(), "/qn".to_string()]);
    }

    #[test]
    fn split_de_comando_invalido() {
        assert!(split_command_line("").is_none());
        assert!(split_command_line("   ").is_none());
        assert!(split_command_line(r#""aberto.exe"#).is_none());
    }

    #[test]
    fn split_preserva_argumentos_vazios_entre_aspas() {
        let (program, args) = split_command_line(r#""C:\a.exe" "" /flag"#).expect("deve separar");
        assert_eq!(program, r"C:\a.exe");
        assert_eq!(args, vec!["".to_string(), "/flag".to_string()]);
    }

    #[test]
    fn containment_de_arvore() {
        assert!(is_inside_tree_windows(
            r"C:\Program Files\Foto",
            r"C:\Program Files\Foto\sub\a.txt"
        ));
        assert!(is_inside_tree_windows(
            r"C:\Program Files\Foto",
            r"C:\Program Files\Foto"
        ));
        assert!(!is_inside_tree_windows(
            r"C:\Program Files\Foto",
            r"C:\Program Files\Fotografia\x"
        ));
        assert!(!is_inside_tree_windows(
            r"C:\Program Files\Foto",
            r"C:\Windows\x"
        ));
        assert!(!is_inside_tree_windows("", r"C:\Windows"));
    }

    #[cfg(unix)]
    #[test]
    fn containment_de_arvore_unix() {
        assert!(is_inside_tree(
            "/home/u/.config/Foto",
            "/home/u/.config/Foto/sub/a.txt"
        ));
        assert!(is_inside_tree(
            "/home/u/.config/Foto",
            "/home/u/.config/Foto"
        ));
        assert!(!is_inside_tree(
            "/home/u/.config/Foto",
            "/home/u/.config/Fotografia/x"
        ));
        assert!(!is_inside_tree("/home/u/.config/Foto", "/etc/passwd"));
    }

    #[cfg(unix)]
    #[test]
    fn cleanup_recusa_item_fora_da_sessao_e_item_bloqueado() {
        use super::super::installed_unix::{base_app, SOURCE_DEB};
        use super::super::residue::FolderNode;

        let blocked_path = "/home/u/.config/compartilhado".to_string();
        let session = Session {
            token: "tok".to_string(),
            app_id: "deb|system|meuapp".to_string(),
            app: base_app(
                SOURCE_DEB,
                "system",
                "meuapp",
                "Meu App".to_string(),
                "Pacote deb meuapp".to_string(),
            ),
            targets: UninstallTargets {
                app_id: "deb|system|meuapp".to_string(),
                display_name: "Meu App".to_string(),
                publisher: None,
                version: None,
                uninstall_string: None,
                install_location: None,
                is_msi: false,
                registry_keys: Vec::new(),
                folders: vec![FolderNode {
                    id: blocked_path.clone(),
                    name: "compartilhado".to_string(),
                    kind: "folder".to_string(),
                    path: blocked_path.clone(),
                    size_bytes: None,
                    child_count: None,
                    children: None,
                    blocked_reason: Some(
                        "O nome também identifica outro programa instalado".to_string(),
                    ),
                    truncated: None,
                }],
                skipped_reason: None,
            },
            registry_snapshot: Vec::new(),
            folder_snapshot: Vec::new(),
            created_at: Instant::now(),
            restore_point: None,
        };

        let outside = cleanup_with_session(&session, vec![], vec!["/etc/hosts".to_string()]);
        assert!(
            outside.is_err(),
            "caminho fora da sessão precisa ser recusado"
        );

        let blocked = cleanup_with_session(&session, vec![], vec![blocked_path]);
        assert!(
            blocked.is_err_and(|msg| msg.contains("outro programa")),
            "pasta marcada como bloqueada na varredura precisa ser recusada"
        );
    }

    #[test]
    fn resolve_de_programa_com_espaco_sem_aspas() {
        let (program, args) = resolve_uninstaller_program(
            "C:\\Program".to_string(),
            vec!["Files\\App\\unins.exe".to_string(), "/q".to_string()],
        );
        if program.is_some() {
            assert!(Path::new(program.as_deref().unwrap()).exists());
            assert_eq!(args, vec!["/q".to_string()]);
        } else {
            // Sem o arquivo no disco de teste, o fallback é "não encontrado" —
            // nunca um caminho inventado.
            assert!(args.contains(&"/q".to_string()));
        }
    }

    #[test]
    fn resolve_de_programa_inexistente() {
        let (program, args) =
            resolve_uninstaller_program("nao-existe.exe".to_string(), vec!["/x".to_string()]);
        assert!(program.is_none());
        assert_eq!(args.len(), 2);
    }

    #[test]
    fn exit_codes_sao_traduzidos() {
        assert!(describe_exit_code(0)[0].contains("sucesso"));
        assert!(describe_exit_code(3010)[0].contains("reiniciar"));
        assert!(describe_exit_code(1603)[0].contains("Windows Installer"));
        assert!(describe_exit_code(9999)[0].contains("9999"));
    }

    #[test]
    fn format_args_escapa_espacos_e_aspas() {
        let args = vec![
            "/flag".to_string(),
            "C:\\Program Files\\App".to_string(),
            "with \"quotes\"".to_string(),
            "".to_string(),
            "normal".to_string(),
        ];
        let formatted = format_command_line_args(&args);
        assert_eq!(
            formatted,
            r#"/flag "C:\Program Files\App" "with \"quotes\"" "" normal"#
        );
    }

    #[test]
    fn deteccao_de_erro_de_elevacao() {
        let err_740 = std::io::Error::from_raw_os_error(740);
        assert!(is_elevation_required_error(&err_740));

        let err_perm = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "access denied");
        assert!(is_elevation_required_error(&err_perm));

        let err_other = std::io::Error::new(std::io::ErrorKind::NotFound, "not found");
        assert!(!is_elevation_required_error(&err_other));
    }
}
