//! Coleta e controle de mídia do sistema para o Pulse Shell.
//!
//! - **Linux**: MPRIS2 sobre D-Bus de sessão (`org.mpris.MediaPlayer2.*`), via `zbus`.
//!   Compatível com Spotify, Chromium/Chrome, Firefox, VLC, Elisa, Rhythmbox, etc.
//! - **Windows**: WinRT SMTC (`GlobalSystemMediaTransportControlsSessionManager`).
//!
//! A Barra Superior exibe o chip apenas quando há um player com `status == "playing"`.
//! O popup (`ShellMediaPanel`) também enxerga players pausados para permitir retomar
//! a reprodução sem que o painel desapareça ao clicar em Pausar.

use serde::Serialize;
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

const MAX_ART_BYTES: usize = 512 * 1024;
const MAX_ART_CACHE: usize = 24;
const SUMMARY_CACHE_TTL: Duration = Duration::from_millis(1200);

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ShellMediaPlayer {
    pub id: String,
    pub player_name: String,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub art_data_url: Option<String>,
    /// `"playing"`, `"paused"` ou `"stopped"`.
    pub status: String,
    pub position_ms: Option<u64>,
    pub duration_ms: Option<u64>,
    pub can_go_next: bool,
    pub can_go_previous: bool,
    pub can_play_pause: bool,
    pub can_seek: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ShellMediaSnapshot {
    pub supported: bool,
    pub active_player: Option<ShellMediaPlayer>,
    pub players: Vec<ShellMediaPlayer>,
}

/// Resumo leve entregue à Barra Superior (apenas quando há player tocando).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ShellMediaSummary {
    pub id: String,
    pub player_name: String,
    pub title: String,
    pub artist: Option<String>,
    pub art_data_url: Option<String>,
    pub is_playing: bool,
}

impl ShellMediaSummary {
    pub fn from_playing(player: &ShellMediaPlayer) -> Option<Self> {
        if player.status != "playing" {
            return None;
        }
        Some(Self {
            id: player.id.clone(),
            player_name: player.player_name.clone(),
            title: player.title.clone(),
            artist: player.artist.clone(),
            art_data_url: player.art_data_url.clone(),
            is_playing: true,
        })
    }

    /// Resumo do player principal mesmo pausado (widget da Dock: permite retomar).
    pub fn from_active(player: &ShellMediaPlayer) -> Option<Self> {
        if player.status != "playing" && player.status != "paused" {
            return None;
        }
        Some(Self {
            id: player.id.clone(),
            player_name: player.player_name.clone(),
            title: player.title.clone(),
            artist: player.artist.clone(),
            art_data_url: player.art_data_url.clone(),
            is_playing: player.status == "playing",
        })
    }

    /// Texto compacto para a barra Win32 (título truncado com reticências).
    pub fn compact_label(&self, max_chars: usize) -> String {
        let base = if !self.title.trim().is_empty() {
            self.title.trim()
        } else if let Some(ref artist) = self.artist {
            artist.trim()
        } else {
            self.player_name.trim()
        };
        truncate_chars(base, max_chars)
    }
}

pub fn truncate_chars(text: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_owned();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = text.chars().take(keep).collect();
    out.push('…');
    out
}

/// Escolhe o player principal: prioriza quem está tocando; senão o primeiro pausado.
pub fn select_active_player(players: &[ShellMediaPlayer]) -> Option<ShellMediaPlayer> {
    if let Some(playing) = players.iter().find(|p| p.status == "playing") {
        return Some(playing.clone());
    }
    players
        .iter()
        .find(|p| p.status == "paused")
        .cloned()
        .or_else(|| players.first().cloned())
}

/// Detecta o tipo MIME da capa pelos magic bytes.
pub fn detect_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() < 12 {
        return None;
    }
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some("image/png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg");
    }
    if bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    None
}

fn encode_image_data_url(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() || bytes.len() > MAX_ART_BYTES {
        return None;
    }
    let mime = detect_image_mime(bytes)?;
    use base64::Engine;
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    Some(format!("data:{mime};base64,{encoded}"))
}

