//! Atividade do GitHub para o widget da Dock e o popup do Pulse Shell.
//!
//! Quem fala com o GitHub é o `gh` já instalado e autenticado pelo usuário: o
//! Pulse não lê, guarda nem recebe o token. Tudo aqui é somente leitura e só
//! roda com o widget ligado ou o popup aberto. Falha nunca vira `0`: sem
//! leitura, as contagens ficam `None` e o motivo vai em `reason`.

use serde::Serialize;
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// Intervalo entre leituras em segundo plano, com o widget ligado.
const POLL_READY: Duration = Duration::from_secs(5 * 60);
/// Sem leitura válida (sem rede, sem login), tenta de novo mais cedo.
const POLL_RETRY: Duration = Duration::from_secs(2 * 60);
/// Abrir o popup só relê se a última leitura passou disso.
const POPUP_MAX_AGE: Duration = Duration::from_secs(60);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(20);
const NOTIFICATIONS_PAGE: usize = 50;
pub const GITHUB_PULLS_URL: &str = "https://github.com/pulls";
/// Código de saída do `gh` quando falta autenticação.
const GH_EXIT_AUTH: i32 = 4;

const QUERY: &str = "query{\
viewer{login repositories(first:10,orderBy:{field:PUSHED_AT,direction:DESC},\
ownerAffiliations:[OWNER,COLLABORATOR,ORGANIZATION_MEMBER],\
affiliations:[OWNER,COLLABORATOR,ORGANIZATION_MEMBER],isArchived:false){nodes{\
nameWithOwner url defaultBranchRef{name target{...on Commit{statusCheckRollup{state}}}}}}}\
mine:search(type:ISSUE,first:20,query:\"is:pr is:open author:@me archived:false sort:updated-desc\"){issueCount nodes{...pr}}\
review:search(type:ISSUE,first:20,query:\"is:pr is:open review-requested:@me archived:false sort:updated-desc\"){issueCount nodes{...pr}}\
owned:search(type:ISSUE,first:10,query:\"is:pr is:open user:@me -author:@me -review-requested:@me archived:false sort:updated-desc\"){issueCount nodes{...pr}}\
issues:search(type:ISSUE,first:10,query:\"is:issue is:open assignee:@me archived:false sort:updated-desc\"){issueCount nodes{\
...on Issue{number title url updatedAt repository{nameWithOwner}}}}}\
fragment pr on PullRequest{number title url isDraft updatedAt reviewDecision mergeable author{login} \
repository{nameWithOwner} commits(last:1){nodes{commit{statusCheckRollup{state}}}}}";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GithubStatus {
    /// Ainda sem nenhuma leitura.
    #[default]
    Loading,
    Ready,
    GhMissing,
    SignedOut,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GithubChecks {
    Success,
    Failure,
    Pending,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GithubReview {
    Approved,
    ChangesRequested,
    ReviewRequired,
}

/// PR ou issue; os campos de revisão e CI só existem em PRs.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GithubItem {
    pub number: u64,
    pub title: String,
    pub url: String,
    pub repository: String,
    pub author: Option<String>,
    pub updated_at: Option<String>,
    pub is_draft: bool,
    pub conflicting: bool,
    pub review: Option<GithubReview>,
    pub checks: Option<GithubChecks>,
}

impl GithubItem {
    /// PR do usuário que só anda se ele agir.
    fn is_blocked(&self) -> bool {
        self.conflicting
            || self.checks == Some(GithubChecks::Failure)
            || self.review == Some(GithubReview::ChangesRequested)
    }
}

/// `total` é a contagem do GitHub; `items` traz só os mais recentes.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GithubList {
    pub total: u64,
    pub items: Vec<GithubItem>,
}

