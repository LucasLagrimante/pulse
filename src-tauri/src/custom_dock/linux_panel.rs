//! Oculta o painel do KDE Plasma enquanto o Pulse Shell está ativo, de forma
//! reversível.
//!
//! O Plasma expõe o JavaScript do shell em D-Bus
//! (`org.kde.plasmashell /PlasmaShell evaluateScript`). Para cada painel
//! (`panels()`) guardamos `hiding` e a espessura (`height`) e **encolhemos o painel
//! para a espessura mínima** (o Plasma limita a ~10 px), liberando a área. O
//! `hiding="autohide"` foi descartado: no X11 desta configuração o plasmashell
//! deixa a janela do painel mapeada na posição original (só marca
//! `_NET_WM_STATE_HIDDEN` e zera o strut), e o desktop mostra um "fantasma" do
//! painel; encolher redimensiona a janela de verdade, sem resíduo.
//!
//! Segurança, nesta ordem:
//! 1. o estado original vai para `~/.local/share/Pulse/plasma-panel-state.json`
//!    **antes** de qualquer alteração;
//! 2. um guarda (`sh` separado) restaura o painel se o Pulse morrer sem passar
//!    pelo `shutdown` (kill -9, queda);
//! 3. após aplicar, o estado é lido de volta; se não bater, tudo é restaurado;
//! 4. ao iniciar com o Pulse Shell desligado, um estado pendente é restaurado.
//!
//! Fora do KDE (GNOME, Xfce…) nada é tocado.

use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::Mutex,
    time::{Duration, Instant},
};

/// Espessura pedida ao encolher; o Plasma a eleva ao mínimo dele (~10 px).
const SHRUNK_HEIGHT: u32 = 1;
/// Abaixo disto o painel conta como encolhido.
const SHRUNK_MAX: u32 = 16;
/// Comprimento pedido ao encolher: o painel vira um ponto no canto, em vez de
/// uma faixa de 10 px que fica à mostra quando a Dock some (auto-ocultar).
const SHRUNK_LENGTH: u32 = 10;
const DBUS_TIMEOUT: Duration = Duration::from_secs(4);
const STATE_FILE: &str = "plasma-panel-state.json";

pub const NOT_KDE_NOTE: &str = "O painel nativo da sessão atual não é do KDE Plasma e permanece \
visível: só é possível ocultá-lo no Plasma.";
pub const NO_DBUS_NOTE: &str = "Não foi possível falar com o plasmashell (qdbus/dbus-send \
ausentes ou o Plasma não respondeu): o painel nativo permanece visível.";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PanelState {
    pub id: u32,
    pub location: String,
    pub hiding: String,
    /// Espessura original em px; 0 = desconhecida (estado de versão antiga).
    #[serde(default)]
    pub height: u32,
    /// Comprimento mínimo/máximo originais em px; 0 = desconhecido.
    #[serde(default)]
    pub min_length: u32,
    #[serde(default)]
    pub max_length: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SavedState {
    version: u32,
    pid: u32,
    panels: Vec<PanelState>,
}

// ---------------------------------------------------------------------------
// Lógica pura: scripts, parsing e verificação
// ---------------------------------------------------------------------------

/// `XDG_CURRENT_DESKTOP` pode ser `KDE`, `plasma` ou `KDE:Plasma`…
pub fn is_kde_desktop(current_desktop: &str) -> bool {
    current_desktop
        .split(':')
        .any(|part| part.eq_ignore_ascii_case("kde") || part.eq_ignore_ascii_case("plasma"))
}

/// Valor de `hiding` seguro para entrar no script (só letras).
pub fn is_valid_hiding(value: &str) -> bool {
    !value.is_empty() && value.len() <= 32 && value.chars().all(|c| c.is_ascii_alphabetic())
}

const REPORT_JS: &str = "var __o=[];var __p=panels();for(var __i=0;__i<__p.length;__i++){var __q=__p[__i];__o.push(__q.id+\"|\"+__q.location+\"|\"+__q.hiding+\"|\"+__q.height+\"|\"+__q.minimumLength+\"|\"+__q.maximumLength);}print(__o.join(\"\\n\"));";

/// Só lê: `id|location|hiding|height|minLength|maxLength` por linha.
pub fn build_read_script() -> String {
    REPORT_JS.to_owned()
}

/// Encolhe todos os painéis e devolve o relatório já atualizado.
pub fn build_hide_script() -> String {
    format!(
        "var __a=panels();for(var __j=0;__j<__a.length;__j++){{__a[__j].height={SHRUNK_HEIGHT};__a[__j].minimumLength={SHRUNK_LENGTH};__a[__j].maximumLength={SHRUNK_LENGTH};}}{REPORT_JS}"
    )
}

/// Devolve cada painel ao `hiding` salvo (por id) e relata o resultado.
pub fn build_restore_script(states: &[PanelState]) -> String {
    let map = states
        .iter()
        .filter(|s| is_valid_hiding(&s.hiding))
        .map(|s| format!(
                "\"{}\":[\"{}\",{},{},{}]",
                s.id, s.hiding, s.height, s.max_length, s.min_length
            ))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "var __m={{{map}}};var __a=panels();for(var __j=0;__j<__a.length;__j++){{var __h=__m[String(__a[__j].id)];if(__h!==undefined){{__a[__j].hiding=__h[0];if(__h[1]>0){{__a[__j].height=__h[1];}}if(__h[2]>0){{__a[__j].maximumLength=__h[2];}}if(__h[3]>0){{__a[__j].minimumLength=__h[3];}}}}}}{REPORT_JS}"
    )
}