/// Decodifica percent-encoding simples em URLs `file:///...`.
pub fn decode_file_url(url: &str) -> Option<String> {
    let raw = url.strip_prefix("file://")?;
    let path_part = raw.strip_prefix("localhost").unwrap_or(raw);
    let bytes = path_part.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex_str, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).ok()
}

fn art_cache() -> &'static Mutex<HashMap<String, Option<String>>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Option<String>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

struct CachedSummary {
    at: Instant,
    summary: Option<ShellMediaSummary>,
}

fn summary_cache() -> &'static Mutex<Option<CachedSummary>> {
    static CACHE: OnceLock<Mutex<Option<CachedSummary>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

pub fn invalidate_summary_cache() {
    if let Ok(mut guard) = summary_cache().lock() {
        *guard = None;
    }
}

/// Resumo em cache curto do player principal (tocando ou pausado): a Dock
/// mostra os dois estados; a Barra Superior usa só o que está tocando.
pub fn sample_active_summary() -> Option<ShellMediaSummary> {
    if let Ok(guard) = summary_cache().lock() {
        if let Some(ref cached) = *guard {
            if cached.at.elapsed() < SUMMARY_CACHE_TTL {
                return cached.summary.clone();
            }
        }
    }
    let snapshot = read_media_state();
    // `select_active_player` prioriza quem está tocando.
    let summary =
        select_active_player(&snapshot.players).and_then(|p| ShellMediaSummary::from_active(&p));
    if let Ok(mut guard) = summary_cache().lock() {
        *guard = Some(CachedSummary {
            at: Instant::now(),
            summary: summary.clone(),
        });
    }
    summary
}

/// Resumo em cache curto para a Barra Superior (apenas quando há player tocando).
pub fn sample_playing_summary() -> Option<ShellMediaSummary> {
    sample_active_summary().filter(|s| s.is_playing)
}

pub fn read_media_state() -> ShellMediaSnapshot {
    #[cfg(target_os = "linux")]
    {
        linux_impl::read_media_state()
    }
    #[cfg(windows)]
    {
        windows_impl::read_media_state()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        ShellMediaSnapshot {
            supported: false,
            active_player: None,
            players: Vec::new(),
        }
    }
}

pub fn execute_media_command(
    player_id: Option<&str>,
    action: &str,
    position_ms: Option<u64>,
) -> Result<ShellMediaSnapshot, String> {
    #[cfg(target_os = "linux")]
    {
        linux_impl::execute_command(player_id, action, position_ms)?;
        invalidate_summary_cache();
        Ok(linux_impl::read_media_state())
    }
    #[cfg(windows)]
    {
        windows_impl::execute_command(player_id, action, position_ms)?;
        invalidate_summary_cache();
        Ok(windows_impl::read_media_state())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (player_id, action, position_ms);
        Err("Controle de mídia não disponível nesta plataforma.".to_owned())
    }
}

// ---------------------------------------------------------------------------
// Linux: MPRIS2 sobre D-Bus de sessão (`zbus`)
// ---------------------------------------------------------------------------

#[cfg(target_os = "linux")]
mod linux_impl {
    use super::*;
    use std::path::Path;
    use zbus::{
        blocking::{connection::Builder, Connection},
        zvariant::{ObjectPath, OwnedValue, Value},
    };

    const MPRIS_PREFIX: &str = "org.mpris.MediaPlayer2.";
    const MPRIS_PATH: &str = "/org/mpris/MediaPlayer2";
    const IFACE_ROOT: &str = "org.mpris.MediaPlayer2";
    const IFACE_PLAYER: &str = "org.mpris.MediaPlayer2.Player";
    const CALL_TIMEOUT: Duration = Duration::from_millis(800);

