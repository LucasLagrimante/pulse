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
//! Encolher sozinho não libera o espaço: em `hiding="none"` o painel de 10×10
//! ainda publica um strut de 10 px, e a KWin desconta a borda inteira da área de
//! trabalho (ela é retangular) — sobrava uma faixa na base onde janelas
//! maximizadas não chegavam. Por isso o painel encolhido também passa para um
//! modo sem reserva ([`NO_RESERVE_MODES`]: `windowscover` no Plasma 5,
//! `windowsgobelow` no 6), que zera o strut sem desmapear a janela. No X11, o
//! ponto que sobra no canto fica com `_NET_WM_WINDOW_OPACITY = 0` (só com
//! `xprop` presente, para o guarda conseguir desfazer).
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
//!
//! Popups de notificação: o padrão do Plasma (`PopupPosition` ausente ou
//! `CloseToWidget`) ancora o popup no ícone de notificações da bandeja, que fica
//! dentro do painel encolhido (10×10 no canto). O popup nasce colado nesse ponto
//! e é cortado pela borda da tela. Enquanto o painel está encolhido, fixamos
//! `PopupPosition=BottomRight` em `plasmanotifyrc` e avisamos o Plasma pelo sinal
//! `org.kde.kconfig.notify.ConfigChanged` (ele recarrega na hora). O valor
//! original vai no mesmo arquivo de estado e volta junto com o painel. Se o
//! usuário já escolheu um canto fixo, nada é alterado.

use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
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
/// Espessura padrão de painel do Plasma 5/6, usada só no reparo de um painel que
/// ficou encolhido sem o estado original salvo.
const DEFAULT_THICKNESS: u32 = 44;
const DBUS_TIMEOUT: Duration = Duration::from_secs(4);
const STATE_FILE: &str = "plasma-panel-state.json";

pub const NOT_KDE_NOTE: &str = "O painel nativo da sessão atual não é do KDE Plasma e permanece \
visível: só é possível ocultá-lo no Plasma.";
pub const RESERVE_KEPT_NOTE: &str = "O painel do Plasma foi encolhido, mas esta versão do \
Plasma não aceitou um modo sem reserva de espaço: uma faixa de 10 px na borda continua \
fora do alcance das janelas maximizadas.";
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
    /// Comprimento da tela do painel (largura em cima/embaixo, altura nas
    /// laterais) quando o estado foi lido; 0 = desconhecido. Os comprimentos são
    /// px absolutos: sem esta referência, restaurar depois de trocar de monitor
    /// (3440 → 1920) deixava o painel maior que a tela, vazando pela direita.
    #[serde(default)]
    pub screen_length: u32,
}

/// Comprimento a reaplicar num painel salvo com `saved` px numa tela de
/// `saved_screen` px, agora numa tela de `current_screen` px. Painel que ocupava
/// a tela inteira continua ocupando a tela inteira; o resto nunca passa da tela.
/// 0 = não mexer (medida desconhecida). Espelhado em `FIT_JS`.
pub fn fit_length(saved: u32, saved_screen: u32, current_screen: u32) -> u32 {
    if saved == 0 || current_screen == 0 {
        return saved;
    }
    if saved_screen > 0 && saved >= saved_screen {
        return current_screen;
    }
    saved.min(current_screen)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SavedState {
    version: u32,
    pid: u32,
    panels: Vec<PanelState>,
    /// `PopupPosition` original das notificações: `None` = não alterado pelo
    /// Pulse; `Some("")` = chave ausente (padrão do Plasma); `Some(v)` = valor.
    #[serde(default)]
    popup_position: Option<String>,
}

const NOTIFY_RC: &str = "plasmanotifyrc";
const NOTIFY_GROUP: &str = "Notifications";
const NOTIFY_KEY: &str = "PopupPosition";
/// Posição fixa enquanto o painel está encolhido (mesmo canto do Windows).
const POPUP_WHILE_HIDDEN: &str = "BottomRight";

/// Decide o que guardar do `PopupPosition` atual. `None` quando o usuário já
/// escolheu um canto fixo (não há o que corrigir) ou o valor é inesperado.
pub fn popup_original_to_save(current: &str) -> Option<String> {
    let value = current.trim();
    if value.is_empty() || value == "CloseToWidget" {
        Some(value.to_owned())
    } else {
        None
    }
}

/// Aspas simples para `sh`.
fn sh_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// Argumentos do `kwriteconfig` que gravam `value` (`""` apaga a chave).
pub fn build_popup_write_args(value: &str) -> Vec<String> {
    let mut args = vec![
        "--file".to_owned(),
        NOTIFY_RC.to_owned(),
        "--group".to_owned(),
        NOTIFY_GROUP.to_owned(),
        "--key".to_owned(),
        NOTIFY_KEY.to_owned(),
    ];
    if value.is_empty() {
        args.push("--delete".to_owned());
    } else {
        args.push(value.to_owned());
    }
    args
}

/// Trecho `sh` que o guarda roda para devolver o `PopupPosition` original
/// (vazio quando não há o que restaurar). Valor fora do formato nunca entra.
pub fn build_popup_restore_shell(write_tool: Option<&str>, original: Option<&str>) -> String {
    let (Some(tool), Some(value)) = (write_tool, original) else {
        return String::new();
    };
    if !value.is_empty() && !is_valid_hiding(value) {
        return String::new();
    }
    let write = std::iter::once(sh_quote(tool))
        .chain(build_popup_write_args(value).iter().map(|a| sh_quote(a)))
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "{write}; command -v gdbus >/dev/null && gdbus emit --session --object-path /{NOTIFY_RC} \
--signal org.kde.kconfig.notify.ConfigChanged \"{{'{NOTIFY_GROUP}': [b'{NOTIFY_KEY}']}}\""
    )
}

