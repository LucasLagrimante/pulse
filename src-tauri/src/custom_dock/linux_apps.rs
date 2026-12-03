//! Aplicativos e ícones da Dock no Linux: leitura de `.desktop` (Freedesktop
//! Desktop Entry), casamento janela → aplicativo e resolução de ícones nos
//! temas (`hicolor`, Papirus, Breeze…), `/usr/share/pixmaps` e `~/.local/share`.
//!
//! Tudo aqui é independente do servidor gráfico: a parte pura (parser, casamento,
//! busca de ícone em raízes informadas) é testada com diretórios temporários.

use base64::Engine;
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

/// Entrada `.desktop` de um aplicativo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopEntry {
    /// Caminho do arquivo: é o identificador gravado em `dock_pinned_apps`.
    pub path: String,
    /// Nome do arquivo sem `.desktop` (ex.: `org.kde.dolphin`).
    pub id: String,
    pub name: String,
    /// `Exec` bruto, com os códigos `%f`, `%U`… ainda presentes.
    pub exec: String,
    pub icon: Option<String>,
    pub startup_wm_class: Option<String>,
    pub no_display: bool,
    pub terminal: bool,
    /// Ações nativas do app (`Actions=` + `[Desktop Action x]`), na ordem declarada.
    pub actions: Vec<DesktopAction>,
}

/// Ação extra declarada pelo próprio aplicativo (ex.: "Nova janela anônima").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopAction {
    pub id: String,
    pub name: String,
    pub exec: String,
}

/// Seção `[Desktop Action x]` em leitura.
#[derive(Default)]
struct RawAction {
    name: Option<String>,
    localized_name: Option<String>,
    exec: Option<String>,
}

/// Interpreta o conteúdo de um `.desktop`. Só aceita `Type=Application` e
/// ignora entradas `Hidden`. `NoDisplay` é mantido (marcado) porque apps assim
/// ainda abrem janelas que a Dock precisa casar.
pub fn parse_desktop_file(path: &str, content: &str) -> Option<DesktopEntry> {
    let mut in_main = false;
    let mut name: Option<String> = None;
    let mut localized_name: Option<String> = None;
    let mut exec: Option<String> = None;
    let mut icon: Option<String> = None;
    let mut wm_class: Option<String> = None;
    let mut entry_type: Option<String> = None;
    let mut hidden = false;
    let mut no_display = false;
    let mut terminal = false;
    let mut declared_actions: Vec<String> = Vec::new();
    let mut raw_actions: HashMap<String, RawAction> = HashMap::new();
    let mut current_action: Option<String> = None;

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_main = trimmed == "[Desktop Entry]";
            current_action = trimmed
                .strip_prefix("[Desktop Action ")
                .and_then(|rest| rest.strip_suffix(']'))
                .map(|id| id.trim().to_owned())
                .filter(|id| !id.is_empty());
            continue;
        }
        let Some((key, value)) = trimmed.split_once('=') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        if let Some(id) = &current_action {
            let action = raw_actions.entry(id.clone()).or_default();
            match key {
                "Name" if action.name.is_none() => action.name = Some(value.to_owned()),
                "Name[pt_BR]" | "Name[pt]" if action.localized_name.is_none() => {
                    action.localized_name = Some(value.to_owned())
                }
                "Exec" if action.exec.is_none() => action.exec = Some(value.to_owned()),
                _ => {}
            }
            continue;
        }
        if !in_main {
            continue;
        }
        match key {
            "Actions" => {
                declared_actions = value
                    .split(';')
                    .map(str::trim)
                    .filter(|id| !id.is_empty())
                    .map(str::to_owned)
                    .collect()
            }
            "Type" => entry_type = Some(value.to_owned()),
            "Name" if name.is_none() => name = Some(value.to_owned()),
            "Name[pt_BR]" | "Name[pt]" if localized_name.is_none() => {
                localized_name = Some(value.to_owned())
            }
            "Exec" if exec.is_none() => exec = Some(value.to_owned()),
            "Icon" if icon.is_none() && !value.is_empty() => icon = Some(value.to_owned()),
            "StartupWMClass" if wm_class.is_none() && !value.is_empty() => {
                wm_class = Some(value.to_owned())
            }
            "Hidden" => hidden = value.eq_ignore_ascii_case("true"),
            "NoDisplay" => no_display = value.eq_ignore_ascii_case("true"),
            "Terminal" => terminal = value.eq_ignore_ascii_case("true"),
            _ => {}
        }
    }

    if hidden || entry_type.as_deref() != Some("Application") {
        return None;
    }
    let name = localized_name.or(name).filter(|n| !n.is_empty())?;
    let exec = exec.filter(|e| !e.trim().is_empty())?;
    let id = Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_owned();
    // Só ações listadas em `Actions=` valem (a especificação ignora seções órfãs).
    let mut actions: Vec<DesktopAction> = Vec::new();
    for id in declared_actions {
        if actions.iter().any(|a| a.id == id) {
            continue;
        }
        let Some(raw) = raw_actions.remove(&id) else {
            continue;
        };
        let name = raw.localized_name.or(raw.name).filter(|n| !n.is_empty());
        let exec = raw.exec.filter(|e| !e.trim().is_empty());
        if let (Some(name), Some(exec)) = (name, exec) {
            actions.push(DesktopAction { id, name, exec });
        }
    }
    Some(DesktopEntry {
        path: path.to_owned(),
        id,
        name,
        exec,
        icon,
        startup_wm_class: wm_class,
        no_display,
        terminal,
        actions,
    })
}