/// Lê as linhas `id|location|hiding[|height]`; ignora o que não for desse formato.
pub fn parse_report(output: &str) -> Vec<PanelState> {
    output
        .lines()
        .filter_map(|line| {
            let mut parts = line.trim().splitn(6, '|');
            let id = parts.next()?.trim().parse::<u32>().ok()?;
            let location = parts.next()?.trim().to_owned();
            let hiding = parts.next()?.trim().to_owned();
            let mut num = || {
                parts
                    .next()
                    .and_then(|h| h.trim().parse::<u32>().ok())
                    .unwrap_or(0)
            };
            let height = num();
            let min_length = num();
            let max_length = num();
            (is_valid_hiding(&hiding) && !location.is_empty()).then_some(PanelState {
                id,
                location,
                hiding,
                height,
                min_length,
                max_length,
            })
        })
        .collect()
}

/// Todos os painéis conhecidos pelo estado salvo estão encolhidos agora.
pub fn verify_hidden(report: &[PanelState], saved: &[PanelState]) -> bool {
    !report.is_empty()
        && saved.iter().all(|s| {
            report
                .iter()
                .find(|p| p.id == s.id)
                .is_some_and(|p| p.height > 0 && p.height <= SHRUNK_MAX)
        })
}

/// Cada painel do estado salvo voltou ao `hiding` e à espessura originais.
pub fn verify_restored(report: &[PanelState], saved: &[PanelState]) -> bool {
    saved.iter().all(|s| {
        report
            .iter()
            .find(|p| p.id == s.id)
            .is_none_or(|p| p.hiding == s.hiding && (s.height == 0 || p.height == s.height))
    })
}

/// Argumentos para executar `script` no plasmashell com a ferramenta `tool`.
pub fn build_dbus_command(tool: &str, script: &str) -> Vec<String> {
    let base = [
        "org.kde.plasmashell",
        "/PlasmaShell",
        "org.kde.PlasmaShell.evaluateScript",
    ];
    if tool.ends_with("dbus-send") {
        vec![
            "--session".to_owned(),
            "--print-reply=literal".to_owned(),
            "--dest=org.kde.plasmashell".to_owned(),
            "/PlasmaShell".to_owned(),
            "org.kde.PlasmaShell.evaluateScript".to_owned(),
            format!("string:{script}"),
        ]
    } else {
        let mut args: Vec<String> = base.iter().map(|s| (*s).to_owned()).collect();
        args.push(script.to_owned());
        args
    }
}

/// Argumentos do guarda: espera `pid` morrer e então roda `command`.
pub fn build_guard_args(pid: u32, state_file: &str, command: &[String]) -> Vec<String> {
    let mut args = vec![
        "-c".to_owned(),
        "pid=$1; f=$2; shift 2; while kill -0 \"$pid\" 2>/dev/null; do sleep 2; done; \"$@\" >/dev/null 2>&1; rm -f \"$f\"".to_owned(),
        "pulse-panel-guard".to_owned(),
        pid.to_string(),
        state_file.to_owned(),
    ];
    args.extend(command.iter().cloned());
    args
}

