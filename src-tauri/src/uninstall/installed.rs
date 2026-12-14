//! Inventário de programas instalados.
//!
//! A fonte da verdade é a chave `Uninstall` de cada app:
//!
//! - `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall` (64 e 32 bits)
//! - `HKCU\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall`
//! - `HKU\<S-1-5-21-*\SOFTWARE\...\Uninstall` (perfis já carregados; o painel de
//!   controle lista o mesmo conjunto)
//!
//! `DisplayName` sozinho não identifica ninguém: duas entradas podem ter o
//! mesmo nome (versões side-by-side) e `UninstallString` pode estar ausente em
//! componentes do sistema. Por isso o `id` é derivado do caminho real da chave,
//! nunca do nome.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::registry::{Hive, RegHandle, RegistryView};

const INVENTORY_CACHE_TTL: Duration = Duration::from_secs(30);
const UNINSTALL_SUBKEY: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct InstalledApp {
    /// `HKLM|SOFTWARE\...\Uninstall\Chave|64` — identidade estável do registro.
    /// É o que a sessão de desinstalação carrega; o nome pode ser renomeado
    /// pelo uninstaller no meio do processo.
    pub id: String,
    pub hive: String,
    pub view: String,
    pub registry_path: String,
    pub display_name: String,
    pub publisher: Option<String>,
    pub version: Option<String>,
    pub install_date: Option<String>,
    pub install_location: Option<String>,
    pub estimated_size_kb: Option<u64>,
    pub uninstall_string: Option<String>,
    /// `MsiExec.exe` quando o produto é MSI: o desinstalador padrão é o
    /// próprio Windows Installer e a remoção de registro é determinística.
    pub is_msi: bool,
    /// Data URI em PNG com o ícone do aplicativo extraído do DisplayIcon ou executável.
    pub icon: Option<String>,
    /// Origem da instalação fora do Windows (`deb`, `flatpak`, `snap`,
    /// `appimage`, `macapp`). `None` no Windows (registro).
    #[serde(default)]
    pub source: Option<String>,
    /// Preenchido quando o Pulse **não** desinstala este item (pacote
    /// essencial do sistema, dependência de meta-pacote do desktop, app da
    /// Apple). O backend recusa a sessão; a UI pode desabilitar o botão.
    #[serde(default)]
    pub protected_reason: Option<String>,
    /// Nomes técnicos exatos (pacote, id do atalho, id Flatpak/Snap, bundle
    /// id) usados só pela busca de resíduos. Interno: não vai para a UI.
    #[serde(skip)]
    pub match_names: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledAppsSnapshot {
    pub apps: Vec<InstalledApp>,
    pub total_count: usize,
    /// Preenchido quando nenhuma raiz pôde ser lida. Uma lista parcial
    /// continua sendo lista — mas a origem incompleta fica declarada.
    pub partial_reason: Option<String>,
    pub scanned_roots: usize,
    pub collected_at_unix_ms: u64,
}

struct InventoryCache {
    snapshot: InstalledAppsSnapshot,
    fetched_at: Instant,
}

static INVENTORY_CACHE: std::sync::Mutex<Option<InventoryCache>> = std::sync::Mutex::new(None);

fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

/// Entradas de componente do sistema e subentradas de outros produtos não são
/// "programas instalados" para o usuário — o Painel de Controle também as
/// esconde. `SystemComponent=1` e a presença de `ParentKeyName` são exatamente
/// os marcadores usados pelo shell.
pub fn is_hidden_by_shell(system_component: Option<u32>, parent_key_name: Option<&str>) -> bool {
    if system_component.unwrap_or(0) == 1 {
        return true;
    }
    matches!(parent_key_name, Some(parent) if !parent.trim().is_empty())
}

/// `UninstallString` do Windows Installer: o produto é MSI quando o comando é o
/// `MsiExec` com `/I` ou `/X`. Detectar isso importa porque a limpeza de MSI
/// segue regras diferentes de registro das de apps com chave própria.
pub fn detect_msi(uninstall_string: Option<&str>) -> bool {
    let Some(command) = uninstall_string else {
        return false;
    };
    let program = command.split('"').nth(1).unwrap_or(command);
    if !program.to_ascii_lowercase().contains("msiexec") {
        return false;
    }
    // Token exato: `contains("/i")` casaria com qualquer caminho que tivesse
    // "/i" no meio (`C:\msiexec\install\x`).
    // O switch real vem colado do código do produto — `MsiExec.exe /X{GUID}`
    // tem "/x" como prefixo do token, nunca como token inteiro. Exigir
    // igualdade exata faria o detector errar em 100% dos comandos do Windows
    // Installer; aceitar "/xqualquer" reabriria o `contains` que o teste
    // anterior-existia para fechar.
    command.split_whitespace().any(|token| {
        let switch = token.trim_matches('"').to_ascii_lowercase();
        ["i", "x", "uninstall"].iter().any(|name| {
            switch == format!("/{name}")
                || switch.starts_with(&format!("/{name}="))
                || switch.starts_with(&format!("/{name}{{"))
        })
    })
}

pub fn build_app_id(hive: Hive, view: RegistryView, subkey: &str) -> String {
    format!("{}|{}|{}", hive.label(), subkey, view.label())
}

pub fn parse_app_id(id: &str) -> Option<(Hive, RegistryView, String)> {
    let mut parts = id.split('|');
    let hive = Hive::parse_label(parts.next()?)?;
    let subkey = parts.next()?.to_string();
    let view = RegistryView::parse_label(parts.next()?)?;
    if subkey.is_empty() {
        return None;
    }
    Some((hive, view, subkey))
}

/// Inventário da plataforma atual: registro no Windows, gerenciadores de
/// pacote/pastas de aplicativos no Linux e no macOS (`installed_unix`).
pub fn collect() -> InstalledAppsSnapshot {
    #[cfg(windows)]
    {
        collect_windows()
    }
    #[cfg(unix)]
    {
        super::installed_unix::collect()
    }
}

/// Percorre as raízes de desinstalação e monta a lista. Raias ilegíveis não
/// derrubam o resultado: cada uma vira uma linha em `partial_reason`.
pub fn collect_windows() -> InstalledAppsSnapshot {
    let mut apps: Vec<InstalledApp> = Vec::new();
    let mut problems: Vec<String> = Vec::new();
    let mut scanned_roots = 0usize;

    // HKLM no Windows 64-bit possui visões separadas de 64 bits e 32 bits (WOW6432Node).
    for view in [RegistryView::Native64, RegistryView::Native32] {
        match RegHandle::open(Hive::LocalMachine, UNINSTALL_SUBKEY, view) {
            Ok(handle) => match handle.enum_keys() {
                Ok(names) => {
                    scanned_roots += 1;
                    for name in names {
                        let subkey = format!("{}\\{}", UNINSTALL_SUBKEY, name);
                        if let Some(app) = read_app(Hive::LocalMachine, view, &subkey) {
                            apps.push(app);
                        }
                    }
                }
                Err(code) => problems.push(format!(
                    "{} (visão {}) não pôde ser enumerada (código {})",
                    Hive::LocalMachine.label(),
                    view.label(),
                    code
                )),
            },
            // A visão de 32 bits não existe em installs só de 64 bits:
            // chave raiz ausente é normal, não é problema. Qualquer outro
            // código é permissão ou bloqueio e precisa aparecer.
            Err(code) => {
                if code != super::registry::ERROR_FILE_NOT_FOUND_CODE {
                    problems.push(format!(
                        "{} (visão {}) não pôde ser aberta (código {})",
                        Hive::LocalMachine.label(),
                        view.label(),
                        code
                    ));
                }
            }
        }
    }

    // HKCU no Windows 64-bit não tem redirecionamento WOW6432Node para Uninstall.
    // Ler Native32 e Native64 em HKCU lê a mesma chave duas vezes.
    // Lemos apenas Native64 para evitar duplicar entradas do usuário atual.
    match RegHandle::open(Hive::CurrentUser, UNINSTALL_SUBKEY, RegistryView::Native64) {
        Ok(handle) => match handle.enum_keys() {
            Ok(names) => {
                scanned_roots += 1;
                for name in names {
                    let subkey = format!("{}\\{}", UNINSTALL_SUBKEY, name);
                    if let Some(app) = read_app(Hive::CurrentUser, RegistryView::Native64, &subkey)
                    {
                        apps.push(app);
                    }
                }
            }
            Err(code) => problems.push(format!(
                "{} (visão {}) não pôde ser enumerada (código {})",
                Hive::CurrentUser.label(),
                RegistryView::Native64.label(),
                code
            )),
        },
        Err(code) => {
            if code != super::registry::ERROR_FILE_NOT_FOUND_CODE {
                problems.push(format!(
                    "{} (visão {}) não pôde ser aberta (código {})",
                    Hive::CurrentUser.label(),
                    RegistryView::Native64.label(),
                    code
                ));
            }
        }
    }

    scanned_roots += collect_user_hives(&mut apps, &mut problems);

    dedupe(&mut apps);
    apps.sort_by(|left, right| {
        left.display_name
            .to_lowercase()
            .cmp(&right.display_name.to_lowercase())
    });

    let total_count = apps.len();
    InstalledAppsSnapshot {
        apps,
        total_count,
        partial_reason: if problems.is_empty() {
            None
        } else {
            Some(problems.join("; "))
        },
        scanned_roots,
        collected_at_unix_ms: now_unix_ms(),
    }
}

/// Perfis montados em `HKU`. Só `S-1-5-21-*` interessa: as demais chaves são
/// contas de serviço (`S-1-5-18/19/20`) e `.Default`, que não têm programas.
fn collect_user_hives(apps: &mut Vec<InstalledApp>, problems: &mut Vec<String>) -> usize {
    let mut scanned = 0usize;
    // `HKU` não tem subchave: abrir `""` depende do comportamento do Win32 e
    // falha em algumas builds. Usar o handle pré-definido é o caminho certo —
    // mas se algo der errado, isso precisa aparecer como leitura parcial.
    let users = match RegHandle::open(Hive::Users, "", RegistryView::Native64) {
        Ok(handle) => handle,
        Err(code) => {
            problems.push(format!(
                "HKU não pôde ser aberta (código {}); perfis podem faltar",
                code
            ));
            return scanned;
        }
    };
    let sids = match users.enum_keys() {
        Ok(sids) => sids,
        Err(_) => return scanned,
    };
    for sid in sids {
        if !sid.starts_with("S-1-5-21-") {
            continue;
        }
        let path = format!("{}\\{}", sid, UNINSTALL_SUBKEY);
        // HKU também não possui redirecionamento WOW64 para Uninstall.
        let handle = match RegHandle::open(Hive::Users, &path, RegistryView::Native64) {
            Ok(handle) => handle,
            Err(_) => continue,
        };
        scanned += 1;
        let names = match handle.enum_keys() {
            Ok(names) => names,
            Err(code) => {
                problems.push(format!(
                    "Perfil {} não pôde ser enumerado (código {})",
                    sid, code
                ));
                continue;
            }
        };
        for name in names {
            if let Some(app) = read_app(
                Hive::Users,
                RegistryView::Native64,
                &format!("{}\\{}", path, name),
            ) {
                apps.push(app);
            }
        }
    }
    scanned
}

fn clean_display_icon(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches('"');
    if trimmed.is_empty() {
        return None;
    }
    // Remove vírgula de índice de ícone no final (ex: "C:\App\app.exe,0" ou ",-1")
    if let Some((path, _)) = trimmed.rsplit_once(',') {
        let candidate = path.trim().trim_matches('"');
        if !candidate.is_empty() {
            return Some(candidate.to_string());
        }
    }
    Some(trimmed.to_string())
}

fn resolve_app_icon(
    display_icon: Option<&str>,
    uninstall_string: Option<&str>,
    install_location: Option<&str>,
) -> Option<String> {
    if let Some(raw) = display_icon {
        if let Some(clean) = clean_display_icon(raw) {
            if let Some(icon) = crate::app_icons::icon_for_command(&clean) {
                return Some(icon);
            }
            if let Some(icon) = crate::app_icons::icon_for_path(std::path::Path::new(&clean)) {
                return Some(icon);
            }
        }
    }
    if let Some(uninst) = uninstall_string {
        if let Some(icon) = crate::app_icons::icon_for_command(uninst) {
            return Some(icon);
        }
    }
    if let Some(loc) = install_location {
        let loc_path = std::path::Path::new(loc);
        if loc_path.is_dir() {
            if let Ok(entries) = std::fs::read_dir(loc_path) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_file() {
                        let ext = path
                            .extension()
                            .and_then(|e| e.to_str())
                            .unwrap_or("")
                            .to_lowercase();
                        if ext == "exe" || ext == "ico" {
                            if let Some(icon) = crate::app_icons::icon_for_path(&path) {
                                return Some(icon);
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

fn read_app(hive: Hive, view: RegistryView, subkey: &str) -> Option<InstalledApp> {
    let handle = RegHandle::open(hive, subkey, view).ok()?;
    let display_name = handle.query_string("DisplayName")?;
    if display_name.trim().is_empty() {
        return None;
    }
    if is_hidden_by_shell(
        handle.query_u32("SystemComponent"),
        handle.query_string("ParentKeyName").as_deref(),
    ) {
        return None;
    }
    // `QuietUninstallString` é o caminho não interativo que alguns instaladores
    // registram sozinhos; sem este fallback o app aparecia como "sem
    // desinstalador" mesmo tendo um comando válido.
    let uninstall_string = handle
        .query_string("UninstallString")
        .or_else(|| handle.query_string("QuietUninstallString"));
    let display_icon = handle.query_string("DisplayIcon");
    let install_location = handle.query_string("InstallLocation");
    let icon = resolve_app_icon(
        display_icon.as_deref(),
        uninstall_string.as_deref(),
        install_location.as_deref(),
    );

    Some(InstalledApp {
        id: build_app_id(hive, view, subkey),
        hive: hive.label().to_string(),
        view: view.label().to_string(),
        registry_path: format!("{}\\{}", hive.label(), subkey),
        display_name,
        publisher: handle.query_string("Publisher"),
        version: handle.query_string("DisplayVersion"),
        install_date: handle.query_string("InstallDate"),
        install_location,
        estimated_size_kb: handle.query_u32("EstimatedSize").map(|kb| kb as u64),
        // `WindowsInstaller=1` é a marca do MSI na própria chave: vale mesmo
        // quando o UninstallString está ausente ou quebrado, e é o que permite
        // o fallback `msiexec /X{código}` pelo GUID da subchave.
        is_msi: detect_msi(uninstall_string.as_deref())
            || handle.query_u32("WindowsInstaller").unwrap_or(0) == 1,
        uninstall_string,
        icon,
        source: None,
        protected_reason: None,
        match_names: Vec::new(),
    })
}

fn normalize_str(s: Option<&str>) -> String {
    s.map(|v| v.trim().trim_matches('"').to_lowercase())
        .unwrap_or_default()
}

fn subkey_leaf(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path).trim()
}

pub fn is_duplicate(a: &InstalledApp, b: &InstalledApp) -> bool {
    let name_a = a.display_name.trim().to_lowercase();
    let name_b = b.display_name.trim().to_lowercase();
    if name_a.is_empty() || name_b.is_empty() {
        return false;
    }

    // Mesmo DisplayName é o mesmo aplicativo instalado
    if name_a == name_b {
        return true;
    }

    // Mesma folha de chave de desinstalação (ex: {GUID} do MSI ou chave do instalador)
    let leaf_a = subkey_leaf(&a.registry_path).to_lowercase();
    let leaf_b = subkey_leaf(&b.registry_path).to_lowercase();
    if !leaf_a.is_empty() && leaf_a == leaf_b {
        return true;
    }

    // Mesmo comando de desinstalação normalizado não vazio
    let uninst_a = normalize_str(a.uninstall_string.as_deref());
    let uninst_b = normalize_str(b.uninstall_string.as_deref());
    if !uninst_a.is_empty() && !uninst_b.is_empty() && uninst_a == uninst_b {
        return true;
    }

    // Mesma pasta de instalação normalizada não vazia
    let loc_a = normalize_str(a.install_location.as_deref());
    let loc_b = normalize_str(b.install_location.as_deref());
    if !loc_a.is_empty() && !loc_b.is_empty() && loc_a == loc_b {
        return true;
    }

    false
}

fn merge_app_info(target: &mut InstalledApp, incoming: InstalledApp) {
    if target.publisher.is_none() && incoming.publisher.is_some() {
        target.publisher = incoming.publisher;
    }
    if target.version.is_none() && incoming.version.is_some() {
        target.version = incoming.version;
    }
    if target.install_date.is_none() && incoming.install_date.is_some() {
        target.install_date = incoming.install_date;
    }
    if target.install_location.is_none() && incoming.install_location.is_some() {
        target.install_location = incoming.install_location;
    }
    if target.estimated_size_kb.is_none() && incoming.estimated_size_kb.is_some() {
        target.estimated_size_kb = incoming.estimated_size_kb;
    }
    if target.uninstall_string.is_none() && incoming.uninstall_string.is_some() {
        target.uninstall_string = incoming.uninstall_string;
        target.is_msi = incoming.is_msi;
    }
    if target.icon.is_none() && incoming.icon.is_some() {
        target.icon = incoming.icon;
    }
}

/// Deduplica programas para garantir que cada aplicativo apareça exatamente uma vez.
///
/// A mesma chave pode ser registrada em HKLM, HKCU e HKU (perfil do usuário).
/// Além disso, o desinstalador pode estar presente em uma colmeia e metadados como tamanho
/// ou pasta de instalação em outra. A deduplicação preserva a melhor identidade (dando
/// preferência a HKLM e HKCU sobre HKU genérico, e a entradas com desinstalador válido)
/// e mescla metadados complementares.
fn dedupe(apps: &mut Vec<InstalledApp>) {
    let mut deduped: Vec<InstalledApp> = Vec::with_capacity(apps.len());

    for app in apps.drain(..) {
        if app.display_name.trim().is_empty() {
            continue;
        }

        if let Some(existing) = deduped.iter_mut().find(|e| is_duplicate(e, &app)) {
            let existing_is_hku = existing.hive == Hive::Users.label();
            let new_is_not_hku = app.hive != Hive::Users.label();
            let existing_lacks_uninst = existing.uninstall_string.is_none();
            let new_has_uninst = app.uninstall_string.is_some();

            if (existing_is_hku && new_is_not_hku) || (existing_lacks_uninst && new_has_uninst) {
                let mut incoming = app;
                merge_app_info(&mut incoming, existing.clone());
                *existing = incoming;
            } else {
                merge_app_info(existing, app);
            }
        } else {
            deduped.push(app);
        }
    }

    *apps = deduped;
}

fn cached() -> Option<InstalledAppsSnapshot> {
    let guard = INVENTORY_CACHE.lock().ok()?;
    let entry = guard.as_ref()?;
    if entry.fetched_at.elapsed() < INVENTORY_CACHE_TTL {
        return Some(entry.snapshot.clone());
    }
    None
}

/// Inventário preferindo o cache. `other_install_dirs_excluding` roda várias
/// vezes por desinstalação; sem isso, seriam 3-4 varreduras completas do
/// registro.
pub fn collect_cached() -> InstalledAppsSnapshot {
    cached().unwrap_or_else(|| {
        let snapshot = collect();
        if let Ok(mut guard) = INVENTORY_CACHE.lock() {
            *guard = Some(InventoryCache {
                snapshot: snapshot.clone(),
                fetched_at: Instant::now(),
            });
        }
        snapshot
    })
}

pub fn invalidate_cache() {
    if let Ok(mut guard) = INVENTORY_CACHE.lock() {
        *guard = None;
    }
}

#[tauri::command]
pub async fn list_installed_apps(force_refresh: Option<bool>) -> InstalledAppsSnapshot {
    if !force_refresh.unwrap_or(false) {
        if let Some(snapshot) = cached() {
            return snapshot;
        }
    }
    let snapshot = match tauri::async_runtime::spawn_blocking(collect).await {
        Ok(snapshot) => snapshot,
        Err(_) => InstalledAppsSnapshot {
            apps: Vec::new(),
            total_count: 0,
            partial_reason: Some("A leitura dos instalados foi interrompida".to_string()),
            scanned_roots: 0,
            collected_at_unix_ms: now_unix_ms(),
        },
    };
    if let Ok(mut guard) = INVENTORY_CACHE.lock() {
        *guard = Some(InventoryCache {
            snapshot: snapshot.clone(),
            fetched_at: Instant::now(),
        });
    }
    snapshot
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_id_round_trip() {
        let id = build_app_id(
            Hive::LocalMachine,
            RegistryView::Native32,
            "SOFTWARE\\X\\Uninstall\\Foto",
        );
        let (hive, view, path) = parse_app_id(&id).expect("id gerado precisa ser legível");
        assert_eq!(hive, Hive::LocalMachine);
        assert_eq!(view, RegistryView::Native32);
        assert_eq!(path, "SOFTWARE\\X\\Uninstall\\Foto");
    }

    #[test]
    fn app_id_invalida_nao_e_aceita() {
        assert!(parse_app_id("lixo").is_none());
        assert!(parse_app_id("HKLM|SOFTWARE\\X|16").is_none());
        assert!(parse_app_id("HKXX|SOFTWARE\\X|64").is_none());
        assert!(parse_app_id("HKLM||64").is_none());
    }

    #[test]
    fn componentes_do_sistema_e_subentradas_sao_ocultos() {
        assert!(is_hidden_by_shell(Some(1), None));
        assert!(is_hidden_by_shell(None, Some("{GUID}")));
        assert!(!is_hidden_by_shell(Some(0), None));
        assert!(!is_hidden_by_shell(None, None));
        assert!(!is_hidden_by_shell(None, Some("   ")));
    }

    #[test]
    fn msi_detectado_pelo_comando_do_instalador() {
        assert!(detect_msi(Some("MsiExec.exe /X{1234-5678} /quiet")));
        assert!(detect_msi(Some(
            "C:\\Windows\\System32\\msiexec.exe /I{GUID}"
        )));
        assert!(!detect_msi(Some("C:\\Program Files\\App\\unins000.exe")));
        assert!(!detect_msi(None));
    }

    // Lê o registro real: só faz sentido no Windows (no unix ver
    // `installed_unix::tests`).
    #[cfg(windows)]
    #[test]
    fn inventario_real_respeita_invariantes() {
        let snapshot = collect();
        assert_eq!(snapshot.total_count, snapshot.apps.len());
        assert!(
            snapshot.scanned_roots >= 2,
            "as raízes principais precisam ser lidas"
        );
        assert!(
            snapshot
                .apps
                .iter()
                .all(|app| !app.display_name.trim().is_empty()),
            "nenhum app pode ter nome vazio"
        );
        assert!(
            snapshot
                .apps
                .iter()
                .all(|app| parse_app_id(&app.id).is_some()),
            "todo app precisa ter id de registro utilizável"
        );
    }

    // Lê o registro real: só faz sentido no Windows (no unix ver
    // `installed_unix::tests`).
    #[cfg(windows)]
    #[test]
    fn inventario_real_nao_traz_componente_de_sistema() {
        let snapshot = collect();
        // Componentes como "Windows SDK" ou Atualizações do Windows têm
        // SystemComponent=1 e não devem aparecer.
        assert!(!snapshot
            .apps
            .iter()
            .any(|app| app.display_name.eq_ignore_ascii_case("Windows SDK")));
    }

    #[test]
    fn dedupe_remove_duplicados_mesmo_nome_visoes_diferentes() {
        let mut apps = vec![
            InstalledApp {
                id: "HKU|S-1-5-21-...|64".to_string(),
                hive: "HKU".to_string(),
                view: "64".to_string(),
                registry_path: "HKU\\S-1-5-21-...\\App".to_string(),
                display_name: "Slack".to_string(),
                publisher: Some("Slack Technologies".to_string()),
                version: Some("4.36.0".to_string()),
                install_date: None,
                install_location: None,
                estimated_size_kb: Some(120000),
                uninstall_string: Some("C:\\Users\\Update.exe --uninstall".to_string()),
                is_msi: false,
                icon: None,
                source: None,
                protected_reason: None,
                match_names: Vec::new(),
            },
            InstalledApp {
                id: "HKU|S-1-5-21-...|32".to_string(),
                hive: "HKU".to_string(),
                view: "32".to_string(),
                registry_path: "HKU\\S-1-5-21-...\\App".to_string(),
                display_name: "Slack".to_string(),
                publisher: Some("Slack Technologies".to_string()),
                version: Some("4.36.0".to_string()),
                install_date: None,
                install_location: None,
                estimated_size_kb: Some(120000),
                uninstall_string: Some("C:\\Users\\Update.exe --uninstall".to_string()),
                is_msi: false,
                icon: None,
                source: None,
                protected_reason: None,
                match_names: Vec::new(),
            },
        ];

        dedupe(&mut apps);
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].display_name, "Slack");
    }

    #[test]
    fn dedupe_prioriza_hklm_e_mescla_informacoes() {
        let mut apps = vec![
            InstalledApp {
                id: "HKU|S-1-5-21-...|64".to_string(),
                hive: "HKU".to_string(),
                view: "64".to_string(),
                registry_path: "HKU\\S-1-5-21-...\\Chrome".to_string(),
                display_name: "Google Chrome".to_string(),
                publisher: None,
                version: Some("120.0.0.0".to_string()),
                install_date: None,
                install_location: Some("C:\\Program Files\\Google\\Chrome".to_string()),
                estimated_size_kb: None,
                uninstall_string: None,
                is_msi: false,
                icon: None,
                source: None,
                protected_reason: None,
                match_names: Vec::new(),
            },
            InstalledApp {
                id: "HKLM|SOFTWARE\\...\\Chrome|64".to_string(),
                hive: "HKLM".to_string(),
                view: "64".to_string(),
                registry_path: "HKLM\\SOFTWARE\\...\\Chrome".to_string(),
                display_name: "Google Chrome".to_string(),
                publisher: Some("Google LLC".to_string()),
                version: Some("120.0.0.0".to_string()),
                install_date: Some("20240101".to_string()),
                install_location: None,
                estimated_size_kb: Some(350000),
                uninstall_string: Some("setup.exe --uninstall".to_string()),
                is_msi: false,
                icon: None,
                source: None,
                protected_reason: None,
                match_names: Vec::new(),
            },
        ];

        dedupe(&mut apps);
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].hive, "HKLM");
        assert_eq!(apps[0].publisher.as_deref(), Some("Google LLC"));
        assert_eq!(apps[0].estimated_size_kb, Some(350000));
        assert_eq!(
            apps[0].install_location.as_deref(),
            Some("C:\\Program Files\\Google\\Chrome")
        );
        assert_eq!(
            apps[0].uninstall_string.as_deref(),
            Some("setup.exe --uninstall")
        );
    }
}