/// CI do branch principal de um repositório com push recente.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GithubBranch {
    pub repository: String,
    pub branch: String,
    pub url: String,
    pub checks: GithubChecks,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GithubActivity {
    pub login: String,
    pub my_prs: GithubList,
    pub review_requests: GithubList,
    pub owned_prs: GithubList,
    pub issues: GithubList,
    pub branches: Vec<GithubBranch>,
    /// Notificações não lidas; `None` quando o token não permite a leitura.
    pub notifications: Option<usize>,
    /// Há mais notificações do que a página lida (exibir `50+`).
    pub notifications_capped: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GithubSnapshot {
    pub status: GithubStatus,
    /// Última leitura válida; continua aqui se a seguinte falhar por rede.
    pub activity: Option<GithubActivity>,
    pub sampled_at_unix_ms: Option<u64>,
    /// Motivo da falha (ou do resultado parcial) da última tentativa.
    pub reason: Option<String>,
}

/// O que cabe no widget da Dock.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GithubDockSummary {
    pub open_prs: Option<u64>,
    pub review_requests: Option<u64>,
    /// `0` = nada pendente, `1` = revisão esperando, `2` = PR travada ou CI quebrado.
    pub severity: u8,
    pub tooltip: String,
}

#[derive(Default)]
struct State {
    snapshot: GithubSnapshot,
    checked: Option<Instant>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
/// Uma leitura por vez; quem espera reaproveita o resultado.
static FETCH: Mutex<()> = Mutex::new(());
static BACKGROUND_BUSY: AtomicBool = AtomicBool::new(false);

fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(State::default))
}

pub fn snapshot() -> GithubSnapshot {
    with_state(|state| state.snapshot.clone())
}

fn is_older_than(max_age: Duration) -> bool {
    with_state(|state| state.checked.is_none_or(|at| at.elapsed() >= max_age))
}

struct Failure {
    status: GithubStatus,
    message: String,
}

impl Failure {
    fn error(message: impl Into<String>) -> Self {
        Self {
            status: GithubStatus::Error,
            message: message.into(),
        }
    }
}

/// `gh` no `PATH` ou nos locais de instalação comuns: o app aberto pela sessão
/// gráfica pode não ter o `PATH` do terminal.
fn find_gh() -> Option<PathBuf> {
    let name = if cfg!(windows) { "gh.exe" } else { "gh" };
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).collect())
        .unwrap_or_default();
    if cfg!(windows) {
        if let Some(base) = std::env::var_os("ProgramFiles") {
            dirs.push(PathBuf::from(base).join("GitHub CLI"));
        }
    } else {
        if let Some(home) = dirs::home_dir() {
            dirs.push(home.join(".local/bin"));
        }
        dirs.extend(
            [
                "/usr/local/bin",
                "/opt/homebrew/bin",
                "/home/linuxbrew/.linuxbrew/bin",
                "/snap/bin",
            ]
            .map(PathBuf::from),
        );
    }
    dirs.into_iter()
        // Entrada relativa no PATH nunca decide qual executável roda.
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
}

fn run_gh(gh: &Path, args: &[&str]) -> Result<crate::services::command::CommandOutput, String> {
    let mut command = crate::process::hidden_command(gh);
    command
        .args(args)
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env("NO_COLOR", "1")
        .stdin(Stdio::null());
    crate::services::command::run(command, COMMAND_TIMEOUT)
}