/// Separa o `Exec` em argumentos (aspas simples/duplas e `\` como na
/// especificação) e remove os códigos de campo (`%f`, `%U`…; `%%` vira `%`).
pub fn exec_argv(exec: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut has_token = false;
    let mut quote: Option<char> = None;
    let mut chars = exec.chars().peekable();
    while let Some(ch) = chars.next() {
        match (quote, ch) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') => {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            }
            (Some(_), c) => current.push(c),
            (None, '"' | '\'') => {
                quote = Some(ch);
                has_token = true;
            }
            (None, c) if c.is_whitespace() => {
                if has_token {
                    args.push(std::mem::take(&mut current));
                    has_token = false;
                }
            }
            (None, c) => {
                current.push(c);
                has_token = true;
            }
        }
    }
    if has_token {
        args.push(current);
    }
    args.into_iter()
        .filter_map(|arg| strip_field_codes(&arg))
        .collect()
}

/// Remove `%x` de um argumento; `None` se sobrar vazio (argumento era só o código).
fn strip_field_codes(arg: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = arg.chars();
    let mut had_code = false;
    while let Some(ch) = chars.next() {
        if ch != '%' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('%') => out.push('%'),
            Some(_) => had_code = true,
            None => out.push('%'),
        }
    }
    if out.is_empty() && had_code {
        None
    } else {
        Some(out)
    }
}

fn normalize(value: &str) -> String {
    value.trim().to_lowercase()
}

fn exec_basename(exec: &str) -> Option<String> {
    let argv = exec_argv(exec);
    // `env VAR=x prog` e `flatpak run app.id`: o primeiro argumento útil é o programa.
    let mut iter = argv.iter();
    let mut first = iter.next()?;
    if Path::new(first)
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n == "env")
    {
        first = iter.find(|a| !a.contains('='))?;
    }
    if Path::new(first)
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n == "flatpak")
    {
        if let Some(app_id) = argv
            .iter()
            .skip_while(|a| *a != "run")
            .skip(1)
            .find(|a| !a.starts_with('-'))
        {
            return Some(normalize(app_id));
        }
    }
    Path::new(first)
        .file_name()
        .and_then(|n| n.to_str())
        .map(normalize)
}

