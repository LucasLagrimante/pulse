//! Registro local de custo e uso do assistente (`assistant/usage.db`).
//!
//! Guarda só metadados de cada chamada (modelo, tokens, custo, latência) —
//! nunca o texto da conversa. Retenção de 180 dias.

use chrono::{Datelike, Local, TimeZone};
use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

pub const RETENTION_DAYS: i64 = 180;
const DAY_MS: i64 = 86_400_000;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageRecord {
    pub ts_ms: i64,
    pub model: String,
    pub provider: Option<String>,
    /// `chat` | `vision` | `web` | `embed`
    pub kind: String,
    pub prompt_tokens: Option<i64>,
    pub completion_tokens: Option<i64>,
    pub images: i64,
    pub web_results: i64,
    /// Custo informado pelo OpenRouter (`None` = não informado).
    pub cost_usd: Option<f64>,
    pub latency_ms: i64,
    /// Nomes das tools usadas, separados por vírgula.
    pub tools: String,
    pub ok: bool,
    /// Agrupa as rodadas de uma mesma pergunta.
    pub question_id: i64,
}

fn db_path() -> PathBuf {
    crate::storage::paths::pulse_local_dir()
        .join("assistant")
        .join("usage.db")
}

pub fn open_at(path: Option<&std::path::Path>) -> Result<Connection, String> {
    let conn = match path {
        Some(p) => {
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            Connection::open(p)
        }
        None => Connection::open_in_memory(),
    }
    .map_err(|e| format!("Banco de uso indisponível: {e}"))?;
    conn.execute_batch(
        "PRAGMA journal_mode=WAL;
         CREATE TABLE IF NOT EXISTS requests (
            id INTEGER PRIMARY KEY,
            ts_ms INTEGER NOT NULL,
            model TEXT NOT NULL,
            provider TEXT,
            kind TEXT NOT NULL,
            prompt_tokens INTEGER,
            completion_tokens INTEGER,
            images INTEGER NOT NULL DEFAULT 0,
            web_results INTEGER NOT NULL DEFAULT 0,
            cost_usd REAL,
            latency_ms INTEGER NOT NULL DEFAULT 0,
            tools TEXT NOT NULL DEFAULT '',
            ok INTEGER NOT NULL DEFAULT 1,
            question_id INTEGER NOT NULL DEFAULT 0
         );
         CREATE INDEX IF NOT EXISTS idx_requests_ts ON requests(ts_ms);",
    )
    .map_err(|e| format!("Falha ao preparar o banco de uso: {e}"))?;
    Ok(conn)
}

static CONN: OnceLock<Mutex<Option<Connection>>> = OnceLock::new();

fn with_conn<T>(f: impl FnOnce(&Connection) -> Result<T, String>) -> Result<T, String> {
    let cell = CONN.get_or_init(|| Mutex::new(None));
    let mut guard = cell.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        let conn = open_at(Some(&db_path()))?;
        let _ = prune(&conn, now_ms());
        *guard = Some(conn);
    }
    let conn = guard
        .as_ref()
        .ok_or_else(|| "Banco de uso indisponível".to_string())?;
    f(conn)
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub fn prune(conn: &Connection, now: i64) -> Result<usize, String> {
    conn.execute(
        "DELETE FROM requests WHERE ts_ms < ?1",
        params![now - RETENTION_DAYS * DAY_MS],
    )
    .map_err(|e| e.to_string())
}

pub fn insert(conn: &Connection, r: &UsageRecord) -> Result<(), String> {
    conn.execute(
        "INSERT INTO requests (ts_ms, model, provider, kind, prompt_tokens, completion_tokens,
            images, web_results, cost_usd, latency_ms, tools, ok, question_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            r.ts_ms,
            r.model,
            r.provider,
            r.kind,
            r.prompt_tokens,
            r.completion_tokens,
            r.images,
            r.web_results,
            r.cost_usd.filter(|c| c.is_finite() && *c >= 0.0),
            r.latency_ms,
            r.tools,
            r.ok as i64,
            r.question_id,
        ],
    )
    .map(|_| ())
    .map_err(|e| format!("Falha ao registrar uso: {e}"))
}