fn text(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn parse_checks(state: Option<&str>) -> Option<GithubChecks> {
    match state? {
        "SUCCESS" => Some(GithubChecks::Success),
        "FAILURE" | "ERROR" => Some(GithubChecks::Failure),
        "PENDING" | "EXPECTED" => Some(GithubChecks::Pending),
        _ => None,
    }
}

fn parse_item(node: &Value) -> Option<GithubItem> {
    Some(GithubItem {
        number: node.get("number")?.as_u64()?,
        title: text(node, "title")?,
        url: text(node, "url")?,
        repository: text(node.get("repository")?, "nameWithOwner")?,
        author: node.get("author").and_then(|a| text(a, "login")),
        updated_at: text(node, "updatedAt"),
        is_draft: node.get("isDraft").and_then(Value::as_bool) == Some(true),
        conflicting: node.get("mergeable").and_then(Value::as_str) == Some("CONFLICTING"),
        review: match node.get("reviewDecision").and_then(Value::as_str) {
            Some("APPROVED") => Some(GithubReview::Approved),
            Some("CHANGES_REQUESTED") => Some(GithubReview::ChangesRequested),
            Some("REVIEW_REQUIRED") => Some(GithubReview::ReviewRequired),
            _ => None,
        },
        checks: parse_checks(
            node.pointer("/commits/nodes/0/commit/statusCheckRollup/state")
                .and_then(Value::as_str),
        ),
    })
}

/// `None` quando a busca não veio (erro parcial): quem chama não pode ler `0`.
fn parse_list(data: &Value, key: &str) -> Option<GithubList> {
    let search = data.get(key)?;
    Some(GithubList {
        total: search.get("issueCount")?.as_u64()?,
        items: search
            .get("nodes")
            .and_then(Value::as_array)
            .map(|nodes| nodes.iter().filter_map(parse_item).collect())
            .unwrap_or_default(),
    })
}

fn parse_branches(data: &Value) -> Vec<GithubBranch> {
    data.pointer("/viewer/repositories/nodes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|repo| {
            let branch = text(repo.get("defaultBranchRef")?, "name")?;
            Some(GithubBranch {
                repository: text(repo, "nameWithOwner")?,
                url: format!("{}/commits/{branch}", text(repo, "url")?),
                checks: parse_checks(
                    repo.pointer("/defaultBranchRef/target/statusCheckRollup/state")
                        .and_then(Value::as_str),
                )?,
                branch,
            })
        })
        .collect()
}

/// Lê a resposta GraphQL. O segundo valor é o aviso de resultado parcial
/// (ex.: organização com SSO recusou parte da consulta).
fn parse_activity(raw: &str) -> Result<(GithubActivity, Option<String>), String> {
    let root: Value =
        serde_json::from_str(raw).map_err(|e| format!("Resposta inesperada do GitHub: {e}"))?;
    let first_error = root
        .pointer("/errors/0/message")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let missing = || {
        first_error
            .clone()
            .unwrap_or_else(|| "O GitHub respondeu sem os dados pedidos.".to_owned())
    };
    let data = root
        .get("data")
        .filter(|d| d.is_object())
        .ok_or_else(missing)?;
    let list = |key| parse_list(data, key).ok_or_else(missing);
    let activity = GithubActivity {
        login: data
            .get("viewer")
            .and_then(|v| text(v, "login"))
            .ok_or_else(missing)?,
        my_prs: list("mine")?,
        review_requests: list("review")?,
        owned_prs: list("owned")?,
        issues: list("issues")?,
        branches: parse_branches(data),
        notifications: None,
        notifications_capped: false,
    };
    Ok((
        activity,
        first_error.map(|e| format!("Resultado parcial: {e}")),
    ))
}

fn is_auth_failure(code: Option<i32>, stderr: &str) -> bool {
    code == Some(GH_EXIT_AUTH)
        || stderr.contains("gh auth login")
        || stderr.contains("Bad credentials")
        || stderr.contains("HTTP 401")
}