/// Casa uma janela (WM_CLASS + executável do PID) com um `.desktop`.
/// Ordem de confiança: `StartupWMClass` → id do arquivo → executável do `Exec`.
pub fn match_entry<'a>(
    entries: &'a [DesktopEntry],
    class_instance: &str,
    class_name: &str,
    exe_name: Option<&str>,
) -> Option<&'a DesktopEntry> {
    let instance = normalize(class_instance);
    let class = normalize(class_name);
    let exe = exe_name.map(normalize);
    let wanted: Vec<&str> = [instance.as_str(), class.as_str()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect();

    let by = |pred: &dyn Fn(&DesktopEntry) -> bool| entries.iter().find(|e| pred(e));

    if let Some(found) = by(&|e| {
        e.startup_wm_class
            .as_deref()
            .is_some_and(|c| wanted.contains(&normalize(c).as_str()))
    }) {
        return Some(found);
    }
    if let Some(found) = by(&|e| wanted.contains(&normalize(&e.id).as_str())) {
        return Some(found);
    }
    // Id reverso-DNS (`org.kde.dolphin`) contra a classe curta (`dolphin`).
    if let Some(found) = by(&|e| {
        let id = normalize(&e.id);
        wanted
            .iter()
            .any(|w| id.rsplit('.').next().is_some_and(|last| last == *w) && id.contains('.'))
    }) {
        return Some(found);
    }
    by(&|e| {
        let Some(base) = exec_basename(&e.exec) else {
            return false;
        };
        wanted.contains(&base.as_str()) || exe.as_deref() == Some(base.as_str())
    })
}

// ---------------------------------------------------------------------------
// Varredura dos .desktop
// ---------------------------------------------------------------------------

/// Pastas `applications` na ordem de precedência do XDG (usuário primeiro).
pub fn application_dirs(
    data_home: Option<&Path>,
    data_dirs: &str,
    home: Option<&Path>,
) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut push = |dir: PathBuf| {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    };
    if let Some(base) = data_home {
        push(base.join("applications"));
    } else if let Some(home) = home {
        push(home.join(".local/share/applications"));
    }
    for dir in data_dirs.split(':').filter(|d| !d.is_empty()) {
        push(Path::new(dir).join("applications"));
    }
    push(PathBuf::from("/usr/local/share/applications"));
    push(PathBuf::from("/usr/share/applications"));
    push(PathBuf::from("/var/lib/flatpak/exports/share/applications"));
    if let Some(home) = home {
        push(home.join(".local/share/flatpak/exports/share/applications"));
    }
    dirs
}

fn env_dirs() -> (Option<PathBuf>, String, Option<PathBuf>) {
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let data_dirs = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
    (data_home, data_dirs, crate::storage::paths::user_home())
}

/// Lê todos os `.desktop` das pastas, sem repetir o mesmo id (a primeira pasta vence).
pub fn scan_dirs(dirs: &[PathBuf]) -> Vec<DesktopEntry> {
    let mut seen = std::collections::HashSet::new();
    let mut entries = Vec::new();
    for dir in dirs {
        let Ok(read) = fs::read_dir(dir) else {
            continue;
        };
        let mut files: Vec<PathBuf> = read
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("desktop"))
            .collect();
        files.sort();
        for path in files {
            let Ok(content) = fs::read_to_string(&path) else {
                continue;
            };
            let path_str = path.to_string_lossy().into_owned();
            let Some(entry) = parse_desktop_file(&path_str, &content) else {
                continue;
            };
            if seen.insert(entry.id.to_lowercase()) {
                entries.push(entry);
            }
        }
    }
    entries
}

const ENTRIES_TTL: Duration = Duration::from_secs(60);

type EntryCache = Mutex<Option<(Instant, Arc<Vec<DesktopEntry>>)>>;

fn entry_cache() -> &'static EntryCache {
    static CACHE: OnceLock<EntryCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

/// Entradas instaladas, com cache de 60s (`force` ignora o cache).
pub fn installed_entries(force: bool) -> Arc<Vec<DesktopEntry>> {
    if let Ok(guard) = entry_cache().lock() {
        if let Some((at, list)) = guard.as_ref() {
            if !force && at.elapsed() < ENTRIES_TTL {
                return Arc::clone(list);
            }
        }
    }
    let (data_home, data_dirs, home) = env_dirs();
    let dirs = application_dirs(data_home.as_deref(), &data_dirs, home.as_deref());
    let list = Arc::new(scan_dirs(&dirs));
    if let Ok(mut guard) = entry_cache().lock() {
        *guard = Some((Instant::now(), Arc::clone(&list)));
    }
    list
}

/// Entrada de um caminho (fixado): usa a lista conhecida e, se faltar, lê o arquivo.
pub fn entry_for_path(known: &[DesktopEntry], path: &str) -> Option<DesktopEntry> {
    let lower = path.to_lowercase();
    if let Some(found) = known.iter().find(|e| e.path.to_lowercase() == lower) {
        return Some(found.clone());
    }
    let content = fs::read_to_string(path).ok()?;
    parse_desktop_file(path, &content)
}

