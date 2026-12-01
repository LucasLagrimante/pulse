//! Host StatusNotifierItem (bandeja do sistema) para a Barra Superior no Linux.
//!
//! O Plasma já roda o `StatusNotifierWatcher`; o Pulse não o substitui: registra-se
//! como mais um *host* (`RegisterStatusNotifierHost`) e lê `RegisteredStatusNotifierItems`.
//! Para cada item lê `org.kde.StatusNotifierItem` (`GetAll`) e entrega ao frontend um
//! resumo com o ícone como data URL (tema por `IconName`, ou `IconPixmap` ARGB32
//! convertido para PNG). Os apps continuam na bandeja do Plasma.
//!
//! Cliques: esquerdo = `Activate` (ou `ContextMenu` quando o item é só menu),
//! direito = `ContextMenu`, meio = `SecondaryActivate`. O menu é desenhado pelo
//! próprio app (itens que dependem de `dbusmenu` renderizado pelo host não abrem menu).
//!
//! Um único thread mantém uma única conexão D-Bus (sem abrir conexão por tick) e
//! encerra sozinho se o frontend parar de consultar (widget desligado).

use base64::Engine;
use serde::Serialize;
use std::{
    collections::HashMap,
    hash::{Hash, Hasher},
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex, OnceLock,
    },
    time::{Duration, Instant},
};
use zbus::{
    blocking::{connection::Builder, Connection},
    zvariant::{OwnedValue, Value},
};

const WATCHERS: [(&str, &str); 2] = [
    (
        "org.kde.StatusNotifierWatcher",
        "org.kde.StatusNotifierWatcher",
    ),
    (
        "org.freedesktop.StatusNotifierWatcher",
        "org.freedesktop.StatusNotifierWatcher",
    ),
];
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM_IFACE: &str = "org.kde.StatusNotifierItem";
const DEFAULT_ITEM_PATH: &str = "/StatusNotifierItem";
const CALL_TIMEOUT: Duration = Duration::from_millis(1500);
const REFRESH_EVERY: Duration = Duration::from_secs(2);
/// Sem consulta do frontend por este tempo, o thread encerra e solta a conexão.
const IDLE_EXIT: Duration = Duration::from_secs(30);
const MAX_ITEMS: usize = 24;
const ICON_TARGET: i32 = 32;
const MAX_PIXMAP_SIDE: i32 = 256;

// ---------------------------------------------------------------------------
// Lógica pura
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemStatus {
    Passive,
    Active,
    NeedsAttention,
}

impl ItemStatus {
    /// Valor ausente ou desconhecido conta como `Active` (como o Plasma faz).
    pub fn parse(value: &str) -> Self {
        match value {
            "Passive" => Self::Passive,
            "NeedsAttention" => Self::NeedsAttention,
            _ => Self::Active,
        }
    }

    /// `Passive` fica escondido (seção "ocultos" do Plasma).
    pub fn is_visible(self) -> bool {
        self != Self::Passive
    }
}

/// `service/path` registrado no watcher: `(serviço, caminho do objeto)`.
/// Aceita só o nome do serviço (caminho padrão `/StatusNotifierItem`).
pub fn parse_item_address(registered: &str) -> Option<(String, String)> {
    let registered = registered.trim();
    if registered.is_empty() || registered.starts_with('/') {
        return None;
    }
    let (service, path) = match registered.find('/') {
        Some(index) => (&registered[..index], &registered[index..]),
        None => (registered, DEFAULT_ITEM_PATH),
    };
    if service.is_empty() || path.len() < 2 || path.ends_with('/') {
        return None;
    }
    Some((service.to_owned(), path.to_owned()))
}