// ---------------------------------------------------------------------------
// D-Bus
// ---------------------------------------------------------------------------

const TOOLS: [&str; 4] = ["qdbus6", "qdbus", "qdbus-qt5", "dbus-send"];

fn find_in_path(tool: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|dir| dir.join(tool))
            .find(|candidate| candidate.is_file())
    })
}

fn available_tool() -> Option<String> {
    TOOLS
        .iter()
        .find_map(|tool| find_in_path(tool).map(|p| p.to_string_lossy().into_owned()))
}

fn run_with_timeout(program: &str, args: &[String]) -> Result<String, String> {
    let mut child = Command::new(program)
        .args(args)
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
                return if status.success() {
                    Ok(stdout)
                } else {
                    Err(format!(
                        "{program} falhou: {}",
                        String::from_utf8_lossy(&output.stderr).trim()
                    ))
                };
            }
            Ok(None) if started.elapsed() > DBUS_TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{program} não respondeu em {DBUS_TIMEOUT:?}."));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(25)),
            Err(e) => return Err(e.to_string()),
        }
    }
}

fn run_script(script: &str) -> Result<String, String> {
    let tool = available_tool().ok_or_else(|| NO_DBUS_NOTE.to_owned())?;
    run_with_timeout(&tool, &build_dbus_command(&tool, script))
}

fn read_panels() -> Result<Vec<PanelState>, String> {
    run_script(&build_read_script()).map(|out| parse_report(&out))
}

// ---------------------------------------------------------------------------
// Estado persistido e runtime
// ---------------------------------------------------------------------------

fn state_path() -> PathBuf {
    crate::storage::paths::pulse_local_dir().join(STATE_FILE)
}

fn load_saved() -> Option<SavedState> {
    let content = std::fs::read_to_string(state_path()).ok()?;
    let saved: SavedState = serde_json::from_str(&content).ok()?;
    (saved.version == 1 && !saved.panels.is_empty()).then_some(saved)
}

fn write_saved(panels: &[PanelState]) -> Result<(), String> {
    let path = state_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let body = serde_json::to_string_pretty(&SavedState {
        version: 1,
        pid: std::process::id(),
        panels: panels.to_vec(),
    })
    .map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, body).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

#[derive(Default)]
struct Runtime {
    hidden: bool,
    guard: Option<Child>,
    note: Option<String>,
}

static RUNTIME: Mutex<Runtime> = Mutex::new(Runtime {
    hidden: false,
    guard: None,
    note: None,
});

fn runtime() -> std::sync::MutexGuard<'static, Runtime> {
    RUNTIME.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn is_hidden() -> bool {
    runtime().hidden
}

/// Motivo pelo qual o painel nativo continua visível (fora do KDE, sem D-Bus…).
pub fn note() -> Option<String> {
    runtime().note.clone()
}

fn kill_guard(rt: &mut Runtime) {
    if let Some(mut child) = rt.guard.take() {
        let _ = child.kill();
        let _ = child.wait();
    }
}

fn spawn_guard(rt: &mut Runtime, saved: &[PanelState]) {
    kill_guard(rt);
    let Some(tool) = available_tool() else {
        return;
    };
    let command: Vec<String> = std::iter::once(tool.clone())
        .chain(build_dbus_command(&tool, &build_restore_script(saved)))
        .collect();
    let args = build_guard_args(
        std::process::id(),
        &state_path().to_string_lossy(),
        &command,
    );
    use std::os::unix::process::CommandExt;
    rt.guard = Command::new("sh")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .ok();
}

/// Restaura a partir do estado salvo (memória ou arquivo). `Ok(true)` se havia o
/// que restaurar. Mantém o arquivo se a verificação falhar, para tentar de novo.
fn restore_locked(rt: &mut Runtime) -> Result<bool, String> {
    let Some(saved) = load_saved() else {
        kill_guard(rt);
        rt.hidden = false;
        return Ok(false);
    };
    let script = build_restore_script(&saved.panels);
    let mut last_error = String::new();
    for _ in 0..2 {
        match run_script(&script) {
            Ok(out) if verify_restored(&parse_report(&out), &saved.panels) => {
                let _ = std::fs::remove_file(state_path());
                kill_guard(rt);
                rt.hidden = false;
                return Ok(true);
            }
            Ok(_) => last_error = "O Plasma não confirmou a restauração do painel.".to_owned(),
            Err(e) => last_error = e,
        }
    }
    Err(format!(
        "Não foi possível restaurar o painel do Plasma ({last_error}). O estado original \
continua salvo em {} e o guarda tentará de novo.",
        state_path().display()
    ))
}