fn fetch() -> Result<(GithubActivity, Option<String>), Failure> {
    let gh = find_gh().ok_or_else(|| Failure {
        status: GithubStatus::GhMissing,
        message: "O GitHub CLI (gh) não foi encontrado neste computador.".to_owned(),
    })?;
    let query = format!("query={QUERY}");
    let output = run_gh(
        &gh,
        &["api", "graphql", "--hostname", "github.com", "-f", &query],
    )
    .map_err(Failure::error)?;
    if is_auth_failure(output.code, &output.stderr) {
        return Err(Failure {
            status: GithubStatus::SignedOut,
            message: "O gh não está conectado ao GitHub ou o login expirou.".to_owned(),
        });
    }
    // Erro parcial do GraphQL sai com código 1 e ainda traz `data` no stdout.
    let (mut activity, warning) = match parse_activity(&output.stdout) {
        Ok(parsed) => parsed,
        Err(parse_error) => {
            let message = if output.success() {
                parse_error
            } else {
                output.first_error_line().unwrap_or(parse_error)
            };
            return Err(Failure::error(message));
        }
    };
    // Tokens restritos não leem notificações: a contagem fica ausente, sem erro.
    let path = format!("notifications?per_page={NOTIFICATIONS_PAGE}");
    let unread = run_gh(&gh, &["api", "--hostname", "github.com", &path])
        .ok()
        .filter(|out| out.success())
        .and_then(|out| serde_json::from_str::<Vec<Value>>(&out.stdout).ok())
        .map(|list| list.len());
    activity.notifications = unread;
    activity.notifications_capped = unread.is_some_and(|n| n >= NOTIFICATIONS_PAGE);
    Ok((activity, warning))
}

fn now_unix_ms() -> Option<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| u64::try_from(d.as_millis()).ok())
}

/// Aplica o resultado: falha de rede mantém a última leitura; sem `gh` ou sem
/// login os dados antigos saem, porque podem ser de outra conta.
fn apply(
    snapshot: &mut GithubSnapshot,
    result: Result<(GithubActivity, Option<String>), Failure>,
    now_ms: Option<u64>,
) {
    match result {
        Ok((activity, warning)) => {
            *snapshot = GithubSnapshot {
                status: GithubStatus::Ready,
                activity: Some(activity),
                sampled_at_unix_ms: now_ms,
                reason: warning,
            };
        }
        Err(failure) => {
            if failure.status != GithubStatus::Error {
                snapshot.activity = None;
                snapshot.sampled_at_unix_ms = None;
            }
            snapshot.status = failure.status;
            snapshot.reason = Some(failure.message);
        }
    }
}

/// Relê o GitHub se a última tentativa for mais velha que `max_age`. Bloqueia.
fn refresh(max_age: Duration) {
    let _fetching = FETCH.lock().unwrap_or_else(|e| e.into_inner());
    if !is_older_than(max_age) {
        return;
    }
    let started = Instant::now();
    let result = fetch();
    let elapsed = started.elapsed().as_millis();
    match &result {
        Ok(_) => crate::debug::record("github_activity", elapsed, Ok(())),
        Err(failure) => crate::debug::record_failure(
            "github_activity",
            elapsed,
            crate::debug::Failure::new("Não foi possível ler a atividade do GitHub")
                .stage(format!("{:?}", failure.status))
                .detail(failure.message.clone()),
        ),
    }
    with_state(|state| {
        apply(&mut state.snapshot, result, now_unix_ms());
        state.checked = Some(Instant::now());
    });
}

/// Atualiza fora da thread de quem chama, no máximo uma leitura por intervalo.
pub fn poll_in_background() {
    let interval = if snapshot().status == GithubStatus::Ready {
        POLL_READY
    } else {
        POLL_RETRY
    };
    if !is_older_than(interval) || BACKGROUND_BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("pulse-github".to_owned())
        .spawn(move || {
            refresh(interval);
            BACKGROUND_BUSY.store(false, Ordering::SeqCst);
        });
    if spawned.is_err() {
        BACKGROUND_BUSY.store(false, Ordering::SeqCst);
    }
}