/// Pixmap escolhido: o menor que cubra `target`; senão o maior disponível.
pub fn best_pixmap(pixmaps: &[(i32, i32, Vec<u8>)], target: i32) -> Option<&(i32, i32, Vec<u8>)> {
    let valid = |p: &&(i32, i32, Vec<u8>)| {
        p.0 > 0
            && p.1 > 0
            && p.0 <= MAX_PIXMAP_SIDE
            && p.1 <= MAX_PIXMAP_SIDE
            && p.2.len() == (p.0 as usize) * (p.1 as usize) * 4
    };
    let covering = pixmaps
        .iter()
        .filter(valid)
        .filter(|p| p.0 >= target && p.1 >= target)
        .min_by_key(|p| p.0 * p.1);
    covering.or_else(|| pixmaps.iter().filter(valid).max_by_key(|p| p.0 * p.1))
}

/// ARGB32 (A,R,G,B por pixel, ordem de rede) para RGBA. `None` se o tamanho não bate.
pub fn argb_to_rgba(width: i32, height: i32, data: &[u8]) -> Option<Vec<u8>> {
    if width <= 0 || height <= 0 {
        return None;
    }
    let expected = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    if data.len() != expected {
        return None;
    }
    let mut out = Vec::with_capacity(expected);
    for i in (0..expected).step_by(4) {
        out.extend_from_slice(&[data[i + 1], data[i + 2], data[i + 3], data[i]]);
    }
    Some(out)
}

pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(rgba).ok()?;
    }
    Some(out)
}

pub fn pixmap_data_url(pixmaps: &[(i32, i32, Vec<u8>)]) -> Option<String> {
    let (w, h, data) = best_pixmap(pixmaps, ICON_TARGET)?;
    let rgba = argb_to_rgba(*w, *h, data)?;
    let png = encode_png(*w as u32, *h as u32, &rgba)?;
    Some(format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(png)
    ))
}

/// Resumo de um item entregue ao frontend.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TrayItem {
    /// `service/path` como registrado no watcher (identifica o item nos cliques).
    pub key: String,
    pub title: String,
    pub icon: Option<String>,
    pub needs_attention: bool,
    pub is_menu: bool,
}

/// Ordem estável: precisa de atenção primeiro, depois título e chave.
pub fn sort_items(items: &mut [TrayItem]) {
    items.sort_by(|a, b| {
        b.needs_attention
            .cmp(&a.needs_attention)
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
            .then_with(|| a.key.cmp(&b.key))
    });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayClick {
    Primary,
    Secondary,
    Middle,
}

impl TrayClick {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "primary" => Some(Self::Primary),
            "secondary" => Some(Self::Secondary),
            "middle" => Some(Self::Middle),
            _ => None,
        }
    }
}

/// Método D-Bus do item acionado por cada clique.
pub fn click_method(click: TrayClick, is_menu: bool) -> &'static str {
    match click {
        TrayClick::Primary if is_menu => "ContextMenu",
        TrayClick::Primary => "Activate",
        TrayClick::Secondary => "ContextMenu",
        TrayClick::Middle => "SecondaryActivate",
    }
}

/// Item de menu `com.canonical.dbusmenu` já convertido para o Pulse desenhar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuEntry {
    pub id: i32,
    pub label: String,
    pub enabled: bool,
    pub separator: bool,
    /// `Some(marcado)` para itens checkmark/radio.
    pub check: Option<bool>,
    pub children: Vec<MenuEntry>,
}