    fn session_conn() -> &'static Mutex<Option<Connection>> {
        static CONN: OnceLock<Mutex<Option<Connection>>> = OnceLock::new();
        CONN.get_or_init(|| Mutex::new(None))
    }

    fn with_connection<T>(f: impl FnOnce(&Connection) -> Result<T, String>) -> Result<T, String> {
        let mut guard = session_conn()
            .lock()
            .map_err(|_| "Falha ao sincronizar conexão D-Bus.".to_owned())?;
        if guard.is_none() {
            let conn = Builder::session()
                .map_err(|e| format!("Sessão D-Bus indisponível: {e}"))?
                .method_timeout(CALL_TIMEOUT)
                .build()
                .map_err(|e| format!("Falha ao conectar ao D-Bus: {e}"))?;
            *guard = Some(conn);
        }
        let result = f(guard.as_ref().expect("conexão inicializada"));
        if result.is_err() {
            // Descarta a conexão em erro para tentar reconectar na próxima chamada.
            *guard = None;
        }
        result
    }

    fn list_mpris_services(conn: &Connection) -> Result<Vec<String>, String> {
        let reply = conn
            .call_method(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                Some("org.freedesktop.DBus"),
                "ListNames",
                &(),
            )
            .map_err(|e| format!("Falha ao listar serviços D-Bus: {e}"))?;
        let names: Vec<String> = reply
            .body()
            .deserialize()
            .map_err(|e| format!("Resposta inválida de ListNames: {e}"))?;
        let mut players: Vec<String> = names
            .into_iter()
            .filter(|n| n.starts_with(MPRIS_PREFIX))
            .collect();
        players.sort();
        // Evita duplicar `playerctld` quando já existe o player real listado.
        if players.len() > 1 {
            players.retain(|n| n != "org.mpris.MediaPlayer2.playerctld");
        }
        Ok(players)
    }

    fn get_player_identity(conn: &Connection, bus_name: &str) -> String {
        let fallback = bus_name
            .strip_prefix(MPRIS_PREFIX)
            .unwrap_or(bus_name)
            .split('.')
            .next()
            .unwrap_or("Player");
        let fallback_cap = {
            let mut chars = fallback.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => "Player".to_owned(),
            }
        };
        let Ok(reply) = conn.call_method(
            Some(bus_name),
            MPRIS_PATH,
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &(IFACE_ROOT, "Identity"),
        ) else {
            return fallback_cap;
        };
        let Ok(val) = reply.body().deserialize::<OwnedValue>() else {
            return fallback_cap;
        };
        value_to_string(&val)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(fallback_cap)
    }

    fn get_player_props(
        conn: &Connection,
        bus_name: &str,
    ) -> Result<HashMap<String, OwnedValue>, String> {
        let reply = conn
            .call_method(
                Some(bus_name),
                MPRIS_PATH,
                Some("org.freedesktop.DBus.Properties"),
                "GetAll",
                &(IFACE_PLAYER,),
            )
            .map_err(|e| format!("Falha ao ler propriedades de {bus_name}: {e}"))?;
        reply
            .body()
            .deserialize()
            .map_err(|e| format!("Propriedades inválidas em {bus_name}: {e}"))
    }

    fn value_to_string(v: &Value<'_>) -> Option<String> {
        match v {
            Value::Str(s) => Some(s.as_str().trim().to_owned()),
            Value::ObjectPath(p) => Some(p.as_str().to_owned()),
            Value::Value(inner) => value_to_string(inner),
            _ => None,
        }
    }

    fn value_to_bool(v: &Value<'_>) -> Option<bool> {
        match v {
            Value::Bool(b) => Some(*b),
            Value::Value(inner) => value_to_bool(inner),
            _ => None,
        }
    }

    fn value_to_i64(v: &Value<'_>) -> Option<i64> {
        match v {
            Value::I64(n) => Some(*n),
            Value::U64(n) => i64::try_from(*n).ok(),
            Value::I32(n) => Some(i64::from(*n)),
            Value::U32(n) => Some(i64::from(*n)),
            Value::Value(inner) => value_to_i64(inner),
            _ => None,
        }
    }

    fn value_to_artist(v: &Value<'_>) -> Option<String> {
        match v {
            Value::Str(s) => {
                let t = s.as_str().trim();
                if t.is_empty() {
                    None
                } else {
                    Some(t.to_owned())
                }
            }
            Value::Array(arr) => {
                let parts: Vec<String> = arr
                    .iter()
                    .filter_map(value_to_string)
                    .filter(|s| !s.is_empty())
                    .collect();
                if parts.is_empty() {
                    None
                } else {
                    Some(parts.join(", "))
                }
            }
            Value::Value(inner) => value_to_artist(inner),
            _ => None,
        }
    }

    fn load_art_data_url(art_url: &str) -> Option<String> {
        let trimmed = art_url.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Ok(cache) = art_cache().lock() {
            if let Some(cached) = cache.get(trimmed) {
                return cached.clone();
            }
        }

        let loaded = if trimmed.starts_with("file://") {
            decode_file_url(trimmed).and_then(|path_str| {
                let path = Path::new(&path_str);
                let meta = std::fs::metadata(path).ok()?;
                if !meta.is_file() || meta.len() as usize > MAX_ART_BYTES {
                    return None;
                }
                let bytes = std::fs::read(path).ok()?;
                encode_image_data_url(&bytes)
            })
        } else if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
            let client = reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs(2))
                .build()
                .ok();
            client.and_then(|c| {
                let resp = c.get(trimmed).send().ok()?;
                if !resp.status().is_success() {
                    return None;
                }
                let bytes = resp.bytes().ok()?;
                encode_image_data_url(&bytes)
            })
        } else {
            None
        };

        if let Ok(mut cache) = art_cache().lock() {
            if cache.len() >= MAX_ART_CACHE {
                cache.clear();
            }
            cache.insert(trimmed.to_owned(), loaded.clone());
        }
        loaded
    }

    struct ParsedMeta {
        title: String,
        artist: Option<String>,
        album: Option<String>,
        art_url: Option<String>,
        duration_ms: Option<u64>,
        track_id: Option<String>,
    }

    fn parse_metadata(v: &Value<'_>) -> ParsedMeta {
        let mut meta = ParsedMeta {
            title: String::new(),
            artist: None,
            album: None,
            art_url: None,
            duration_ms: None,
            track_id: None,
        };
        let dict = match v {
            Value::Dict(d) => d,
            Value::Value(inner) => match inner.as_ref() {
                Value::Dict(d) => d,
                _ => return meta,
            },
            _ => return meta,
        };
        for (k, val) in dict.iter() {
            let Some(key) = value_to_string(k) else {
                continue;
            };
            match key.as_str() {
                "xesam:title" => {
                    if let Some(s) = value_to_string(val) {
                        meta.title = s;
                    }
                }
                "xesam:artist" => {
                    meta.artist = value_to_artist(val);
                }
                "xesam:album" => {
                    meta.album = value_to_string(val).filter(|s| !s.is_empty());
                }
                "mpris:artUrl" => {
                    meta.art_url = value_to_string(val).filter(|s| !s.is_empty());
                }
                "mpris:length" => {
                    if let Some(us) = value_to_i64(val) {
                        if us > 0 {
                            meta.duration_ms = Some((us as u64) / 1000);
                        }
                    }
                }
                "mpris:trackid" => {
                    meta.track_id = value_to_string(val).filter(|s| s.starts_with('/'));
                }
                _ => {}
            }
        }
        meta
    }

    fn read_single_player(conn: &Connection, bus_name: &str) -> Option<ShellMediaPlayer> {
        let props = get_player_props(conn, bus_name).ok()?;
        let status_raw = props
            .get("PlaybackStatus")
            .and_then(|v| value_to_string(v))
            .unwrap_or_default();
        let status = match status_raw.as_str() {
            "Playing" => "playing",
            "Paused" => "paused",
            _ => "stopped",
        };
        let meta = props
            .get("Metadata")
            .map(|v| parse_metadata(v))
            .unwrap_or(ParsedMeta {
                title: String::new(),
                artist: None,
                album: None,
                art_url: None,
                duration_ms: None,
                track_id: None,
            });

        // Ignora players completamente parados e sem faixa carregada.
        if status == "stopped" && meta.title.is_empty() && meta.artist.is_none() {
            return None;
        }

        let player_name = get_player_identity(conn, bus_name);
        let title = if meta.title.is_empty() {
            player_name.clone()
        } else {
            meta.title
        };
        let position_ms = props
            .get("Position")
            .and_then(|v| value_to_i64(v))
            .and_then(|us| {
                if us >= 0 {
                    Some((us as u64) / 1000)
                } else {
                    None
                }
            });
        let can_play = props
            .get("CanPlay")
            .and_then(|v| value_to_bool(v))
            .unwrap_or(true);
        let can_pause = props
            .get("CanPause")
            .and_then(|v| value_to_bool(v))
            .unwrap_or(true);
        let can_go_next = props
            .get("CanGoNext")
            .and_then(|v| value_to_bool(v))
            .unwrap_or(false);
        let can_go_previous = props
            .get("CanGoPrevious")
            .and_then(|v| value_to_bool(v))
            .unwrap_or(false);
        let can_seek = props
            .get("CanSeek")
            .and_then(|v| value_to_bool(v))
            .unwrap_or(false)
            && meta.duration_ms.is_some();

        let art_data_url = meta.art_url.as_deref().and_then(load_art_data_url);

        Some(ShellMediaPlayer {
            id: bus_name.to_owned(),
            player_name,
            title,
            artist: meta.artist,
            album: meta.album,
            art_data_url,
            status: status.to_owned(),
            position_ms,
            duration_ms: meta.duration_ms,
            can_go_next,
            can_go_previous,
            can_play_pause: can_play || can_pause,
            can_seek,
        })
    }

    pub fn read_media_state() -> ShellMediaSnapshot {
        let result = with_connection(|conn| {
            let services = list_mpris_services(conn)?;
            let mut players = Vec::new();
            for bus_name in services {
                if let Some(player) = read_single_player(conn, &bus_name) {
                    players.push(player);
                }
            }
            // Mantém players tocando primeiro na lista.
            players.sort_by_key(|p| match p.status.as_str() {
                "playing" => 0,
                "paused" => 1,
                _ => 2,
            });
            let active_player = select_active_player(&players);
            Ok(ShellMediaSnapshot {
                supported: true,
                active_player,
                players,
            })
        });
        result.unwrap_or(ShellMediaSnapshot {
            supported: true,
            active_player: None,
            players: Vec::new(),
        })
    }

    pub fn execute_command(
        player_id: Option<&str>,
        action: &str,
        position_ms: Option<u64>,
    ) -> Result<(), String> {
        let target_id = match player_id.map(str::trim).filter(|s| !s.is_empty()) {
            Some(id) => id.to_owned(),
            None => read_media_state()
                .active_player
                .map(|p| p.id)
                .ok_or_else(|| "Nenhum player de mídia ativo.".to_owned())?,
        };
        if !target_id.starts_with(MPRIS_PREFIX) {
            return Err("Identificador de player inválido.".to_owned());
        }

        with_connection(|conn| match action {
            "play_pause" => conn
                .call_method(
                    Some(target_id.as_str()),
                    MPRIS_PATH,
                    Some(IFACE_PLAYER),
                    "PlayPause",
                    &(),
                )
                .map(|_| ())
                .map_err(|e| format!("Falha ao alternar reprodução: {e}")),
            "next" => conn
                .call_method(
                    Some(target_id.as_str()),
                    MPRIS_PATH,
                    Some(IFACE_PLAYER),
                    "Next",
                    &(),
                )
                .map(|_| ())
                .map_err(|e| format!("Falha ao avançar faixa: {e}")),
            "previous" => conn
                .call_method(
                    Some(target_id.as_str()),
                    MPRIS_PATH,
                    Some(IFACE_PLAYER),
                    "Previous",
                    &(),
                )
                .map(|_| ())
                .map_err(|e| format!("Falha ao voltar faixa: {e}")),
            "seek" => {
                let target_ms =
                    position_ms.ok_or_else(|| "Posição de busca não informada.".to_owned())?;
                let target_us = i64::try_from(target_ms.saturating_mul(1000))
                    .map_err(|_| "Posição fora do limite.".to_owned())?;
                let props = get_player_props(conn, &target_id)?;
                let track_id = props
                    .get("Metadata")
                    .and_then(|v| parse_metadata(v).track_id);
                if let Some(tid) = track_id {
                    if let Ok(obj_path) = ObjectPath::try_from(tid.as_str()) {
                        if conn
                            .call_method(
                                Some(target_id.as_str()),
                                MPRIS_PATH,
                                Some(IFACE_PLAYER),
                                "SetPosition",
                                &(obj_path, target_us),
                            )
                            .is_ok()
                        {
                            return Ok(());
                        }
                    }
                }
                // Fallback: Seek relativo a partir da posição atual.
                let current_us = props
                    .get("Position")
                    .and_then(|v| value_to_i64(v))
                    .unwrap_or(0);
                let delta_us = target_us.saturating_sub(current_us);
                conn.call_method(
                    Some(target_id.as_str()),
                    MPRIS_PATH,
                    Some(IFACE_PLAYER),
                    "Seek",
                    &(delta_us,),
                )
                .map(|_| ())
                .map_err(|e| format!("Falha ao ajustar posição da faixa: {e}"))
            }
            _ => Err(format!("Ação de mídia desconhecida: {action}")),
        })
    }
}