fn summarize(snapshot: &GithubSnapshot) -> GithubDockSummary {
    let Some(activity) = &snapshot.activity else {
        return GithubDockSummary {
            tooltip: match snapshot.status {
                GithubStatus::Loading | GithubStatus::Ready => "GitHub: lendo…",
                GithubStatus::GhMissing => "GitHub: gh não encontrado",
                GithubStatus::SignedOut => "GitHub: entre com gh auth login",
                GithubStatus::Error => "GitHub indisponível agora",
            }
            .to_owned(),
            ..GithubDockSummary::default()
        };
    };
    let prs = activity.my_prs.total;
    let reviews = activity.review_requests.total;
    let blocked = activity
        .my_prs
        .items
        .iter()
        .filter(|p| p.is_blocked())
        .count();
    let broken = activity
        .branches
        .iter()
        .filter(|b| b.checks == GithubChecks::Failure)
        .count();
    let count = |n: u64, one: &str, many: &str| {
        crate::plural::contar(usize::try_from(n).unwrap_or(usize::MAX), one, many)
    };
    let mut parts = vec![
        count(prs, "PR aberta", "PRs abertas"),
        format!("{reviews} para revisar"),
    ];
    if blocked > 0 {
        parts.push(crate::plural::contar(blocked, "travada", "travadas"));
    }
    if broken > 0 {
        parts.push("CI quebrado".to_owned());
    }
    if snapshot.status == GithubStatus::Error {
        parts.push("desatualizado".to_owned());
    }
    GithubDockSummary {
        open_prs: Some(prs),
        review_requests: Some(reviews),
        severity: if blocked + broken > 0 {
            2
        } else {
            u8::from(reviews > 0)
        },
        tooltip: parts.join(" · "),
    }
}

/// Resumo da última leitura; não dispara consulta.
pub fn dock_summary() -> GithubDockSummary {
    with_state(|state| summarize(&state.snapshot))
}