/// Remove o prefixo de mnemônico do dbusmenu (`_Abrir` → `Abrir`, `__` → `_`).
pub fn clean_menu_label(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '_' {
            if chars.peek() == Some(&'_') {
                out.push('_');
                chars.next();
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn unwrap_value(mut v: Value<'_>) -> Value<'_> {
    while let Value::Value(inner) = v {
        v = *inner;
    }
    v
}

/// Nó `(ia{sv}av)` do `GetLayout`; os filhos chegam como `av`.
#[derive(Debug, serde::Deserialize, zbus::zvariant::Type, Value, OwnedValue)]
struct LayoutNode {
    id: i32,
    props: HashMap<String, OwnedValue>,
    children: Vec<OwnedValue>,
}

fn parse_menu_node(node: LayoutNode, depth: usize) -> Option<MenuEntry> {
    let text = |key: &str| match node.props.get(key).map(|v| &**v) {
        Some(Value::Str(s)) => Some(s.to_string()),
        _ => None,
    };
    let flag = |key: &str, default: bool| match node.props.get(key).map(|v| &**v) {
        Some(Value::Bool(b)) => *b,
        _ => default,
    };
    // Nó oculto pelo app: o pai o descarta.
    if !flag("visible", true) {
        return None;
    }
    let mut children = Vec::new();
    if depth < 4 {
        for child in &node.children {
            let Ok(value) = child.try_clone() else {
                continue;
            };
            if let Ok(child_node) = LayoutNode::try_from(unwrap_value(Value::from(value))) {
                if let Some(entry) = parse_menu_node(child_node, depth + 1) {
                    children.push(entry);
                }
            }
        }
    }
    let check = match text("toggle-type").as_deref() {
        Some("checkmark") | Some("radio") => Some(matches!(
            node.props.get("toggle-state").map(|v| &**v),
            Some(Value::I32(1))
        )),
        _ => None,
    };
    Some(MenuEntry {
        id: node.id,
        label: clean_menu_label(&text("label").unwrap_or_default()),
        enabled: flag("enabled", true),
        separator: text("type").as_deref() == Some("separator"),
        check,
        children,
    })
}

/// Lê o `Menu` (caminho dbusmenu) do item, se existir.
fn menu_path_of(conn: &Connection, service: &str, path: &str) -> Option<String> {
    let reply = conn
        .call_method(
            Some(service),
            path,
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &(ITEM_IFACE, "Menu"),
        )
        .ok()?;
    let value: OwnedValue = reply.body().deserialize().ok()?;
    let value = unwrap_value(Value::from(value));
    let menu = match value {
        Value::ObjectPath(p) => p.to_string(),
        Value::Str(s) => s.to_string(),
        _ => return None,
    };
    (menu.len() > 1).then_some(menu)
}

/// Busca o menu do item: `(caminho dbusmenu, entradas de primeiro nível)`.
pub fn fetch_menu(key: &str) -> Result<Option<(String, Vec<MenuEntry>)>, String> {
    touch();
    let (service, path) =
        parse_item_address(key).ok_or_else(|| "Endereço de item inválido.".to_owned())?;
    let conn = connect()?;
    let Some(menu_path) = menu_path_of(&conn, &service, &path) else {
        return Ok(None);
    };
    // Dá chance ao app de preencher o menu antes da leitura (ignora falha).
    let _ = conn.call_method(
        Some(service.as_str()),
        menu_path.as_str(),
        Some("com.canonical.dbusmenu"),
        "AboutToShow",
        &(0i32,),
    );
    let reply = conn
        .call_method(
            Some(service.as_str()),
            menu_path.as_str(),
            Some("com.canonical.dbusmenu"),
            "GetLayout",
            &(0i32, -1i32, Vec::<String>::new()),
        )
        .map_err(|e| format!("GetLayout: {e}"))?;
    let (_revision, layout): (u32, LayoutNode) = reply
        .body()
        .deserialize()
        .map_err(|e| format!("GetLayout (resposta): {e}"))?;
    let root = parse_menu_node(layout, 0)
        .ok_or_else(|| "Menu do item em formato inesperado.".to_owned())?;
    let entries: Vec<MenuEntry> = root
        .children
        .into_iter()
        .filter(|e| e.separator || !e.label.is_empty() || !e.children.is_empty())
        .collect();
    Ok((!entries.is_empty()).then_some((menu_path, entries)))
}

/// Avisa o app que o usuário escolheu o item `id` do menu.
pub fn menu_event(key: &str, menu_path: &str, id: i32) -> Result<(), String> {
    let (service, _) =
        parse_item_address(key).ok_or_else(|| "Endereço de item inválido.".to_owned())?;
    let conn = connect()?;
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| (d.as_millis() & 0xFFFF_FFFF) as u32)
        .unwrap_or(0);
    conn.call_method(
        Some(service.as_str()),
        menu_path,
        Some("com.canonical.dbusmenu"),
        "Event",
        &(id, "clicked", Value::from(0i32), timestamp),
    )
    .map(|_| ())
    .map_err(|e| format!("Event: {e}"))
}

// ---------------------------------------------------------------------------
// Runtime (D-Bus)
// ---------------------------------------------------------------------------

#[derive(Default)]
struct TrayState {
    items: Vec<TrayItem>,
    last_error: Option<String>,
}

fn state() -> &'static Mutex<TrayState> {
    static STATE: OnceLock<Mutex<TrayState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(TrayState::default()))
}

static RUNNING: AtomicBool = AtomicBool::new(false);

fn last_request() -> &'static Mutex<Instant> {
    static LAST: OnceLock<Mutex<Instant>> = OnceLock::new();
    LAST.get_or_init(|| Mutex::new(Instant::now()))
}