// ---------------------------------------------------------------------------
// Ícones
// ---------------------------------------------------------------------------

const ICON_SIZES: [&str; 12] = [
    "scalable", "128x128", "96x96", "64x64", "48x48", "256x256", "32x32", "512x512", "24x24",
    "22x22", "16x16", "symbolic",
];
const MAX_ICON_BYTES: u64 = 512 * 1024;

fn icon_file_exts() -> [&'static str; 3] {
    ["svg", "png", "xpm"]
}

/// Procura `name` dentro de um tema: tenta os layouts `NxN/apps/`, `apps/N/`
/// e `scalable/apps/`, nas categorias mais comuns.
pub fn find_in_theme(theme_dir: &Path, name: &str) -> Option<PathBuf> {
    find_in_theme_contexts(theme_dir, name, &APP_CONTEXTS)
}

const APP_CONTEXTS: [&str; 3] = ["apps", "applications", "categories"];
/// Ícones de bandeja (StatusNotifierItem) vivem em `status`/`panel`, não em `apps`.
const TRAY_CONTEXTS: [&str; 7] = [
    "status",
    "panel",
    "apps",
    "devices",
    "actions",
    "applications",
    "categories",
];

/// Como [`find_in_theme`], com as categorias de ícone informadas.
pub fn find_in_theme_contexts(theme_dir: &Path, name: &str, contexts: &[&str]) -> Option<PathBuf> {
    for size in ICON_SIZES.iter().filter(|s| **s != "symbolic") {
        let numeric = size.split('x').next().unwrap_or(size);
        for context in contexts.iter().copied() {
            let layouts = [
                theme_dir.join(size).join(context),
                theme_dir.join(context).join(numeric),
            ];
            for dir in layouts {
                for ext in ["svg", "png"] {
                    let candidate = dir.join(format!("{name}.{ext}"));
                    if candidate.is_file() {
                        return Some(candidate);
                    }
                }
            }
        }
    }
    // Layout sem tamanho (`apps/name.svg`) e variante simbólica (`status/symbolic/`).
    for context in contexts.iter().copied() {
        for dir in [
            theme_dir.join(context),
            theme_dir.join(context).join("symbolic"),
            theme_dir.join("symbolic").join(context),
        ] {
            for ext in ["svg", "png"] {
                let candidate = dir.join(format!("{name}.{ext}"));
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

/// Lê `Inherits=` de `index.theme`.
pub fn parse_inherits(index_theme: &str) -> Vec<String> {
    for line in index_theme.lines() {
        if let Some(value) = line.trim().strip_prefix("Inherits=") {
            return value
                .split(',')
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect();
        }
    }
    Vec::new()
}

/// Tema principal + herdados + `hicolor`, sem repetição (até 3 níveis).
pub fn theme_chain(roots: &[PathBuf], primary: &str) -> Vec<String> {
    let mut chain: Vec<String> = Vec::new();
    let mut queue = vec![primary.to_owned()];
    let mut depth = 0;
    while !queue.is_empty() && depth < 3 {
        let mut next = Vec::new();
        for theme in queue {
            if theme.is_empty() || chain.contains(&theme) {
                continue;
            }
            for root in roots {
                if let Ok(index) = fs::read_to_string(root.join(&theme).join("index.theme")) {
                    next.extend(parse_inherits(&index));
                    break;
                }
            }
            chain.push(theme);
        }
        queue = next;
        depth += 1;
    }
    for fallback in ["breeze", "hicolor"] {
        if !chain.iter().any(|t| t == fallback) {
            chain.push(fallback.to_owned());
        }
    }
    chain
}

/// Resolve um nome de ícone (ou caminho absoluto) para um arquivo.
pub fn resolve_icon_file(icon: &str, roots: &[PathBuf], themes: &[String]) -> Option<PathBuf> {
    resolve_icon_file_in(icon, roots, themes, &APP_CONTEXTS)
}

fn resolve_icon_file_in(
    icon: &str,
    roots: &[PathBuf],
    themes: &[String],
    contexts: &[&str],
) -> Option<PathBuf> {
    let icon = icon.trim();
    if icon.is_empty() {
        return None;
    }
    if icon.starts_with('/') {
        let path = PathBuf::from(icon);
        return path.is_file().then_some(path);
    }
    // Nome com extensão (`foo.png`) em tema: tira a extensão conhecida.
    let name = icon_file_exts()
        .iter()
        .find_map(|ext| icon.strip_suffix(&format!(".{ext}")))
        .unwrap_or(icon);
    for theme in themes {
        for root in roots {
            if let Some(found) = find_in_theme_contexts(&root.join(theme), name, contexts) {
                return Some(found);
            }
        }
    }
    for root in roots {
        // `~/.local/share/icons/name.png` e afins (fora de tema).
        for ext in ["svg", "png"] {
            let candidate = root.join(format!("{name}.{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    for dir in pixmap_dirs() {
        for ext in ["svg", "png"] {
            let candidate = dir.join(format!("{name}.{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn pixmap_dirs() -> Vec<PathBuf> {
    vec![
        PathBuf::from("/usr/share/pixmaps"),
        PathBuf::from("/usr/local/share/pixmaps"),
    ]
}

fn icon_roots() -> Vec<PathBuf> {
    let (data_home, data_dirs, home) = env_dirs();
    let mut roots = Vec::new();
    if let Some(home) = &home {
        roots.push(home.join(".icons"));
    }
    match (&data_home, &home) {
        (Some(base), _) => roots.push(base.join("icons")),
        (None, Some(home)) => roots.push(home.join(".local/share/icons")),
        _ => {}
    }
    for dir in data_dirs.split(':').filter(|d| !d.is_empty()) {
        roots.push(Path::new(dir).join("icons"));
    }
    roots.push(PathBuf::from("/usr/local/share/icons"));
    roots.push(PathBuf::from("/usr/share/icons"));
    roots.dedup();
    roots
}

/// Tema configurado no KDE (`~/.config/kdeglobals`, `[Icons] Theme=`).
pub fn parse_kde_icon_theme(kdeglobals: &str) -> Option<String> {
    let mut in_icons = false;
    for line in kdeglobals.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_icons = line == "[Icons]";
            continue;
        }
        if in_icons {
            if let Some(value) = line.strip_prefix("Theme=") {
                let value = value.trim();
                if !value.is_empty() {
                    return Some(value.to_owned());
                }
            }
        }
    }
    None
}

fn current_theme() -> String {
    let config_home = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| crate::storage::paths::user_home().map(|h| h.join(".config")));
    config_home
        .and_then(|dir| fs::read_to_string(dir.join("kdeglobals")).ok())
        .and_then(|content| parse_kde_icon_theme(&content))
        .unwrap_or_else(|| "hicolor".to_owned())
}

/// Monta um data URL de um arquivo de ícone (PNG/SVG). `None` para formatos
/// que o `<img>` não abre (XPM) ou arquivos grandes demais.
pub fn icon_data_url(path: &Path) -> Option<String> {
    let mime = match path
        .extension()
        .and_then(|e| e.to_str())?
        .to_lowercase()
        .as_str()
    {
        "svg" => "image/svg+xml",
        "png" => "image/png",
        _ => return None,
    };
    let meta = fs::metadata(path).ok()?;
    if meta.len() == 0 || meta.len() > MAX_ICON_BYTES {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    Some(format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

fn icon_cache() -> &'static Mutex<HashMap<String, Option<String>>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Option<String>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Ícone como data URL, com cache por identificador. O identificador é o
/// `Icon=` do `.desktop` (nome ou caminho) ou `class:<wm_class>` para janelas
/// sem `.desktop`.
pub fn icon_for(id: &str) -> Option<String> {
    if let Ok(cache) = icon_cache().lock() {
        if let Some(hit) = cache.get(id) {
            return hit.clone();
        }
    }
    let name = id.strip_prefix("class:").unwrap_or(id);
    let roots = icon_roots();
    let themes = theme_chain(&roots, &current_theme());
    let url = resolve_icon_file(name, &roots, &themes).and_then(|p| icon_data_url(&p));
    if let Ok(mut cache) = icon_cache().lock() {
        cache.insert(id.to_owned(), url.clone());
    }
    url
}

/// Ícone de bandeja como data URL (categorias `status`/`panel` primeiro), com cache.
pub fn tray_icon_for(name: &str) -> Option<String> {
    let id = format!("tray:{name}");
    if let Ok(cache) = icon_cache().lock() {
        if let Some(hit) = cache.get(&id) {
            return hit.clone();
        }
    }
    let roots = icon_roots();
    let themes = theme_chain(&roots, &current_theme());
    let url =
        resolve_icon_file_in(name, &roots, &themes, &TRAY_CONTEXTS).and_then(|p| icon_data_url(&p));
    if let Ok(mut cache) = icon_cache().lock() {
        cache.insert(id, url.clone());
    }
    url
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOLPHIN: &str = "[Desktop Entry]\nType=Application\nName=Dolphin\nName[pt_BR]=Dolphin PT\nExec=dolphin %u\nIcon=system-file-manager\nStartupWMClass=dolphin\n[Desktop Action new]\nName=Nova\nExec=x\n";

    fn entry(path: &str, content: &str) -> DesktopEntry {
        parse_desktop_file(path, content).expect("entrada válida")
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "pulse-linux-apps-{tag}-{}-{}",
            std::process::id(),
            Instant::now().elapsed().as_nanos()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("tempdir");
        dir
    }

    #[test]
    fn parses_main_section_and_localized_name() {
        let e = entry("/usr/share/applications/org.kde.dolphin.desktop", DOLPHIN);
        assert_eq!(e.id, "org.kde.dolphin");
        assert_eq!(e.name, "Dolphin PT");
        assert_eq!(e.exec, "dolphin %u");
        assert_eq!(e.icon.as_deref(), Some("system-file-manager"));
        assert_eq!(e.startup_wm_class.as_deref(), Some("dolphin"));
        assert!(!e.no_display);
    }

    #[test]
    fn parses_declared_desktop_actions_in_order() {
        let e = entry(
            "/chrome.desktop",
            "[Desktop Entry]\nType=Application\nName=Chrome\nExec=chrome %U\nActions=new-window;incognito;missing;\n\
             [Desktop Action incognito]\nName=New Incognito Window\nName[pt_BR]=Nova janela anônima\nExec=chrome --incognito\n\
             [Desktop Action new-window]\nName=New Window\nExec=chrome\n\
             [Desktop Action orphan]\nName=Órfã\nExec=x\n",
        );
        assert_eq!(e.exec, "chrome %U");
        assert_eq!(
            e.actions,
            vec![
                DesktopAction {
                    id: "new-window".into(),
                    name: "New Window".into(),
                    exec: "chrome".into(),
                },
                DesktopAction {
                    id: "incognito".into(),
                    name: "Nova janela anônima".into(),
                    exec: "chrome --incognito".into(),
                },
            ]
        );
        // Seção de ação sem `Actions=` não vale e não vaza para a entrada principal.
        let d = entry("/usr/share/applications/org.kde.dolphin.desktop", DOLPHIN);
        assert!(d.actions.is_empty());
        assert_eq!(d.exec, "dolphin %u");
    }

    #[test]
    fn rejects_hidden_and_non_application_entries() {
        assert!(
            parse_desktop_file("/a.desktop", "[Desktop Entry]\nType=Link\nName=X\nExec=x\n")
                .is_none()
        );
        assert!(parse_desktop_file(
            "/a.desktop",
            "[Desktop Entry]\nType=Application\nName=X\nExec=x\nHidden=true\n"
        )
        .is_none());
        assert!(
            parse_desktop_file("/a.desktop", "[Desktop Entry]\nType=Application\nName=X\n")
                .is_none()
        );
        let nd = entry(
            "/a.desktop",
            "[Desktop Entry]\nType=Application\nName=X\nExec=x\nNoDisplay=true\n",
        );
        assert!(nd.no_display);
    }

    #[test]
    fn exec_argv_strips_field_codes_and_handles_quotes() {
        assert_eq!(exec_argv("dolphin %u"), vec!["dolphin"]);
        assert_eq!(
            exec_argv("\"/opt/My App/run\" --flag=\"a b\" %F"),
            vec!["/opt/My App/run", "--flag=a b"]
        );
        assert_eq!(
            exec_argv("env FOO=1 app --x=%f"),
            vec!["env", "FOO=1", "app", "--x="]
        );
        assert_eq!(exec_argv("app 100%% %i"), vec!["app", "100%"]);
        assert!(exec_argv("   ").is_empty());
    }

    #[test]
    fn matches_by_wm_class_then_id_then_exec() {
        let dolphin = entry("/usr/share/applications/org.kde.dolphin.desktop", DOLPHIN);
        let firefox = entry(
            "/usr/share/applications/firefox.desktop",
            "[Desktop Entry]\nType=Application\nName=Firefox\nExec=/usr/lib/firefox/firefox %u\nStartupWMClass=Navigator\n",
        );
        let code = entry(
            "/usr/share/applications/code.desktop",
            "[Desktop Entry]\nType=Application\nName=Code\nExec=/usr/share/code/code --unity-launch %F\n",
        );
        let entries = vec![dolphin.clone(), firefox.clone(), code.clone()];

        assert_eq!(
            match_entry(&entries, "dolphin", "dolphin", None),
            Some(&entries[0])
        );
        assert_eq!(
            match_entry(&entries, "Navigator", "firefox", None),
            Some(&entries[1])
        );
        assert_eq!(
            match_entry(&entries, "code", "Code", None),
            Some(&entries[2])
        );
        assert_eq!(
            match_entry(&entries, "x", "y", Some("code")),
            Some(&entries[2])
        );
        assert_eq!(match_entry(&entries, "unknown", "Unknown", None), None);
        assert_eq!(match_entry(&entries, "", "", None), None);
    }

    #[test]
    fn matches_reverse_dns_id_against_short_class() {
        let gedit = entry(
            "/usr/share/applications/org.gnome.gedit.desktop",
            "[Desktop Entry]\nType=Application\nName=Gedit\nExec=gedit %U\n",
        );
        let entries = vec![gedit];
        assert!(match_entry(&entries, "gedit", "Gedit", None).is_some());
    }

    #[test]
    fn flatpak_exec_uses_app_id_for_matching() {
        let app = entry(
            "/var/lib/flatpak/exports/share/applications/com.spotify.Client.desktop",
            "[Desktop Entry]\nType=Application\nName=Spotify\nExec=flatpak run --branch=stable --command=spotify com.spotify.Client @@u %U @@\n",
        );
        assert_eq!(
            exec_basename(&app.exec).as_deref(),
            Some("com.spotify.client")
        );
    }

    #[test]
    fn application_dirs_respect_xdg_order_without_duplicates() {
        let dirs = application_dirs(
            Some(Path::new("/h/.local/share")),
            "/usr/share:/opt/share",
            Some(Path::new("/h")),
        );
        assert_eq!(dirs[0], PathBuf::from("/h/.local/share/applications"));
        assert_eq!(dirs[1], PathBuf::from("/usr/share/applications"));
        assert_eq!(dirs[2], PathBuf::from("/opt/share/applications"));
        assert_eq!(
            dirs.iter()
                .filter(|d| **d == PathBuf::from("/usr/share/applications"))
                .count(),
            1
        );
    }

    #[test]
    fn scan_dirs_first_directory_wins_per_id() {
        let user = temp_dir("user");
        let system = temp_dir("system");
        fs::write(
            user.join("app.desktop"),
            "[Desktop Entry]\nType=Application\nName=Usuario\nExec=u\n",
        )
        .expect("write");
        fs::write(
            system.join("app.desktop"),
            "[Desktop Entry]\nType=Application\nName=Sistema\nExec=s\n",
        )
        .expect("write");
        fs::write(
            system.join("other.desktop"),
            "[Desktop Entry]\nType=Application\nName=Outro\nExec=o\n",
        )
        .expect("write");
        let entries = scan_dirs(&[user.clone(), system.clone()]);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].name, "Usuario");
        let _ = fs::remove_dir_all(user);
        let _ = fs::remove_dir_all(system);
    }

    #[test]
    fn tray_icons_are_found_in_status_and_panel_but_app_lookup_ignores_them() {
        let root = temp_dir("tray-icons");
        fs::create_dir_all(root.join("breeze/status/22")).expect("mkdir");
        fs::write(root.join("breeze/status/22/update-high.svg"), b"<svg/>").expect("write");
        fs::create_dir_all(root.join("Papirus/22x22/panel")).expect("mkdir");
        fs::write(
            root.join("Papirus/22x22/panel/flameshot-tray.svg"),
            b"<svg/>",
        )
        .expect("write");
        fs::create_dir_all(root.join("breeze/status/symbolic")).expect("mkdir");
        fs::write(
            root.join("breeze/status/symbolic/blue-symbolic.svg"),
            b"<svg/>",
        )
        .expect("write");

        let themes = vec!["Papirus".to_owned(), "breeze".to_owned()];
        let roots = vec![root.clone()];
        let found =
            |name: &str, contexts: &[&str]| resolve_icon_file_in(name, &roots, &themes, contexts);
        assert!(found("update-high", &TRAY_CONTEXTS).is_some());
        assert!(found("flameshot-tray", &TRAY_CONTEXTS).is_some());
        assert!(found("blue-symbolic", &TRAY_CONTEXTS).is_some());
        assert!(found("update-high", &APP_CONTEXTS).is_none());
        assert!(resolve_icon_file("flameshot-tray", &roots, &themes).is_none());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn finds_icons_in_both_theme_layouts_and_prefers_scalable() {
        let root = temp_dir("icons");
        // Layout Papirus: NxN/apps; Breeze: apps/N.
        fs::create_dir_all(root.join("Papirus/48x48/apps")).expect("mkdir");
        fs::write(root.join("Papirus/48x48/apps/foo.png"), b"png").expect("write");
        fs::create_dir_all(root.join("Papirus/scalable/apps")).expect("mkdir");
        fs::write(root.join("Papirus/scalable/apps/foo.svg"), b"<svg/>").expect("write");
        fs::create_dir_all(root.join("breeze/apps/48")).expect("mkdir");
        fs::write(root.join("breeze/apps/48/bar.svg"), b"<svg/>").expect("write");

        let themes = vec!["Papirus".to_owned(), "breeze".to_owned()];
        let roots = vec![root.clone()];
        let foo = resolve_icon_file("foo", &roots, &themes).expect("foo");
        assert!(foo.ends_with("Papirus/scalable/apps/foo.svg"));
        let bar = resolve_icon_file("bar", &roots, &themes).expect("bar");
        assert!(bar.ends_with("breeze/apps/48/bar.svg"));
        assert!(resolve_icon_file("nada", &roots, &themes).is_none());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn absolute_icon_path_must_exist() {
        let root = temp_dir("abs");
        let file = root.join("x.png");
        fs::write(&file, b"png").expect("write");
        assert_eq!(
            resolve_icon_file(file.to_str().unwrap(), &[], &[]),
            Some(file.clone())
        );
        assert!(resolve_icon_file("/nao/existe.png", &[], &[]).is_none());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn theme_chain_follows_inherits_and_appends_fallbacks() {
        let root = temp_dir("chain");
        fs::create_dir_all(root.join("ePapirus-Dark")).expect("mkdir");
        fs::write(
            root.join("ePapirus-Dark/index.theme"),
            "[Icon Theme]\nName=x\nInherits=Papirus-Dark,Adwaita\n",
        )
        .expect("write");
        let chain = theme_chain(std::slice::from_ref(&root), "ePapirus-Dark");
        assert_eq!(chain[0], "ePapirus-Dark");
        assert!(chain.contains(&"Papirus-Dark".to_owned()));
        assert!(chain.contains(&"hicolor".to_owned()));
        assert!(chain.contains(&"breeze".to_owned()));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn parses_kde_icon_theme_only_from_icons_group() {
        let text = "[General]\nTheme=wrong\n[Icons]\nTheme=ePapirus-Dark\n";
        assert_eq!(parse_kde_icon_theme(text).as_deref(), Some("ePapirus-Dark"));
        assert_eq!(parse_kde_icon_theme("[General]\nTheme=x\n"), None);
    }

    #[test]
    fn data_url_supports_png_and_svg_only() {
        let root = temp_dir("data");
        let svg = root.join("a.svg");
        fs::write(&svg, b"<svg/>").expect("write");
        let url = icon_data_url(&svg).expect("svg");
        assert!(url.starts_with("data:image/svg+xml;base64,"));
        let xpm = root.join("a.xpm");
        fs::write(&xpm, b"x").expect("write");
        assert!(icon_data_url(&xpm).is_none());
        let empty = root.join("e.png");
        fs::write(&empty, b"").expect("write");
        assert!(icon_data_url(&empty).is_none());
        let _ = fs::remove_dir_all(root);
    }
}