/// `mode`: `cached` só devolve a última leitura, `stale` relê se ela tiver mais
/// de um minuto e `force` relê sempre.
#[tauri::command]
pub async fn get_github_activity(mode: String) -> Result<GithubSnapshot, String> {
    let max_age = match mode.as_str() {
        "cached" => return Ok(snapshot()),
        "stale" => POPUP_MAX_AGE,
        "force" => Duration::ZERO,
        other => return Err(format!("Modo de leitura desconhecido: {other}")),
    };
    tauri::async_runtime::spawn_blocking(move || {
        refresh(max_age);
        snapshot()
    })
    .await
    .map_err(|e| format!("A leitura do GitHub falhou: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const EMPTY: &str = r#"{"issueCount":0,"nodes":[]}"#;

    fn response(mine: &str, review: &str, branch_state: &str, errors: &str) -> String {
        format!(
            r#"{{"data":{{"viewer":{{"login":"ana","repositories":{{"nodes":[
              {{"nameWithOwner":"ana/app","url":"https://github.com/ana/app","defaultBranchRef":{{"name":"main","target":{{"statusCheckRollup":{branch_state}}}}}}},
              {{"nameWithOwner":"ana/vazio","url":"https://github.com/ana/vazio","defaultBranchRef":null}}
            ]}}}},"mine":{mine},"review":{review},"owned":{EMPTY},"issues":{EMPTY}}}{errors}}}"#
        )
    }

    fn pr(state: &str, review: &str, mergeable: &str) -> String {
        format!(
            r#"{{"issueCount":3,"nodes":[{{"number":7,"title":"Corrige","url":"https://github.com/ana/app/pull/7",
            "isDraft":false,"updatedAt":"2026-12-20T10:00:00Z","reviewDecision":{review},"mergeable":"{mergeable}",
            "author":{{"login":"ana"}},"repository":{{"nameWithOwner":"ana/app"}},
            "commits":{{"nodes":[{{"commit":{{"statusCheckRollup":{{"state":"{state}"}}}}}}]}}}},{{}}]}}"#
        )
    }

    fn ready(raw: &str) -> GithubSnapshot {
        let mut snapshot = GithubSnapshot::default();
        apply(
            &mut snapshot,
            parse_activity(raw).map_err(Failure::error),
            Some(1),
        );
        snapshot
    }

    #[test]
    fn le_prs_ci_e_ignora_nos_incompletos() {
        let raw = response(
            &pr("FAILURE", "\"APPROVED\"", "MERGEABLE"),
            EMPTY,
            r#"{"state":"SUCCESS"}"#,
            "",
        );
        let (activity, warning) = parse_activity(&raw).unwrap();
        assert_eq!(warning, None);
        assert_eq!(activity.login, "ana");
        assert_eq!(activity.my_prs.total, 3);
        assert_eq!(activity.my_prs.items.len(), 1);
        let item = &activity.my_prs.items[0];
        assert_eq!(item.checks, Some(GithubChecks::Failure));
        assert_eq!(item.review, Some(GithubReview::Approved));
        assert!(item.is_blocked());
        assert_eq!(activity.branches.len(), 1);
        assert_eq!(
            activity.branches[0].url,
            "https://github.com/ana/app/commits/main"
        );
    }

    #[test]
    fn repositorio_sem_ci_nao_vira_sucesso_nem_falha() {
        let (activity, _) = parse_activity(&response(EMPTY, EMPTY, "null", "")).unwrap();
        assert!(activity.branches.is_empty());
    }

    #[test]
    fn busca_ausente_e_erro_e_nunca_zero() {
        let raw = response(
            "null",
            EMPTY,
            "null",
            r#","errors":[{"message":"limite excedido"}]"#,
        );
        assert_eq!(parse_activity(&raw).unwrap_err(), "limite excedido");
        assert!(parse_activity("não é json").is_err());
        let partial = response(
            EMPTY,
            EMPTY,
            "null",
            r#","errors":[{"message":"SSO exigido"}]"#,
        );
        let (_, warning) = parse_activity(&partial).unwrap();
        assert_eq!(warning.as_deref(), Some("Resultado parcial: SSO exigido"));
    }

    #[test]
    fn resumo_da_dock_prioriza_o_que_trava() {
        let blank = summarize(&GithubSnapshot::default());
        assert_eq!(blank.open_prs, None);
        assert_eq!(blank.review_requests, None);

        let ok = pr("SUCCESS", "null", "MERGEABLE");
        let calm = summarize(&ready(&response(&ok, EMPTY, "null", "")));
        assert_eq!((calm.open_prs, calm.severity), (Some(3), 0));
        assert_eq!(calm.tooltip, "3 PRs abertas · 0 para revisar");

        let review = summarize(&ready(&response(EMPTY, &ok, "null", "")));
        assert_eq!((review.review_requests, review.severity), (Some(3), 1));

        let conflict = pr("SUCCESS", "null", "CONFLICTING");
        let blocked = summarize(&ready(&response(&conflict, &ok, "null", "")));
        assert_eq!(blocked.severity, 2);

        let broken = summarize(&ready(&response(EMPTY, EMPTY, r#"{"state":"ERROR"}"#, "")));
        assert_eq!(broken.severity, 2);
        assert!(broken.tooltip.ends_with("CI quebrado"));
    }

    #[test]
    fn falha_de_rede_mantem_a_leitura_e_logout_descarta() {
        let mut snapshot = ready(&response(EMPTY, EMPTY, "null", ""));
        apply(&mut snapshot, Err(Failure::error("sem rede")), Some(2));
        assert!(snapshot.activity.is_some());
        assert_eq!(snapshot.sampled_at_unix_ms, Some(1));
        assert!(summarize(&snapshot).tooltip.ends_with("desatualizado"));

        let signed_out = Failure {
            status: GithubStatus::SignedOut,
            message: "saiu".to_owned(),
        };
        apply(&mut snapshot, Err(signed_out), Some(3));
        assert_eq!(snapshot.activity, None);
        assert_eq!(summarize(&snapshot).open_prs, None);
    }

    #[test]
    fn reconhece_falta_de_login() {
        assert!(is_auth_failure(Some(4), ""));
        assert!(is_auth_failure(Some(1), "gh: Bad credentials (HTTP 401)"));
        assert!(!is_auth_failure(
            Some(1),
            "error connecting to api.github.com"
        ));
    }
}