fn touch() {
    if let Ok(mut last) = last_request().lock() {
        *last = Instant::now();
    }
}

fn idle_for() -> Duration {
    last_request()
        .lock()
        .map(|last| last.elapsed())
        .unwrap_or_default()
}

fn set_error(message: Option<String>) {
    if let Ok(mut s) = state().lock() {
        s.last_error = message;
    }
}

/// Itens atuais (do cache). Inicia o thread do host na primeira chamada.
pub fn snapshot() -> (Vec<TrayItem>, Option<String>) {
    touch();
    ensure_started();
    state()
        .lock()
        .map(|s| (s.items.clone(), s.last_error.clone()))
        .unwrap_or_default()
}

fn ensure_started() {
    if RUNNING
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("pulse-tray-host".to_owned())
        .spawn(|| {
            host_loop();
            RUNNING.store(false, Ordering::SeqCst);
        });
    if spawned.is_err() {
        RUNNING.store(false, Ordering::SeqCst);
    }
}

fn connect() -> Result<Connection, String> {
    Builder::session()
        .and_then(|b| b.method_timeout(CALL_TIMEOUT).build())
        .map_err(|e| format!("Sem barramento D-Bus de sessão: {e}"))
}

/// Registra o Pulse como host e devolve o watcher que respondeu.
fn register_host(conn: &Connection) -> Result<(&'static str, &'static str), String> {
    let host_name = format!("org.kde.StatusNotifierHost-{}", std::process::id());
    // O nome só identifica o host; falhar em obtê-lo não impede de ler os itens.
    let _ = conn.request_name(host_name.as_str());
    let mut last = "Nenhum StatusNotifierWatcher no barramento.".to_owned();
    for (dest, iface) in WATCHERS {
        match conn.call_method(
            Some(dest),
            WATCHER_PATH,
            Some(iface),
            "RegisterStatusNotifierHost",
            &host_name.as_str(),
        ) {
            Ok(_) => return Ok((dest, iface)),
            Err(e) => last = format!("{dest}: {e}"),
        }
    }
    Err(last)
}

fn registered_items(conn: &Connection, watcher: (&str, &str)) -> Result<Vec<String>, String> {
    let reply = conn
        .call_method(
            Some(watcher.0),
            WATCHER_PATH,
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &(watcher.1, "RegisteredStatusNotifierItems"),
        )
        .map_err(|e| e.to_string())?;
    let value: OwnedValue = reply.body().deserialize().map_err(|e| e.to_string())?;
    Vec::<String>::try_from(value).map_err(|e| e.to_string())
}

fn prop_string(props: &HashMap<String, OwnedValue>, name: &str) -> String {
    props
        .get(name)
        .and_then(|v| v.try_clone().ok())
        .and_then(|v| String::try_from(v).ok())
        .unwrap_or_default()
}

fn prop_bool(props: &HashMap<String, OwnedValue>, name: &str) -> bool {
    props
        .get(name)
        .and_then(|v| v.try_clone().ok())
        .and_then(|v| bool::try_from(v).ok())
        .unwrap_or(false)
}

type Pixmaps = Vec<(i32, i32, Vec<u8>)>;