/// Oculta o painel do Plasma. `Ok(false)` quando não se aplica (fora do KDE, sem
/// painéis ou sem D-Bus): o motivo fica em [`note`]. Erro só se a ocultação foi
/// tentada e revertida.
pub fn hide_native_panel() -> Result<bool, String> {
    let mut rt = runtime();
    if rt.hidden {
        return Ok(true);
    }
    rt.note = None;
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    if !is_kde_desktop(&desktop) {
        rt.note = Some(NOT_KDE_NOTE.to_owned());
        return Ok(false);
    }
    if available_tool().is_none() {
        rt.note = Some(NO_DBUS_NOTE.to_owned());
        return Ok(false);
    }
    let current = match read_panels() {
        Ok(panels) => panels,
        Err(err) => {
            rt.note = Some(format!("{NO_DBUS_NOTE} ({err})"));
            return Ok(false);
        }
    };
    if current.is_empty() {
        rt.note = Some("Nenhum painel do Plasma encontrado para ocultar.".to_owned());
        return Ok(false);
    }
    // Estado pendente (sessão anterior caiu com o painel oculto): o original é o
    // do arquivo, nunca o `autohide` que o próprio Pulse deixou.
    let originals = load_saved().map(|s| s.panels).unwrap_or(current);
    if let Err(err) = write_saved(&originals) {
        rt.note = Some(format!("Não foi possível salvar o estado do painel: {err}"));
        return Ok(false);
    }
    spawn_guard(&mut rt, &originals);

    let applied = run_script(&build_hide_script()).map(|out| parse_report(&out));
    match applied {
        Ok(report) if verify_hidden(&report, &originals) => {
            rt.hidden = true;
            Ok(true)
        }
        other => {
            let reason = match other {
                Ok(_) => "o Plasma não confirmou a alteração".to_owned(),
                Err(e) => e,
            };
            let restored = restore_locked(&mut rt);
            let message = match restored {
                Ok(_) => {
                    format!("Painel do Plasma não ocultado ({reason}); estado original mantido.")
                }
                Err(e) => format!("Painel do Plasma não ocultado ({reason}). {e}"),
            };
            rt.note = Some(message.clone());
            Err(message)
        }
    }
}

/// Devolve o painel do Plasma ao estado original.
pub fn restore_native_panel() -> Result<bool, String> {
    let mut rt = runtime();
    let result = restore_locked(&mut rt);
    if matches!(result, Ok(true)) {
        rt.note = None;
    }
    result
}