/// `WM_CLASS` das janelas do painel no X11.
const PLASMA_CLASS: &str = "plasmashell";
const OPACITY_PROP: &str = "_NET_WM_WINDOW_OPACITY";

/// Trecho `sh` que o guarda roda para devolver a opacidade das janelas `ids`
/// (vazio sem ids). Precisa do `xprop`: sem ele a opacidade nem é alterada.
pub fn build_opacity_restore_shell(ids: &[u64]) -> String {
    if ids.is_empty() {
        return String::new();
    }
    let removes = ids
        .iter()
        .map(|id| format!("xprop -id {id} -remove {OPACITY_PROP}"))
        .collect::<Vec<_>>()
        .join("; ");
    format!("command -v xprop >/dev/null && {{ {removes}; }}")
}

/// Junta os trechos `sh` não vazios do guarda.
fn join_shell(parts: &[String]) -> String {
    parts
        .iter()
        .filter(|p| !p.is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join("; ")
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

/// Espelho de [`fit_length`] no script do Plasma.
const FIT_JS: &str =
    "function __fit(v,s,L){if(v<=0||L<=0)return v;if(s>0&&v>=s)return L;return Math.min(v,L);}";

/// Relatório de todos os painéis. Declara `__sl(p)`, o comprimento atual da tela
/// do painel (0 se o Plasma não informar); a declaração é içada, então os
/// scripts que terminam com este relatório podem usá-la antes dele.
const REPORT_JS: &str = "function __sl(p){if(p.screen<0)return 0;var g=screenGeometry(p.screen);if(!g)return 0;var v=(p.location==\"left\"||p.location==\"right\");return Math.round(v?g.height:g.width)||0;}var __o=[];var __p=panels();for(var __i=0;__i<__p.length;__i++){var __q=__p[__i];__o.push(__q.id+\"|\"+__q.location+\"|\"+__q.hiding+\"|\"+__q.height+\"|\"+__q.minimumLength+\"|\"+__q.maximumLength+\"|\"+__sl(__q));}print(__o.join(\"\\n\"));";

/// Só lê: `id|location|hiding|height|minLength|maxLength|screenLength` por linha.
pub fn build_read_script() -> String {
    REPORT_JS.to_owned()
}

/// Modos de `hiding` que não reservam espaço (sem strut / zona exclusiva), em
/// ordem de preferência: `windowscover` (Plasma 5, painel fica sob as janelas),
/// `windowsbelow` (Plasma 5) e `windowsgobelow` (Plasma 6). Nome desconhecido
/// vira `none` em silêncio, então cada um é testado lendo de volta.
pub const NO_RESERVE_MODES: [&str; 3] = ["windowscover", "windowsbelow", "windowsgobelow"];

/// O painel neste modo não reserva espaço na borda da tela.
pub fn frees_space(hiding: &str) -> bool {
    hiding == "autohide" || hiding == "dodgewindows" || NO_RESERVE_MODES.contains(&hiding)
}

/// Encolhe todos os painéis, tira a reserva de espaço (strut) e devolve o
/// relatório já atualizado. Só encolher não basta: um painel de 10×10 em modo
/// `none` ainda reserva 10 px, e a KWin desconta isso da borda inteira da tela
/// (a área de trabalho é retangular), deixando uma faixa onde as janelas
/// maximizadas não chegam. Se o Plasma não aceitar nenhum modo sem reserva, o
/// `hiding` original fica.
pub fn build_hide_script() -> String {
    let modes = NO_RESERVE_MODES
        .iter()
        .map(|m| format!("\"{m}\""))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "var __nr=[{modes}];var __a=panels();for(var __j=0;__j<__a.length;__j++){{var __p=__a[__j];__p.height={SHRUNK_HEIGHT};__p.minimumLength={SHRUNK_LENGTH};__p.maximumLength={SHRUNK_LENGTH};var __h0=__p.hiding;var __ok=false;for(var __k=0;__k<__nr.length&&!__ok;__k++){{__p.hiding=__nr[__k];__ok=(__p.hiding==__nr[__k]);}}if(!__ok){{__p.hiding=__h0;}}}}{REPORT_JS}"
    )
}

/// Painel no formato que o próprio Pulse deixa ao encolher (ponto de ~10 px).
pub fn looks_shrunk(p: &PanelState) -> bool {
    p.height > 0
        && p.height <= SHRUNK_MAX
        && p.max_length > 0
        && p.max_length <= SHRUNK_LENGTH
        && p.min_length <= SHRUNK_LENGTH
}

/// Estado salvo sem as medidas que são do painel encolhido: um "original" assim
/// (capturado com o painel já encolhido) nunca é reaplicado.
pub fn sanitize_saved(states: &[PanelState]) -> Vec<PanelState> {
    states
        .iter()
        .map(|s| {
            if looks_shrunk(s) {
                PanelState {
                    height: 0,
                    min_length: 0,
                    max_length: 0,
                    ..s.clone()
                }
            } else {
                s.clone()
            }
        })
        .collect()
}

/// Reparo sem estado salvo: painel encolhido volta à espessura padrão e ao
/// comprimento da tela (largura em cima/embaixo, altura nas laterais).
pub fn build_repair_script() -> String {
    format!(
        "var __a=panels();for(var __j=0;__j<__a.length;__j++){{var __p=__a[__j];if(__p.height>0&&__p.height<={SHRUNK_MAX}&&__p.maximumLength>0&&__p.maximumLength<={SHRUNK_LENGTH}&&__p.minimumLength<={SHRUNK_LENGTH}){{var __g=screenGeometry(__p.screen);var __v=(__p.location==\"left\"||__p.location==\"right\");var __l=Math.round(__v?__g.height:__g.width);if(__l>{SHRUNK_LENGTH}){{__p.hiding=\"none\";__p.height={DEFAULT_THICKNESS};__p.maximumLength=__l;__p.minimumLength=__l;}}}}}}{REPORT_JS}"
    )
}

/// Devolve cada painel ao `hiding` salvo (por id) e relata o resultado. Os
/// comprimentos passam por `__fit` contra a tela atual (ver [`fit_length`]).
pub fn build_restore_script(states: &[PanelState]) -> String {
    let map = states
        .iter()
        .filter(|s| is_valid_hiding(&s.hiding))
        .map(|s| {
            format!(
                "\"{}\":[\"{}\",{},{},{},{}]",
                s.id, s.hiding, s.height, s.max_length, s.min_length, s.screen_length
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "{FIT_JS}var __m={{{map}}};var __a=panels();for(var __j=0;__j<__a.length;__j++){{var __h=__m[String(__a[__j].id)];if(__h!==undefined){{var __L=__sl(__a[__j]);__a[__j].hiding=__h[0];if(__h[1]>0){{__a[__j].height=__h[1];}}if(__h[2]>0){{__a[__j].maximumLength=__fit(__h[2],__h[4],__L);}}if(__h[3]>0){{__a[__j].minimumLength=__fit(__h[3],__h[4],__L);}}}}}}{REPORT_JS}"
    )
}

/// Lê as linhas `id|location|hiding[|height|min|max|screen]`; ignora o que não
/// for desse formato. Campos numéricos ausentes viram 0 (desconhecido).
pub fn parse_report(output: &str) -> Vec<PanelState> {
    output
        .lines()
        .filter_map(|line| {
            let mut parts = line.trim().splitn(7, '|');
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
            let screen_length = num();
            (is_valid_hiding(&hiding) && !location.is_empty()).then_some(PanelState {
                id,
                location,
                hiding,
                height,
                min_length,
                max_length,
                screen_length,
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

/// Cada painel do estado salvo voltou ao `hiding`, à espessura originais e ao
/// comprimento ajustado à tela atual (`p.screen_length`, ver [`fit_length`]).
pub fn verify_restored(report: &[PanelState], saved: &[PanelState]) -> bool {
    saved.iter().all(|s| {
        report.iter().find(|p| p.id == s.id).is_none_or(|p| {
            p.hiding == s.hiding
                && (s.height == 0 || p.height == s.height)
                && (s.max_length == 0
                    || p.max_length == fit_length(s.max_length, s.screen_length, p.screen_length))
        })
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

/// Argumentos do guarda: espera `pid` morrer, roda `command` e depois o trecho
/// `post` (restauração do popup de notificações; pode ser vazio). Só age se o
/// arquivo de estado ainda for deste `pid` (outra instância já pode tê-lo
/// assumido) e só apaga o arquivo se a restauração rodou: com o plasmashell
/// fora do ar (fim de sessão), o original fica para o próximo início.
pub fn build_guard_args(pid: u32, state_file: &str, post: &str, command: &[String]) -> Vec<String> {
    let mut args = vec![
        "-c".to_owned(),
        "pid=$1; f=$2; post=$3; shift 3; while kill -0 \"$pid\" 2>/dev/null; do sleep 2; done; grep -q \"\\\"pid\\\": $pid,\" \"$f\" 2>/dev/null || exit 0; \"$@\" >/dev/null 2>&1 || exit 0; [ -n \"$post\" ] && sh -c \"$post\" >/dev/null 2>&1; rm -f \"$f\"".to_owned(),
        "pulse-panel-guard".to_owned(),
        pid.to_string(),
        state_file.to_owned(),
        post.to_owned(),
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

/// Se algum painel está no formato encolhido, aplica o reparo e devolve o
/// relatório novo; senão devolve `report` como veio.
fn repair_shrunk(report: Vec<PanelState>) -> Result<Vec<PanelState>, String> {
    if !report.iter().any(looks_shrunk) {
        return Ok(report);
    }
    let repaired = run_script(&build_repair_script()).map(|out| parse_report(&out));
    crate::debug::record(
        "custom_dock_panel_repair",
        0,
        repaired.as_ref().map(|_| ()).map_err(String::as_str),
    );
    let repaired = repaired?;
    if repaired.iter().any(looks_shrunk) {
        return Err("o Plasma não aceitou o tamanho de reparo do painel".to_owned());
    }
    Ok(repaired)
}

// ---------------------------------------------------------------------------
// Popup de notificações (plasmanotifyrc)
// ---------------------------------------------------------------------------

fn first_tool(candidates: &[&str]) -> Option<String> {
    candidates
        .iter()
        .find_map(|tool| find_in_path(tool).map(|p| p.to_string_lossy().into_owned()))
}

fn kwriteconfig_tool() -> Option<String> {
    first_tool(&["kwriteconfig6", "kwriteconfig5"])
}

/// `PopupPosition` original a salvar, ou `None` se não há o que alterar (canto
/// fixo escolhido pelo usuário ou ferramentas ausentes).
fn read_popup_original() -> Option<String> {
    kwriteconfig_tool()?;
    let reader = first_tool(&["kreadconfig6", "kreadconfig5"])?;
    let args = [
        "--file",
        NOTIFY_RC,
        "--group",
        NOTIFY_GROUP,
        "--key",
        NOTIFY_KEY,
    ]
    .map(str::to_owned);
    let current = run_with_timeout(&reader, &args).ok()?;
    popup_original_to_save(&current)
}

/// Avisa o Plasma (KConfigWatcher) de que `PopupPosition` mudou.
fn notify_popup_changed() -> Result<(), String> {
    let conn = zbus::blocking::Connection::session().map_err(|e| e.to_string())?;
    let changed: HashMap<String, Vec<Vec<u8>>> = HashMap::from([(
        NOTIFY_GROUP.to_owned(),
        vec![NOTIFY_KEY.as_bytes().to_vec()],
    )]);
    conn.emit_signal(
        None::<&str>,
        format!("/{NOTIFY_RC}").as_str(),
        "org.kde.kconfig.notify",
        "ConfigChanged",
        &changed,
    )
    .map_err(|e| e.to_string())
}

fn write_popup(value: &str) -> Result<(), String> {
    let tool = kwriteconfig_tool().ok_or("kwriteconfig ausente")?;
    run_with_timeout(&tool, &build_popup_write_args(value))?;
    notify_popup_changed()
}

/// Melhor esforço: a falha fica na trilha de auditoria sem desfazer o painel.
fn apply_popup(value: &str, op: &str) {
    if let Err(err) = write_popup(value) {
        crate::debug::record(op, 0, Err(&err));
    }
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

fn write_saved(panels: &[PanelState], popup_position: Option<String>) -> Result<(), String> {
    let path = state_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let body = serde_json::to_string_pretty(&SavedState {
        version: 1,
        pid: std::process::id(),
        panels: panels.to_vec(),
        popup_position,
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

/// X11 com `xprop` disponível: só então a opacidade é alterada, porque é o
/// `xprop` que deixa o guarda desfazê-la se o Pulse cair. No Wayland o
/// plasmashell não é cliente X e o ponto de 10 px continua visível.
fn can_hide_dot() -> bool {
    !crate::assistant::x11::wayland_session() && find_in_path("xprop").is_some()
}

/// Deixa transparente o ponto de ~10 px que sobra do painel encolhido.
/// Melhor esforço: falha só vai para a trilha de auditoria.
fn hide_dot() -> Vec<u64> {
    if !can_hide_dot() {
        return Vec::new();
    }
    match super::linux_windows::make_small_docks_transparent(PLASMA_CLASS, SHRUNK_MAX) {
        Ok(ids) => ids,
        Err(err) => {
            crate::debug::record("custom_dock_panel_dot_hide", 0, Err(&err));
            Vec::new()
        }
    }
}

/// Devolve a opacidade do painel (sempre seguro: só remove o 0 do Pulse).
fn show_dot() {
    if crate::assistant::x11::wayland_session() {
        return;
    }
    if let Err(err) = super::linux_windows::clear_dock_opacity(PLASMA_CLASS) {
        crate::debug::record("custom_dock_panel_dot_show", 0, Err(&err));
    }
}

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

fn spawn_guard(rt: &mut Runtime, saved: &[PanelState], popup: Option<&str>, dot_ids: &[u64]) {
    kill_guard(rt);
    let Some(tool) = available_tool() else {
        return;
    };
    let command: Vec<String> = std::iter::once(tool.clone())
        .chain(build_dbus_command(&tool, &build_restore_script(saved)))
        .collect();
    let post = join_shell(&[
        build_popup_restore_shell(kwriteconfig_tool().as_deref(), popup),
        build_opacity_restore_shell(dot_ids),
    ]);
    let args = build_guard_args(
        std::process::id(),
        &state_path().to_string_lossy(),
        &post,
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
    // Painel que volta ao tamanho normal nunca pode ficar invisível.
    show_dot();
    let Some(saved) = load_saved() else {
        kill_guard(rt);
        let was_hidden = std::mem::take(&mut rt.hidden);
        // Sem estado salvo, um painel que ainda está encolhido (estado perdido por
        // uma versão anterior ou por outra instância) volta ao tamanho padrão.
        if is_kde_desktop(&std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default())
            && available_tool().is_some()
        {
            let repaired = read_panels().and_then(|report| {
                let shrunk = report.iter().any(looks_shrunk);
                repair_shrunk(report).map(|_| shrunk)
            });
            return match repaired {
                Ok(shrunk) => Ok(shrunk || was_hidden),
                Err(e) if was_hidden => Err(format!(
                    "Não foi possível restaurar o painel do Plasma ({e})."
                )),
                Err(_) => Ok(false),
            };
        }
        return Ok(false);
    };
    let panels = sanitize_saved(&saved.panels);
    let script = build_restore_script(&panels);
    let mut last_error = String::new();
    for _ in 0..2 {
        match run_script(&script).map(|out| parse_report(&out)) {
            Ok(report) if verify_restored(&report, &panels) => {
                if let Err(e) = repair_shrunk(report) {
                    last_error = e;
                    continue;
                }
                if let Some(popup) = saved.popup_position.as_deref() {
                    apply_popup(popup, "custom_dock_popup_restore");
                }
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
    // O mesmo vale para o popup: o pendente guarda o original, não o canto fixo.
    let pending = load_saved();
    let popup = pending
        .as_ref()
        .and_then(|s| s.popup_position.clone())
        .or_else(read_popup_original);
    // Sem estado pendente, painel já encolhido não é "original": repara antes de
    // salvar, senão a restauração devolveria o próprio ponto de 10 px.
    let originals = match pending {
        Some(saved) => sanitize_saved(&saved.panels),
        None => match repair_shrunk(current) {
            Ok(report) => report,
            Err(err) => {
                rt.note = Some(format!("{NO_DBUS_NOTE} ({err})"));
                return Ok(false);
            }
        },
    };
    if let Err(err) = write_saved(&originals, popup.clone()) {
        rt.note = Some(format!("Não foi possível salvar o estado do painel: {err}"));
        return Ok(false);
    }
    spawn_guard(&mut rt, &originals, popup.as_deref(), &[]);

    let applied = run_script(&build_hide_script()).map(|out| parse_report(&out));
    match applied {
        Ok(report) if verify_hidden(&report, &originals) => {
            if popup.is_some() {
                apply_popup(POPUP_WHILE_HIDDEN, "custom_dock_popup_hide");
            }
            if !report.iter().all(|p| frees_space(&p.hiding)) {
                let hiding = report
                    .iter()
                    .map(|p| p.hiding.as_str())
                    .collect::<Vec<_>>()
                    .join(",");
                crate::debug::record(
                    "custom_dock_panel_reserve",
                    0,
                    Err(&format!(
                        "Plasma recusou os modos sem reserva; hiding={hiding}"
                    )),
                );
                rt.note = Some(RESERVE_KEPT_NOTE.to_owned());
            }
            let dot_ids = hide_dot();
            if !dot_ids.is_empty() {
                // Guarda novo, que também devolve a opacidade se o Pulse cair.
                spawn_guard(&mut rt, &originals, popup.as_deref(), &dot_ids);
            }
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
            screen_length: 3440,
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
        let out = "3|bottom|none|56|3440|3440|3440\nlixo\n4|top|autohide\n5||none\nx|top|none\n7|left|bad value\n";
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
                    screen_length: 0,
                }
            ]
        );
        assert!(parse_report("").is_empty());
    }

    #[test]
    fn restore_script_maps_original_hiding_by_panel_id() {
        let script = build_restore_script(&[state(3, "none"), state(9, "dodgewindows")]);
        assert!(script.contains(
            "{\"3\":[\"none\",56,3440,3440,3440],\"9\":[\"dodgewindows\",56,3440,3440,3440]}"
        ));
        assert!(script.contains("__a[__j].hiding=__h[0]"));
        assert!(script.contains("__a[__j].height=__h[1]"));
        // Ordem do mapa: [hiding, height, max, min, tela]; o comprimento passa
        // pelo ajuste à tela atual.
        assert!(script.contains("maximumLength=__fit(__h[2],__h[4],__L)"));
        assert!(script.contains("minimumLength=__fit(__h[3],__h[4],__L)"));
        assert!(script.contains("function __fit("));
        assert!(script.contains("function __sl("));
        // Valor inválido nunca entra no script.
        let unsafe_script = build_restore_script(&[state(1, "x\"+evil+\"")]);
        assert!(unsafe_script.contains("var __m={}"));
    }

    #[test]
    fn hide_script_shrinks_frees_the_reserve_and_reports() {
        let script = build_hide_script();
        assert!(script.contains("height=1;"));
        // Tenta os modos sem reserva na ordem, confirmando cada um pela leitura,
        // e volta ao original se o Plasma não aceitar nenhum.
        assert!(script.contains("var __nr=[\"windowscover\",\"windowsbelow\",\"windowsgobelow\"]"));
        assert!(script.contains("__ok=(__p.hiding==__nr[__k])"));
        assert!(script.contains("if(!__ok){__p.hiding=__h0;}"));
        assert!(script.contains("print("));
        assert!(
            !build_read_script().contains("height=") && !build_read_script().contains("hiding=")
        );
    }

    #[test]
    fn only_strutless_modes_count_as_freeing_space() {
        assert!(!frees_space("none"));
        assert!(frees_space("windowscover"));
        assert!(frees_space("windowsgobelow"));
        assert!(frees_space("autohide"));
        assert!(!frees_space(""));
    }

    #[test]
    fn opacity_restore_shell_needs_ids_and_xprop() {
        assert!(build_opacity_restore_shell(&[]).is_empty());
        let sh = build_opacity_restore_shell(&[41_943_077, 7]);
        assert!(sh.starts_with("command -v xprop >/dev/null && {"));
        assert!(sh.contains("xprop -id 41943077 -remove _NET_WM_WINDOW_OPACITY;"));
        assert!(sh.contains("xprop -id 7 -remove _NET_WM_WINDOW_OPACITY;"));
        assert_eq!(join_shell(&[String::new(), "a".into(), "b".into()]), "a; b");
        assert!(join_shell(&[String::new()]).is_empty());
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
    fn shrunk_state_is_never_reapplied_as_original() {
        let dot = PanelState {
            min_length: 10,
            max_length: 10,
            ..shrunk(3)
        };
        assert!(looks_shrunk(&dot));
        assert!(!looks_shrunk(&state(3, "none")));
        // Painel fino mas comprido (escolha do usuário) não é o ponto do Pulse.
        assert!(!looks_shrunk(&shrunk(3)));
        let clean = sanitize_saved(&[dot, state(4, "none")]);
        assert_eq!(
            (clean[0].height, clean[0].max_length, clean[0].min_length),
            (0, 0, 0)
        );
        assert_eq!(clean[0].hiding, "none");
        assert_eq!(clean[1], state(4, "none"));
        // Comprimento também precisa voltar.
        let saved = [state(3, "none")];
        let short = PanelState {
            max_length: 10,
            ..state(3, "none")
        };
        assert!(!verify_restored(&[short], &saved));
    }

    #[test]
    fn restored_length_follows_the_current_screen() {
        // Painel de tela inteira salvo no ultrawide volta inteiro no Full HD.
        assert_eq!(fit_length(3440, 3440, 1920), 1920);
        // E volta inteiro também numa tela maior.
        assert_eq!(fit_length(1920, 1920, 3440), 3440);
        // Painel parcial mantém o tamanho, mas nunca passa da tela.
        assert_eq!(fit_length(800, 3440, 1920), 800);
        assert_eq!(fit_length(2400, 3440, 1920), 1920);
        // Estado antigo sem a tela salva: só limita ao tamanho atual.
        assert_eq!(fit_length(3440, 0, 1920), 1920);
        // Medida desconhecida não é inventada.
        assert_eq!(fit_length(0, 3440, 1920), 0);
        assert_eq!(fit_length(3440, 3440, 0), 3440);

        // A verificação aceita o comprimento ajustado, não o px antigo.
        let saved = [state(3, "none")];
        let on_full_hd = PanelState {
            min_length: 1920,
            max_length: 1920,
            screen_length: 1920,
            ..state(3, "none")
        };
        assert!(verify_restored(std::slice::from_ref(&on_full_hd), &saved));
        let overflowing = PanelState {
            min_length: 3440,
            max_length: 3440,
            ..on_full_hd
        };
        assert!(!verify_restored(&[overflowing], &saved));
    }

    #[test]
    fn report_includes_the_screen_length() {
        assert!(build_read_script().contains("+\"|\"+__sl(__q)"));
        assert!(build_hide_script().contains("function __sl("));
    }

    #[test]
    fn repair_script_uses_screen_length_and_default_thickness() {
        let script = build_repair_script();
        assert!(script.contains("screenGeometry(__p.screen)"));
        assert!(script.contains("__p.height=44;"));
        // O ponto do Pulse volta a reservar espaço como um painel padrão.
        assert!(script.contains("__p.hiding=\"none\";"));
        assert!(script.contains("__p.location==\"left\""));
        assert!(script.contains("print("));
    }

    #[test]
    fn guard_only_acts_on_its_own_state_and_keeps_it_on_failure() {
        let dir = std::env::temp_dir().join(format!("pulse-guard-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("state.json");
        let run = |body: &str, command: &[&str]| {
            std::fs::write(&file, body).unwrap();
            let cmd: Vec<String> = command.iter().map(|s| (*s).to_owned()).collect();
            let args = build_guard_args(999_999_999, &file.to_string_lossy(), "", &cmd);
            Command::new("sh").args(args).status().unwrap();
            file.exists()
        };
        let mine = "{\n  \"version\": 1,\n  \"pid\": 999999999,\n  \"panels\": []\n}";
        let other = "{\n  \"version\": 1,\n  \"pid\": 123,\n  \"panels\": []\n}";
        assert!(!run(mine, &["true"]), "restaurou: apaga o estado");
        assert!(run(mine, &["false"]), "falhou: mantém o estado");
        assert!(run(other, &["true"]), "estado de outra instância: não mexe");
        let _ = std::fs::remove_dir_all(&dir);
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
        let args = build_guard_args(42, "/tmp/state.json", "echo x", &command);
        assert_eq!(args[0], "-c");
        assert!(args[1].contains("kill -0"));
        assert!(args[1].contains("sh -c \"$post\""));
        assert_eq!(
            &args[3..],
            ["42", "/tmp/state.json", "echo x", "qdbus", "a"]
        );
    }

    #[test]
    fn popup_is_only_overridden_when_anchored_to_the_tray() {
        assert_eq!(popup_original_to_save(""), Some(String::new()));
        assert_eq!(popup_original_to_save("\n"), Some(String::new()));
        assert_eq!(
            popup_original_to_save("CloseToWidget\n"),
            Some("CloseToWidget".to_owned())
        );
        // Canto fixo escolhido pelo usuário: não mexe.
        assert_eq!(popup_original_to_save("TopRight"), None);
        assert_eq!(popup_original_to_save("BottomRight"), None);
    }

    #[test]
    fn popup_write_args_delete_absent_key_or_set_value() {
        let set = build_popup_write_args("BottomRight");
        assert_eq!(
            set,
            [
                "--file",
                "plasmanotifyrc",
                "--group",
                "Notifications",
                "--key",
                "PopupPosition",
                "BottomRight"
            ]
        );
        let del = build_popup_write_args("");
        assert_eq!(del.last().map(String::as_str), Some("--delete"));
    }

    #[test]
    fn popup_restore_shell_quotes_and_rejects_bad_values() {
        let sh = build_popup_restore_shell(Some("/usr/bin/kwriteconfig5"), Some(""));
        assert!(sh.starts_with("'/usr/bin/kwriteconfig5' '--file' 'plasmanotifyrc'"));
        assert!(sh.contains("'--delete'"));
        assert!(sh.contains("org.kde.kconfig.notify.ConfigChanged"));
        let set = build_popup_restore_shell(Some("/x/kwriteconfig6"), Some("CloseToWidget"));
        assert!(set.contains("'CloseToWidget'"));
        assert!(build_popup_restore_shell(None, Some("")).is_empty());
        assert!(build_popup_restore_shell(Some("/x/k"), None).is_empty());
        assert!(build_popup_restore_shell(Some("/x/k"), Some("a';rm -rf ~;'")).is_empty());
        assert_eq!(sh_quote("it's"), "'it'\\''s'");
    }

    #[test]
    fn saved_state_without_popup_field_still_loads() {
        let legacy = r#"{"version":1,"pid":1,"panels":[]}"#;
        let saved: SavedState = serde_json::from_str(legacy).expect("estado antigo");
        assert_eq!(saved.popup_position, None);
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

#[cfg(test)]
mod live_repair_tests {
    use super::*;

    /// Painel encolhido sem estado salvo (o defeito relatado) volta ao sair.
    /// Rode com `cargo test --lib live_repair_without_saved_state -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live_repair_without_saved_state() {
        let _ = std::fs::remove_file(state_path());
        run_script(&build_hide_script()).expect("encolher");
        let shrunk = read_panels().unwrap();
        println!("encolhido sem estado: {shrunk:?}");
        assert!(shrunk.iter().any(looks_shrunk));
        let restored = restore_native_panel();
        let after = read_panels().unwrap();
        println!("restaurado={restored:?} depois: {after:?}");
        assert!(matches!(restored, Ok(true)));
        assert!(!after.iter().any(looks_shrunk));
    }
}