fn prop_pixmaps(props: &HashMap<String, OwnedValue>, name: &str) -> Pixmaps {
    props
        .get(name)
        .and_then(|v| v.try_clone().ok())
        .and_then(|v| Pixmaps::try_from(v).ok())
        .unwrap_or_default()
}

fn hash_of(parts: &[&dyn Fn(&mut std::collections::hash_map::DefaultHasher)]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for part in parts {
        part(&mut hasher);
    }
    hasher.finish()
}

/// Ícone do tema (`IconName`, com `IconThemePath` do próprio app), senão o pixmap.
fn resolve_icon(name: &str, theme_path: &str, pixmaps: &Pixmaps) -> Option<String> {
    let from_name = (!name.is_empty())
        .then(|| {
            if !theme_path.is_empty() {
                let base = Path::new(theme_path);
                let local = ["png", "svg"]
                    .iter()
                    .map(|ext| base.join(format!("{name}.{ext}")))
                    .find(|p| p.is_file())
                    .or_else(|| {
                        super::linux_apps::find_in_theme_contexts(
                            base,
                            name,
                            &["status", "panel", "apps"],
                        )
                    });
                if let Some(url) = local.and_then(|p| super::linux_apps::icon_data_url(&p)) {
                    return Some(url);
                }
            }
            super::linux_apps::tray_icon_for(name)
        })
        .flatten();
    from_name.or_else(|| pixmap_data_url(pixmaps))
}

/// PID do dono do nome no barramento (para não listar o ícone do próprio Pulse).
fn owner_pid(conn: &Connection, service: &str) -> Option<u32> {
    let reply = conn
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "GetConnectionUnixProcessID",
            &service,
        )
        .ok()?;
    reply.body().deserialize::<u32>().ok()
}

fn read_item(
    conn: &Connection,
    registered: &str,
    own_pid: u32,
    cache: &mut HashMap<String, (u64, Option<String>)>,
) -> Option<TrayItem> {
    let (service, path) = parse_item_address(registered)?;
    if owner_pid(conn, &service) == Some(own_pid) {
        return None;
    }
    let reply = conn
        .call_method(
            Some(service.as_str()),
            path.as_str(),
            Some("org.freedesktop.DBus.Properties"),
            "GetAll",
            &ITEM_IFACE,
        )
        .ok()?;
    let props: HashMap<String, OwnedValue> = reply.body().deserialize().ok()?;
    let status = ItemStatus::parse(&prop_string(&props, "Status"));
    if !status.is_visible() {
        return None;
    }
    let attention = status == ItemStatus::NeedsAttention;
    let (name_key, pix_key) = if attention {
        ("AttentionIconName", "AttentionIconPixmap")
    } else {
        ("IconName", "IconPixmap")
    };
    let mut icon_name = prop_string(&props, name_key);
    let mut pixmaps = prop_pixmaps(&props, pix_key);
    if attention && icon_name.is_empty() && pixmaps.is_empty() {
        icon_name = prop_string(&props, "IconName");
        pixmaps = prop_pixmaps(&props, "IconPixmap");
    }
    let theme_path = prop_string(&props, "IconThemePath");
    let signature = hash_of(&[&|h| icon_name.hash(h), &|h| theme_path.hash(h), &|h| {
        for (w, hh, data) in &pixmaps {
            w.hash(h);
            hh.hash(h);
            data.hash(h);
        }
    }]);
    let icon = match cache.get(registered) {
        Some((cached, icon)) if *cached == signature => icon.clone(),
        _ => {
            let icon = resolve_icon(&icon_name, &theme_path, &pixmaps);
            cache.insert(registered.to_owned(), (signature, icon.clone()));
            icon
        }
    };
    let title = {
        let title = prop_string(&props, "Title");
        if title.is_empty() {
            let id = prop_string(&props, "Id");
            if id.is_empty() {
                service
            } else {
                id
            }
        } else {
            title
        }
    };
    Some(TrayItem {
        key: registered.to_owned(),
        title,
        icon,
        needs_attention: attention,
        is_menu: prop_bool(&props, "ItemIsMenu"),
    })
}

