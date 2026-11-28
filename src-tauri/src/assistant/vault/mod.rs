//! Integração com o vault Obsidian: índice local, busca e criação de notas.

pub mod chunk;
pub mod detect;
pub mod index;
pub mod search;
pub mod write;

use rusqlite::Connection;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Reescaneia o vault antes de buscar se a última sincronização for mais velha.
const RESYNC_AFTER: Duration = Duration::from_secs(120);
/// Libera os vetores da memória depois de ocioso.
const VECTORS_IDLE: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultStatus {
    pub configured: bool,
    pub path: String,
    pub exists: bool,
    pub indexing: bool,
    pub last_report: Option<index::IndexReport>,
    pub last_sync_ms: Option<i64>,
    pub error: Option<String>,
}

struct State {
    conn: Option<(PathBuf, Connection)>,
    store: Option<(Instant, search::VectorStore)>,
    last_sync: Option<Instant>,
    status: VaultStatus,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn db_path() -> PathBuf {
    crate::storage::paths::pulse_local_dir()
        .join("assistant")
        .join("vault-index.db")
}

fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let state = guard.get_or_insert_with(|| State {
        conn: None,
        store: None,
        last_sync: None,
        status: VaultStatus::default(),
    });
    f(state)
}

fn root_from_config() -> Result<PathBuf, String> {
    let cfg = super::config::load();
    if cfg.vault.path.is_empty() {
        return Err("Nenhum vault do Obsidian configurado no Pulse Assistente.".into());
    }
    let root = PathBuf::from(&cfg.vault.path);
    if !root.is_dir() {
        return Err("A pasta do vault não existe mais.".into());
    }
    Ok(root)
}

fn ensure_conn(state: &mut State) -> Result<(), String> {
    let path = db_path();
    if state.conn.as_ref().map(|(p, _)| p != &path).unwrap_or(true) {
        state.conn = Some((path.clone(), index::open(Some(&path))?));
    }
    Ok(())
}

pub fn status() -> VaultStatus {
    let cfg = super::config::load();
    with_state(|s| {
        let mut st = s.status.clone();
        st.configured = !cfg.vault.path.is_empty();
        st.path = cfg.vault.path.clone();
        st.exists = st.configured && Path::new(&cfg.vault.path).is_dir();
        st
    })
}

/// Sincroniza o índice (bloqueante; chamar fora da thread da UI).
pub fn sync(embed: Option<index::EmbedFn>) -> Result<index::IndexReport, String> {
    let root = root_from_config()?;
    let cfg = super::config::load();
    with_state(|s| s.status.indexing = true);
    // Conexão própria fora do lock: status e busca seguem respondendo (WAL).
    let result = index::open(Some(&db_path()))
        .and_then(|conn| index::sync(&conn, &root, &cfg.vault.excluded_folders, embed));
    with_state(|s| {
        s.status.indexing = false;
        s.store = None;
        if result.is_ok() {
            s.last_sync = Some(Instant::now());
        }
        match &result {
            Ok(r) => {
                s.status.last_report = Some(r.clone());
                s.status.last_sync_ms = Some(chrono::Utc::now().timestamp_millis());
                s.status.error = None;
            }
            Err(e) => s.status.error = Some(e.clone()),
        }
    });
    result
}

pub fn search(
    text: &str,
    k: usize,
    embed: Option<index::EmbedFn>,
) -> Result<Vec<search::Hit>, String> {
    // Durante uma indexação em andamento, busca no que já está indexado.
    let stale = with_state(|s| {
        !s.status.indexing
            && s.last_sync
                .map(|t| t.elapsed() > RESYNC_AFTER)
                .unwrap_or(true)
    });
    if stale {
        sync(embed)?;
    }
    let query_vec = embed
        .and_then(|f| f(vec![text.to_owned()]).ok())
        .and_then(|mut v| v.pop());
    with_state(|s| {
        ensure_conn(s)?;
        let (_, conn) = s.conn.as_ref().ok_or("índice indisponível")?;
        if s.store.is_none() && query_vec.is_some() {
            s.store = Some((Instant::now(), search::VectorStore::load(conn)?));
        }
        if let Some((at, _)) = s.store.as_mut() {
            *at = Instant::now();
        }
        let store = s.store.as_ref().map(|(_, st)| st);
        search::search(conn, store, query_vec.as_deref(), text, k)
    })
}

pub fn read(relative: &str) -> Result<(String, bool), String> {
    let root = root_from_config()?;
    write::read_note(&root, relative)
}

pub fn create_note(
    title: &str,
    content: &str,
    folder: Option<&str>,
    embed: Option<index::EmbedFn>,
) -> Result<String, String> {
    let root = root_from_config()?;
    let cfg = super::config::load();
    let folder = folder
        .map(str::trim)
        .filter(|f| !f.is_empty())
        .unwrap_or(&cfg.vault.output_folder);
    let now = chrono::Local::now().format("%Y-%m-%dT%H:%M").to_string();
    let rel = write::create_note(&root, folder, title, content, &now)?;
    // Entra no índice na hora (falha aqui não desfaz a nota).
    let _ = with_state(|s| -> Result<(), String> {
        ensure_conn(s)?;
        let (_, conn) = s.conn.as_ref().ok_or("índice indisponível")?;
        index::index_one(conn, &root, &rel, embed)?;
        s.store = None;
        Ok(())
    });
    Ok(rel)
}

/// Caminho absoluto de uma nota (para abrir no Obsidian).
pub fn absolute(relative: &str) -> Result<PathBuf, String> {
    let root = root_from_config()?;
    write::resolve_inside(&root, relative)
}

/// Libera vetores ociosos e fecha o banco (chamado periodicamente).
pub fn release_idle() {
    with_state(|s| {
        if s.store
            .as_ref()
            .is_some_and(|(at, _)| at.elapsed() > VECTORS_IDLE)
        {
            s.store = None;
            s.conn = None;
        }
    });
}

/// Esquece o índice atual (troca de vault).
pub fn reset() {
    with_state(|s| {
        s.store = None;
        s.last_sync = None;
        s.status = VaultStatus::default();
    });
}