// ---------------------------------------------------------------------------
// Windows: SMTC (GlobalSystemMediaTransportControlsSessionManager)
// ---------------------------------------------------------------------------

#[cfg(windows)]
mod windows_impl {
    use super::*;
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSession,
        GlobalSystemMediaTransportControlsSessionManager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus,
    };
    use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};

    fn friendly_app_name(app_id: &str) -> String {
        let base = app_id.rsplit(['\\', '/', '!']).next().unwrap_or(app_id);
        let stripped = base
            .strip_suffix(".exe")
            .or_else(|| base.strip_suffix(".EXE"))
            .unwrap_or(base)
            .trim();
        if stripped.is_empty() {
            "Player".to_owned()
        } else {
            stripped.to_owned()
        }
    }

    fn read_thumbnail(
        cache_key: &str,
        thumb: Option<IRandomAccessStreamReference>,
    ) -> Option<String> {
        if let Ok(cache) = art_cache().lock() {
            if let Some(cached) = cache.get(cache_key) {
                return cached.clone();
            }
        }
        let loaded = thumb.and_then(|t| {
            let stream = t.OpenReadAsync().ok()?.get().ok()?;
            let size = stream.Size().ok()? as usize;
            if size == 0 || size > MAX_ART_BYTES {
                return None;
            }
            let input = stream.GetInputStreamAt(0).ok()?;
            let reader = DataReader::CreateDataReader(&input).ok()?;
            reader.LoadAsync(size as u32).ok()?.get().ok()?;
            let mut buf = vec![0u8; size];
            reader.ReadBytes(&mut buf).ok()?;
            encode_image_data_url(&buf)
        });
        if let Ok(mut cache) = art_cache().lock() {
            if cache.len() >= MAX_ART_CACHE {
                cache.clear();
            }
            cache.insert(cache_key.to_owned(), loaded.clone());
        }
        loaded
    }

    fn read_session(
        session: &GlobalSystemMediaTransportControlsSession,
    ) -> Option<ShellMediaPlayer> {
        let id = session.SourceAppUserModelId().ok()?.to_string_lossy();
        let playback = session.GetPlaybackInfo().ok()?;
        let status = match playback.PlaybackStatus().ok()? {
            GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing => "playing",
            GlobalSystemMediaTransportControlsSessionPlaybackStatus::Paused => "paused",
            _ => "stopped",
        };
        let props = session.TryGetMediaPropertiesAsync().ok()?.get().ok();
        let title_raw = props
            .as_ref()
            .and_then(|p| p.Title().ok())
            .map(|s| s.to_string_lossy().trim().to_owned())
            .unwrap_or_default();
        let artist = props
            .as_ref()
            .and_then(|p| p.Artist().ok())
            .map(|s| s.to_string_lossy().trim().to_owned())
            .filter(|s| !s.is_empty());
        let album = props
            .as_ref()
            .and_then(|p| p.AlbumTitle().ok())
            .map(|s| s.to_string_lossy().trim().to_owned())
            .filter(|s| !s.is_empty());

        if status == "stopped" && title_raw.is_empty() && artist.is_none() {
            return None;
        }

        let player_name = friendly_app_name(&id);
        let title = if title_raw.is_empty() {
            player_name.clone()
        } else {
            title_raw
        };

        let cache_key = format!("smtc::{id}::{title}::{}", artist.as_deref().unwrap_or(""));
        let thumb = props.as_ref().and_then(|p| p.Thumbnail().ok());
        let art_data_url = read_thumbnail(&cache_key, thumb);

        let controls = playback.Controls().ok();
        let can_go_next = controls
            .as_ref()
            .and_then(|c| c.IsNextEnabled().ok())
            .unwrap_or(false);
        let can_go_previous = controls
            .as_ref()
            .and_then(|c| c.IsPreviousEnabled().ok())
            .unwrap_or(false);
        let can_play_pause = controls
            .as_ref()
            .and_then(|c| c.IsPlayPauseToggleEnabled().ok())
            .unwrap_or(true);
        let can_seek_flag = controls
            .as_ref()
            .and_then(|c| c.IsPlaybackPositionEnabled().ok())
            .unwrap_or(false);

        let timeline = session.GetTimelineProperties().ok();
        let duration_ms = timeline
            .as_ref()
            .and_then(|t| t.EndTime().ok())
            .and_then(|d| {
                if d.Duration > 0 {
                    Some((d.Duration as u64) / 10_000)
                } else {
                    None
                }
            });
        let position_ms = timeline
            .as_ref()
            .and_then(|t| t.Position().ok())
            .and_then(|p| {
                if p.Duration >= 0 {
                    Some((p.Duration as u64) / 10_000)
                } else {
                    None
                }
            });

        Some(ShellMediaPlayer {
            id,
            player_name,
            title,
            artist,
            album,
            art_data_url,
            status: status.to_owned(),
            position_ms,
            duration_ms,
            can_go_next,
            can_go_previous,
            can_play_pause,
            can_seek: can_seek_flag && duration_ms.is_some(),
        })
    }

    pub fn read_media_state() -> ShellMediaSnapshot {
        let Ok(manager) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
            .and_then(|op| op.get())
        else {
            return ShellMediaSnapshot {
                supported: true,
                active_player: None,
                players: Vec::new(),
            };
        };
        let mut players = Vec::new();
        if let Ok(sessions) = manager.GetSessions() {
            let count = sessions.Size().unwrap_or(0);
            for idx in 0..count {
                if let Ok(session) = sessions.GetAt(idx) {
                    if let Some(player) = read_session(&session) {
                        players.push(player);
                    }
                }
            }
        }
        players.sort_by_key(|p| match p.status.as_str() {
            "playing" => 0,
            "paused" => 1,
            _ => 2,
        });
        let active_player = select_active_player(&players);
        ShellMediaSnapshot {
            supported: true,
            active_player,
            players,
        }
    }

    pub fn execute_command(
        player_id: Option<&str>,
        action: &str,
        position_ms: Option<u64>,
    ) -> Result<(), String> {
        let manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
            .and_then(|op| op.get())
            .map_err(|e| format!("SMTC indisponível: {e}"))?;

        let target = if let Some(wanted) = player_id.map(str::trim).filter(|s| !s.is_empty()) {
            let sessions = manager
                .GetSessions()
                .map_err(|e| format!("Falha ao listar sessões SMTC: {e}"))?;
            let count = sessions.Size().unwrap_or(0);
            let mut found = None;
            for idx in 0..count {
                if let Ok(session) = sessions.GetAt(idx) {
                    if session
                        .SourceAppUserModelId()
                        .map(|s| s.to_string_lossy() == wanted)
                        .unwrap_or(false)
                    {
                        found = Some(session);
                        break;
                    }
                }
            }
            found
        } else {
            manager.GetCurrentSession().ok()
        };

        let session = target.ok_or_else(|| "Nenhum player de mídia ativo.".to_owned())?;
        match action {
            "play_pause" => session
                .TryTogglePlayPauseAsync()
                .and_then(|op| op.get())
                .map(|_| ())
                .map_err(|e| format!("Falha ao alternar reprodução: {e}")),
            "next" => session
                .TrySkipNextAsync()
                .and_then(|op| op.get())
                .map(|_| ())
                .map_err(|e| format!("Falha ao avançar faixa: {e}")),
            "previous" => session
                .TrySkipPreviousAsync()
                .and_then(|op| op.get())
                .map(|_| ())
                .map_err(|e| format!("Falha ao voltar faixa: {e}")),
            "seek" => {
                let target_ms =
                    position_ms.ok_or_else(|| "Posição de busca não informada.".to_owned())?;
                let ticks = i64::try_from(target_ms.saturating_mul(10_000))
                    .map_err(|_| "Posição fora do limite.".to_owned())?;
                session
                    .TryChangePlaybackPositionAsync(ticks)
                    .and_then(|op| op.get())
                    .map(|_| ())
                    .map_err(|e| format!("Falha ao ajustar posição da faixa: {e}"))
            }
            _ => Err(format!("Ação de mídia desconhecida: {action}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_player(id: &str, status: &str, title: &str) -> ShellMediaPlayer {
        ShellMediaPlayer {
            id: id.to_owned(),
            player_name: "Spotify".to_owned(),
            title: title.to_owned(),
            artist: Some("Artista".to_owned()),
            album: None,
            art_data_url: None,
            status: status.to_owned(),
            position_ms: Some(30_000),
            duration_ms: Some(180_000),
            can_go_next: true,
            can_go_previous: true,
            can_play_pause: true,
            can_seek: true,
        }
    }

    #[test]
    fn select_active_prioritizes_playing_over_paused() {
        let players = vec![
            sample_player("p1", "paused", "Pausada"),
            sample_player("p2", "playing", "Tocando"),
        ];
        let active = select_active_player(&players).expect("deve selecionar player");
        assert_eq!(active.id, "p2");
    }

    #[test]
    fn summary_is_none_when_paused() {
        let paused = sample_player("p1", "paused", "Pausada");
        assert!(ShellMediaSummary::from_playing(&paused).is_none());
        let playing = sample_player("p2", "playing", "Tocando");
        assert!(ShellMediaSummary::from_playing(&playing).is_some());
        let active = ShellMediaSummary::from_active(&paused).expect("pausado vira resumo da Dock");
        assert!(!active.is_playing);
    }

    #[test]
    fn decode_file_url_handles_percent_encoding() {
        assert_eq!(
            decode_file_url("file:///home/user/Capa%20Album/art%201.png").as_deref(),
            Some("/home/user/Capa Album/art 1.png")
        );
        assert!(decode_file_url("https://example.com/a.jpg").is_none());
    }

    #[test]
    fn detect_image_mime_recognizes_common_formats() {
        assert_eq!(
            detect_image_mime(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0]),
            Some("image/png")
        );
        assert_eq!(
            detect_image_mime(&[0xFF, 0xD8, 0xFF, 0xE0, 0, 0, 0, 0, 0, 0, 0, 0]),
            Some("image/jpeg")
        );
        assert_eq!(detect_image_mime(b"RIFF1234WEBP"), Some("image/webp"));
        assert_eq!(detect_image_mime(b"not an image!!"), None);
    }

    #[test]
    fn truncate_chars_preserves_utf8_boundaries() {
        assert_eq!(truncate_chars("Música Brasileira", 8), "Música …");
        assert_eq!(truncate_chars("Curto", 10), "Curto");
    }
}