pub fn record(r: &UsageRecord) -> Result<(), String> {
    with_conn(|c| insert(c, r))
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bucket {
    pub key: String,
    pub cost_usd: f64,
    pub requests: i64,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageSummary {
    pub today_usd: f64,
    pub month_usd: f64,
    pub last7_usd: f64,
    pub last30_usd: f64,
    pub questions30: i64,
    pub requests30: i64,
    /// Requisições sem custo informado nos últimos 30 dias.
    pub unknown_cost30: i64,
    /// Custo médio por pergunta (`None` sem perguntas).
    pub avg_per_question_usd: Option<f64>,
    /// 30 dias, do mais antigo ao mais novo (`AAAA-MM-DD` local).
    pub by_day: Vec<Bucket>,
    pub by_model: Vec<Bucket>,
    pub by_kind: Vec<Bucket>,
    pub recent: Vec<UsageRecord>,
}

fn local_day(ts_ms: i64) -> String {
    Local
        .timestamp_millis_opt(ts_ms)
        .single()
        .map(|d| d.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

fn start_of_local_day(now: i64) -> i64 {
    let dt = Local
        .timestamp_millis_opt(now)
        .single()
        .unwrap_or_else(Local::now);
    Local
        .with_ymd_and_hms(dt.year(), dt.month(), dt.day(), 0, 0, 0)
        .earliest()
        .map(|d| d.timestamp_millis())
        .unwrap_or(now - now.rem_euclid(DAY_MS))
}

fn start_of_local_month(now: i64) -> i64 {
    let dt = Local
        .timestamp_millis_opt(now)
        .single()
        .unwrap_or_else(Local::now);
    Local
        .with_ymd_and_hms(dt.year(), dt.month(), 1, 0, 0, 0)
        .earliest()
        .map(|d| d.timestamp_millis())
        .unwrap_or(now - 30 * DAY_MS)
}

fn sum_since(conn: &Connection, since: i64) -> Result<f64, String> {
    conn.query_row(
        "SELECT COALESCE(SUM(cost_usd), 0) FROM requests WHERE ts_ms >= ?1",
        params![since],
        |row| row.get::<_, f64>(0),
    )
    .map_err(|e| e.to_string())
}

pub fn summarize(conn: &Connection, now: i64) -> Result<UsageSummary, String> {
    let day0 = start_of_local_day(now);
    let since30 = day0 - 29 * DAY_MS;
    let mut s = UsageSummary {
        today_usd: sum_since(conn, day0)?,
        month_usd: sum_since(conn, start_of_local_month(now))?,
        last7_usd: sum_since(conn, day0 - 6 * DAY_MS)?,
        last30_usd: sum_since(conn, since30)?,
        ..Default::default()
    };

    let mut stmt = conn
        .prepare(
            "SELECT ts_ms, model, provider, kind, prompt_tokens, completion_tokens, images,
                    web_results, cost_usd, latency_ms, tools, ok, question_id
             FROM requests WHERE ts_ms >= ?1 ORDER BY ts_ms ASC",
        )
        .map_err(|e| e.to_string())?;
    let rows: Vec<UsageRecord> = stmt
        .query_map(params![since30], |row| {
            Ok(UsageRecord {
                ts_ms: row.get(0)?,
                model: row.get(1)?,
                provider: row.get(2)?,
                kind: row.get(3)?,
                prompt_tokens: row.get(4)?,
                completion_tokens: row.get(5)?,
                images: row.get(6)?,
                web_results: row.get(7)?,
                cost_usd: row.get(8)?,
                latency_ms: row.get(9)?,
                tools: row.get(10)?,
                ok: row.get::<_, i64>(11)? != 0,
                question_id: row.get(12)?,
            })
        })
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .collect();

    let mut days: BTreeMap<String, Bucket> = BTreeMap::new();
    for i in 0..30 {
        let key = local_day(since30 + i * DAY_MS + DAY_MS / 2);
        days.insert(
            key.clone(),
            Bucket {
                key,
                ..Default::default()
            },
        );
    }
    let mut models: BTreeMap<String, Bucket> = BTreeMap::new();
    let mut kinds: BTreeMap<String, Bucket> = BTreeMap::new();
    let mut questions = std::collections::HashSet::new();
    for r in &rows {
        let cost = r.cost_usd.unwrap_or(0.0);
        if r.cost_usd.is_none() {
            s.unknown_cost30 += 1;
        }
        if r.question_id != 0 {
            questions.insert(r.question_id);
        }
        for (map, key) in [
            (&mut days, local_day(r.ts_ms)),
            (&mut models, r.model.clone()),
            (&mut kinds, r.kind.clone()),
        ] {
            let b = map.entry(key.clone()).or_insert_with(|| Bucket {
                key,
                ..Default::default()
            });
            b.cost_usd += cost;
            b.requests += 1;
        }
    }
    s.requests30 = rows.len() as i64;
    s.questions30 = questions.len() as i64;
    s.avg_per_question_usd = (s.questions30 > 0).then(|| s.last30_usd / s.questions30 as f64);
    s.by_day = days.into_values().collect();
    let mut by_model: Vec<Bucket> = models.into_values().collect();
    by_model.sort_by(|a, b| b.cost_usd.total_cmp(&a.cost_usd));
    s.by_model = by_model;
    let mut by_kind: Vec<Bucket> = kinds.into_values().collect();
    by_kind.sort_by(|a, b| b.cost_usd.total_cmp(&a.cost_usd));
    s.by_kind = by_kind;
    s.recent = rows.into_iter().rev().take(50).collect();
    Ok(s)
}

pub fn summary() -> Result<UsageSummary, String> {
    with_conn(|c| summarize(c, now_ms()))
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BudgetState {
    pub blocked: bool,
    pub warning: bool,
    pub message: Option<String>,
}

/// Bloqueia ao atingir o orçamento; avisa a partir de 80%.
pub fn budget_state(today: f64, month: f64, daily: f64, monthly: f64) -> BudgetState {
    let ratio = |spent: f64, limit: f64| if limit > 0.0 { spent / limit } else { 0.0 };
    let d = ratio(today, daily);
    let m = ratio(month, monthly);
    if d >= 1.0 {
        return BudgetState {
            blocked: true,
            warning: true,
            message: Some(format!(
                "Orçamento diário de US$ {daily:.2} atingido. O assistente volta amanhã ou quando você aumentar o limite."
            )),
        };
    }
    if m >= 1.0 {
        return BudgetState {
            blocked: true,
            warning: true,
            message: Some(format!(
                "Orçamento mensal de US$ {monthly:.2} atingido. Aumente o limite para continuar."
            )),
        };
    }
    let warning = d >= 0.8 || m >= 0.8;
    BudgetState {
        blocked: false,
        warning,
        message: warning.then(|| "Mais de 80% do orçamento já foi usado.".to_owned()),
    }
}

pub fn current_budget(daily: f64, monthly: f64) -> Result<BudgetState, String> {
    with_conn(|c| {
        let now = now_ms();
        Ok(budget_state(
            sum_since(c, start_of_local_day(now))?,
            sum_since(c, start_of_local_month(now))?,
            daily,
            monthly,
        ))
    })
}

/// Identificador de uma pergunta (agrupa as rodadas de tools no painel).
pub fn new_question_id() -> i64 {
    now_ms()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(ts: i64, model: &str, kind: &str, cost: Option<f64>, q: i64) -> UsageRecord {
        UsageRecord {
            ts_ms: ts,
            model: model.into(),
            kind: kind.into(),
            cost_usd: cost,
            ok: true,
            question_id: q,
            ..Default::default()
        }
    }

    #[test]
    fn summary_aggregates_and_tracks_unknown_costs() {
        let conn = open_at(None).unwrap();
        let now = now_ms();
        insert(&conn, &rec(now - 1000, "a/x", "chat", Some(0.002), 1)).unwrap();
        insert(&conn, &rec(now - 900, "a/x", "web", Some(0.004), 1)).unwrap();
        insert(&conn, &rec(now - 800, "b/y", "vision", None, 2)).unwrap();
        insert(&conn, &rec(now - 40 * DAY_MS, "a/x", "chat", Some(9.0), 3)).unwrap();
        let s = summarize(&conn, now).unwrap();
        assert!((s.today_usd - 0.006).abs() < 1e-9);
        assert!((s.last30_usd - 0.006).abs() < 1e-9);
        assert_eq!(s.requests30, 3);
        assert_eq!(s.questions30, 2);
        assert_eq!(s.unknown_cost30, 1);
        assert_eq!(s.by_day.len(), 30);
        assert_eq!(s.by_model[0].key, "a/x");
        assert_eq!(s.recent.len(), 3);
        assert_eq!(s.recent[0].model, "b/y");
        assert!((s.avg_per_question_usd.unwrap() - 0.003).abs() < 1e-9);
    }

    #[test]
    fn invalid_costs_are_stored_as_unknown() {
        let conn = open_at(None).unwrap();
        let now = now_ms();
        insert(&conn, &rec(now, "a/x", "chat", Some(f64::NAN), 1)).unwrap();
        insert(&conn, &rec(now, "a/x", "chat", Some(-1.0), 1)).unwrap();
        let s = summarize(&conn, now).unwrap();
        assert_eq!(s.unknown_cost30, 2);
        assert_eq!(s.today_usd, 0.0);
    }

    #[test]
    fn prune_removes_old_rows() {
        let conn = open_at(None).unwrap();
        let now = now_ms();
        insert(
            &conn,
            &rec(
                now - (RETENTION_DAYS + 1) * DAY_MS,
                "a/x",
                "chat",
                Some(1.0),
                1,
            ),
        )
        .unwrap();
        insert(&conn, &rec(now, "a/x", "chat", Some(1.0), 2)).unwrap();
        assert_eq!(prune(&conn, now).unwrap(), 1);
    }

    #[test]
    fn budget_blocks_and_warns() {
        assert!(budget_state(0.5, 1.0, 0.5, 5.0).blocked);
        assert!(budget_state(0.1, 5.0, 0.5, 5.0).blocked);
        let warn = budget_state(0.41, 1.0, 0.5, 5.0);
        assert!(!warn.blocked && warn.warning);
        let ok = budget_state(0.1, 1.0, 0.5, 5.0);
        assert!(!ok.blocked && !ok.warning && ok.message.is_none());
        // Limite zero = sem limite
        assert!(!budget_state(99.0, 99.0, 0.0, 0.0).blocked);
    }
}