fn host_loop() {
    let pid = std::process::id();
    let mut cache: HashMap<String, (u64, Option<String>)> = HashMap::new();
    let mut connection: Option<(Connection, (&'static str, &'static str))> = None;
    while idle_for() < IDLE_EXIT {
        if connection.is_none() {
            match connect().and_then(|c| register_host(&c).map(|w| (c, w))) {
                Ok(pair) => {
                    set_error(None);
                    connection = Some(pair);
                }
                Err(e) => {
                    set_error(Some(e));
                    std::thread::sleep(Duration::from_secs(5));
                    continue;
                }
            }
        }
        if let Some((conn, watcher)) = &connection {
            match registered_items(conn, *watcher) {
                Ok(registered) => {
                    let mut items: Vec<TrayItem> = registered
                        .iter()
                        .take(MAX_ITEMS)
                        .filter_map(|r| read_item(conn, r, pid, &mut cache))
                        .collect();
                    sort_items(&mut items);
                    cache.retain(|key, _| items.iter().any(|i| &i.key == key));
                    if let Ok(mut s) = state().lock() {
                        s.items = items;
                        s.last_error = None;
                    }
                }
                Err(e) => {
                    // Watcher caiu ou reiniciou: reconecta e registra de novo.
                    set_error(Some(format!("StatusNotifierWatcher indisponível: {e}")));
                    connection = None;
                }
            }
        }
        std::thread::sleep(REFRESH_EVERY);
    }
    if let Ok(mut s) = state().lock() {
        s.items.clear();
    }
}