/// No início do Pulse: com o Shell desligado, desfaz um ocultamento pendente.
pub fn recover_pending_if_disabled(shell_enabled: bool) {
    if shell_enabled || load_saved().is_none() {
        return;
    }
    if let Err(err) = restore_native_panel() {
        crate::debug::record("custom_dock_panel_recover", 0, Err(&err));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(id: u32, hiding: &str) -> PanelState {
        PanelState {
            id,
            location: "bottom".to_owned(),
            hiding: hiding.to_owned(),
            height: 56,
            min_length: 3440,
            max_length: 3440,
        }
    }

    fn shrunk(id: u32) -> PanelState {
        PanelState {
            height: 10,
            ..state(id, "none")
        }
    }

    #[test]
    fn detects_kde_from_current_desktop() {
        assert!(is_kde_desktop("KDE"));
        assert!(is_kde_desktop("KDE:Plasma"));
        assert!(is_kde_desktop("plasma"));
        assert!(!is_kde_desktop("ubuntu:GNOME"));
        assert!(!is_kde_desktop("XFCE"));
        assert!(!is_kde_desktop(""));
    }

    #[test]
    fn hiding_values_are_restricted_to_letters() {
        assert!(is_valid_hiding("none"));
        assert!(is_valid_hiding("dodgewindows"));
        assert!(!is_valid_hiding(""));
        assert!(!is_valid_hiding("a\";evil()//"));
        assert!(!is_valid_hiding("none "));
    }

    #[test]
    fn parses_panel_report_and_skips_garbage() {
        let out = "3|bottom|none|56|3440|3440\nlixo\n4|top|autohide\n5||none\nx|top|none\n7|left|bad value\n";
        assert_eq!(
            parse_report(out),
            vec![
                state(3, "none"),
                PanelState {
                    id: 4,
                    location: "top".to_owned(),
                    hiding: "autohide".to_owned(),
                    height: 0,
                    min_length: 0,
                    max_length: 0,
                }
            ]
        );
        assert!(parse_report("").is_empty());
    }

    #[test]
    fn restore_script_maps_original_hiding_by_panel_id() {
        let script = build_restore_script(&[state(3, "none"), state(9, "dodgewindows")]);
        assert!(script.contains("{\"3\":[\"none\",56,3440,3440],\"9\":[\"dodgewindows\",56,3440,3440]}"));
        assert!(script.contains("__a[__j].hiding=__h[0]"));
        assert!(script.contains("__a[__j].height=__h[1]"));
        // Ordem do mapa: [hiding, height, max, min].
        assert!(script.contains("maximumLength=__h[2]"));
        assert!(script.contains("minimumLength=__h[3]"));
        // Valor inválido nunca entra no script.
        let unsafe_script = build_restore_script(&[state(1, "x\"+evil+\"")]);
        assert!(unsafe_script.contains("var __m={}"));
    }

    #[test]
    fn hide_script_shrinks_without_touching_hiding_and_reports() {
        let script = build_hide_script();
        assert!(script.contains("height=1;"));
        assert!(!script.contains("hiding=\""));
        assert!(script.contains("print("));
        assert!(
            !build_read_script().contains("height=") && !build_read_script().contains("hiding=\"")
        );
    }

    #[test]
    fn verification_requires_every_saved_panel() {
        let saved = vec![state(3, "none"), state(4, "none")];
        let hidden = vec![shrunk(3), shrunk(4)];
        assert!(verify_hidden(&hidden, &saved));
        assert!(!verify_hidden(&[shrunk(3), state(4, "none")], &saved));
        assert!(!verify_hidden(&[], &saved));
        assert!(verify_restored(&saved, &saved));
        assert!(!verify_restored(&hidden, &saved));
        // Painel que sumiu não bloqueia a restauração.
        assert!(verify_restored(&[state(3, "none")], &saved));
        // Espessura precisa voltar; estado antigo (height 0) não a exige.
        assert!(!verify_restored(&[shrunk(3)], &saved));
        let legacy = PanelState {
            height: 0,
            ..state(3, "none")
        };
        assert!(verify_restored(&[shrunk(3)], &[legacy]));
    }

    #[test]
    fn dbus_command_differs_between_qdbus_and_dbus_send() {
        let q = build_dbus_command("/usr/bin/qdbus", "print(1)");
        assert_eq!(q[0], "org.kde.plasmashell");
        assert_eq!(q[2], "org.kde.PlasmaShell.evaluateScript");
        assert_eq!(q[3], "print(1)");
        let d = build_dbus_command("/usr/bin/dbus-send", "print(1)");
        assert_eq!(d[0], "--session");
        assert!(d.contains(&"--dest=org.kde.plasmashell".to_owned()));
        assert_eq!(d.last().map(String::as_str), Some("string:print(1)"));
    }

    #[test]
    fn guard_waits_for_pid_then_runs_the_restore_command() {
        let command = vec!["qdbus".to_owned(), "a".to_owned()];
        let args = build_guard_args(42, "/tmp/state.json", &command);
        assert_eq!(args[0], "-c");
        assert!(args[1].contains("kill -0"));
        assert_eq!(&args[3..], ["42", "/tmp/state.json", "qdbus", "a"]);
    }

    /// Teste vivo no desktop real (KDE): oculta, lê de volta e restaura na hora.
    /// Rode com `cargo test --lib live_hide_and_restore -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live_hide_and_restore() {
        let before = read_panels().expect("leitura inicial");
        println!("antes: {before:?}");
        let hidden = hide_native_panel();
        let during = read_panels();
        println!("oculto={hidden:?} durante: {during:?}");
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let restored = restore_native_panel();
        let after = read_panels().expect("leitura final");
        println!("restaurado={restored:?} depois: {after:?}");
        assert!(verify_restored(&after, &before));
        assert!(!is_hidden());
    }
}