/// Envia o clique ao item. `x`/`y` em px físicos da tela (âncora do menu do app).
pub fn click_item(key: &str, click: TrayClick, x: i32, y: i32) -> Result<(), String> {
    touch();
    let item = state()
        .lock()
        .map_err(|_| "Estado da bandeja indisponível.".to_owned())?
        .items
        .iter()
        .find(|i| i.key == key)
        .cloned()
        .ok_or_else(|| "Item da bandeja não encontrado (pode ter fechado).".to_owned())?;
    let (service, path) =
        parse_item_address(&item.key).ok_or_else(|| "Endereço de item inválido.".to_owned())?;
    let conn = connect()?;
    let method = click_method(click, item.is_menu);
    conn.call_method(
        Some(service.as_str()),
        path.as_str(),
        Some(ITEM_IFACE),
        method,
        &(x, y),
    )
    .map(|_| ())
    .map_err(|e| format!("{method}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(key: &str, title: &str, attention: bool) -> TrayItem {
        TrayItem {
            key: key.to_owned(),
            title: title.to_owned(),
            icon: None,
            needs_attention: attention,
            is_menu: false,
        }
    }

    #[test]
    fn argb_is_reordered_to_rgba() {
        let rgba = argb_to_rgba(2, 1, &[0xFF, 1, 2, 3, 0x80, 10, 20, 30]).expect("rgba");
        assert_eq!(rgba, vec![1, 2, 3, 0xFF, 10, 20, 30, 0x80]);
    }

    #[test]
    fn argb_rejects_wrong_sizes() {
        assert!(argb_to_rgba(2, 2, &[0; 15]).is_none());
        assert!(argb_to_rgba(0, 2, &[]).is_none());
        assert!(argb_to_rgba(-1, 1, &[0; 4]).is_none());
    }

    #[test]
    fn png_round_trips_pixels() {
        let data = [0xFF, 200, 100, 50, 0x00, 0, 0, 0];
        let url = pixmap_data_url(&[(2, 1, data.to_vec())]).expect("url");
        let b64 = url.strip_prefix("data:image/png;base64,").expect("prefix");
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .expect("base64");
        let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        let mut reader = decoder.read_info().expect("png");
        let mut buf = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut buf).expect("frame");
        assert_eq!((info.width, info.height), (2, 1));
        assert_eq!(
            &buf[..info.buffer_size()],
            &[200, 100, 50, 0xFF, 0, 0, 0, 0]
        );
    }

    #[test]
    fn best_pixmap_prefers_smallest_covering_then_largest() {
        let px = |s: i32| (s, s, vec![0u8; (s * s * 4) as usize]);
        let list = vec![px(16), px(64), px(32), px(48)];
        assert_eq!(best_pixmap(&list, 32).map(|p| p.0), Some(32));
        assert_eq!(best_pixmap(&list, 40).map(|p| p.0), Some(48));
        assert_eq!(best_pixmap(&list, 128).map(|p| p.0), Some(64));
        // Pixmap com dados truncados é descartado.
        let broken = vec![(32, 32, vec![0u8; 10]), px(16)];
        assert_eq!(best_pixmap(&broken, 16).map(|p| p.0), Some(16));
        assert!(best_pixmap(&[(0, 0, vec![])], 16).is_none());
        assert!(best_pixmap(&[], 16).is_none());
    }

    #[test]
    fn status_filters_passive_and_defaults_to_active() {
        assert!(!ItemStatus::parse("Passive").is_visible());
        assert!(ItemStatus::parse("Active").is_visible());
        assert!(ItemStatus::parse("NeedsAttention").is_visible());
        assert_eq!(ItemStatus::parse(""), ItemStatus::Active);
        assert_eq!(ItemStatus::parse("???"), ItemStatus::Active);
    }

    #[test]
    fn item_addresses_split_service_and_path() {
        assert_eq!(
            parse_item_address("org.kde.StatusNotifierItem-12-1/StatusNotifierItem"),
            Some((
                "org.kde.StatusNotifierItem-12-1".to_owned(),
                "/StatusNotifierItem".to_owned()
            ))
        );
        assert_eq!(
            parse_item_address(":1.55/org/ayatana/NotificationItem/x"),
            Some((
                ":1.55".to_owned(),
                "/org/ayatana/NotificationItem/x".to_owned()
            ))
        );
        assert_eq!(
            parse_item_address(":1.9"),
            Some((":1.9".to_owned(), "/StatusNotifierItem".to_owned()))
        );
        assert_eq!(parse_item_address(""), None);
        assert_eq!(parse_item_address("/so/caminho"), None);
        assert_eq!(parse_item_address("svc/"), None);
    }

    #[test]
    fn items_sort_attention_first_then_title() {
        let mut items = vec![
            item("c", "zeta", false),
            item("b", "Alpha", false),
            item("a", "alpha", false),
            item("d", "Mid", true),
        ];
        sort_items(&mut items);
        let keys: Vec<_> = items.iter().map(|i| i.key.as_str()).collect();
        assert_eq!(keys, ["d", "a", "b", "c"]);
    }

    #[test]
    fn clicks_map_to_item_methods() {
        assert_eq!(click_method(TrayClick::Primary, false), "Activate");
        assert_eq!(click_method(TrayClick::Primary, true), "ContextMenu");
        assert_eq!(click_method(TrayClick::Secondary, false), "ContextMenu");
        assert_eq!(click_method(TrayClick::Middle, true), "SecondaryActivate");
        assert_eq!(TrayClick::parse("secondary"), Some(TrayClick::Secondary));
        assert_eq!(TrayClick::parse("x"), None);
    }

    #[test]
    fn menu_labels_drop_mnemonics() {
        assert_eq!(clean_menu_label("_Abrir"), "Abrir");
        assert_eq!(clean_menu_label("Sair__agora"), "Sair_agora");
        assert_eq!(clean_menu_label("Plain"), "Plain");
    }

    #[test]
    #[ignore = "precisa de um item SNI real; PULSE_TRAY_KEY=:1.x/path"]
    fn live_menu_fetch() {
        let key = std::env::var("PULSE_TRAY_KEY").expect("PULSE_TRAY_KEY");
        let menu = fetch_menu(&key).expect("fetch");
        eprintln!("{menu:#?}");
        assert!(menu.is_some());
    }
}
