//! Locais de rede (SMB) do Explorador de Arquivos.
//!
//! - **Linux**: servidores são descobertos por mDNS (`avahi-browse _smb._tcp`), os
//!   compartilhamentos de cada servidor vêm de `smbclient -L` anônimo (com
//!   `gio list` como alternativa) e abrir um compartilhamento o monta pelo GVfs
//!   (`gio mount`) **usando o IP**: o libsmbclient do GVfs não resolve nomes
//!   `.local` e falha com "Argumento inválido". Montado, o compartilhamento é uma
//!   pasta FUSE comum em `$XDG_RUNTIME_DIR/gvfs/smb-share:server=…,share=…`, e o
//!   restante do explorador (listar, abrir, pré-visualizar, lixeira) funciona igual.
//!   Servidor que exige senha devolve um pedido de credencial
//!   ([`AUTH_REQUIRED_PREFIX`]); o login responde ao `gio mount` pela entrada padrão
//!   e guarda a senha no cofre do sistema (Secret Service, via `keyring`), nunca em
//!   arquivo do Pulse nem em argumento de processo.
//! - **Windows**: unidades mapeadas aparecem como locais de rede e
//!   `smb://servidor/compartilhamento` vira o caminho UNC equivalente. Acesso negado
//!   abre a janela de credenciais do próprio Windows (`WNetAddConnection3W`), que
//!   guarda a senha no Gerenciador de Credenciais.
//! - A descoberta automática fora do Linux é marcada como indisponível com motivo,
//!   nunca simulada.
//!
//! Caminhos virtuais: `smb://` (servidores), `smb://HOST` (compartilhamentos) e
//! `smb://HOST/SHARE/sub` (monta e redireciona para a pasta real).

use serde::Serialize;
use std::path::{Path, PathBuf};
#[cfg(target_os = "linux")]
use std::{
    io::Read,
    process::{Command, Stdio},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

use crate::file_explorer::{BreadcrumbSegment, ExplorerDrive, ExplorerEntry};

pub const NETWORK_ROOT: &str = "smb://";
pub const NETWORK_ROOT_LABEL: &str = "Rede";

#[cfg(target_os = "linux")]
const HOST_CACHE_TTL: Duration = Duration::from_secs(30);
#[cfg(target_os = "linux")]
const DISCOVERY_TIMEOUT: Duration = Duration::from_millis(2500);
#[cfg(target_os = "linux")]
const SHARE_LIST_TIMEOUT: Duration = Duration::from_secs(6);
#[cfg(target_os = "linux")]
const MOUNT_TIMEOUT: Duration = Duration::from_secs(12);

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NetworkLocation {
    pub path: String,
    pub label: String,
    /// `host` (servidor anunciado), `share` (compartilhamento montado) ou
    /// `mount` (montagem de rede do sistema / unidade mapeada).
    pub kind: String,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NetworkOverview {
    pub discovery_available: bool,
    pub unavailable_reason: Option<String>,
    pub locations: Vec<NetworkLocation>,
}

/// Endereço `smb://HOST/SHARE/resto` decomposto.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmbUri {
    pub host: Option<String>,
    pub share: Option<String>,
    pub rest: Vec<String>,
}

/// Resultado de resolver um caminho de rede para a listagem.
pub enum NetworkTarget {
    /// Pasta virtual (lista de servidores ou de compartilhamentos).
    Virtual {
        path: String,
        parent: Option<String>,
        breadcrumbs: Vec<BreadcrumbSegment>,
        entries: Vec<ExplorerEntry>,
    },
    /// Pasta real (compartilhamento montado, caminho UNC).
    Local(PathBuf),
}

/// Prefixo do erro que pede credenciais: em vez do aviso de falha, o frontend
/// abre o login do compartilhamento com o JSON de [`NetworkAuthRequest`] que segue.
pub const AUTH_REQUIRED_PREFIX: &str = "PULSE_SMB_AUTH:";

/// Pedido de usuário e senha para um servidor ou compartilhamento.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NetworkAuthRequest {
    /// `smb://HOST` ou `smb://HOST/SHARE`: o destino a abrir depois do login.
    pub path: String,
    pub host: String,
    pub share: Option<String>,
    /// `form`: o Pulse pede e guarda no cofre do sistema (Linux).
    /// `native`: o próprio sistema pede e guarda (Windows).
    pub mode: String,
    pub message: String,
    /// A credencial salva existia e o servidor a recusou.
    pub saved_rejected: bool,
    pub username: Option<String>,
    pub domain: Option<String>,
}

/// Resultado de um login bem-sucedido.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NetworkLoginOutcome {
    /// Destino a abrir agora.
    pub path: String,
    /// A senha foi guardada no cofre do sistema.
    pub remembered: bool,
    pub note: Option<String>,
}

#[cfg(any(target_os = "linux", windows))]
fn auth_required_error(request: &NetworkAuthRequest) -> String {
    format!(
        "{AUTH_REQUIRED_PREFIX}{}",
        serde_json::to_string(request).unwrap_or_default()
    )
}

/// Pedido de credencial a partir do destino. `previous` é a credencial salva que
/// o servidor acabou de recusar, para pré-preencher o usuário.
#[cfg(target_os = "linux")]
fn auth_request(
    host: &str,
    share: Option<&str>,
    previous: Option<&credentials::SmbCredential>,
) -> String {
    let target = match share {
        Some(share) => format!("\\\\{host}\\{share}"),
        None => format!("o servidor {host}"),
    };
    let message = if previous.is_some() {
        format!("A senha salva para {target} foi recusada. Informe usuário e senha de novo.")
    } else {
        format!("{target} exige usuário e senha.")
    };
    auth_required_error(&NetworkAuthRequest {
        path: match share {
            Some(share) => share_uri(host, share),
            None => host_uri(host),
        },
        host: host.to_string(),
        share: share.map(str::to_string),
        mode: "form".to_string(),
        message,
        saved_rejected: previous.is_some(),
        username: previous.map(|c| c.username.clone()),
        domain: previous.map(|c| c.domain.clone()).filter(|d| !d.is_empty()),
    })
}

// ============================================================================
// Credenciais SMB (Linux): cofre do sistema (Secret Service) + memória da sessão
// ============================================================================

#[cfg(target_os = "linux")]
mod credentials {
    use serde::{Deserialize, Serialize};
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};

    const SERVICE: &str = "Pulse SMB";

    /// Sem `Debug`: a senha não pode acabar em log por acidente.
    #[derive(Clone, Serialize, Deserialize)]
    pub struct SmbCredential {
        pub username: String,
        #[serde(default)]
        pub domain: String,
        pub password: String,
    }

    /// Credenciais desta execução (inclusive as de "não lembrar"), por conta.
    fn session() -> &'static Mutex<HashMap<String, SmbCredential>> {
        static SESSION: OnceLock<Mutex<HashMap<String, SmbCredential>>> = OnceLock::new();
        SESSION.get_or_init(|| Mutex::new(HashMap::new()))
    }

    /// Conta no cofre: `smb://host` (vale para o servidor todo) ou
    /// `smb://host/share`, sempre em minúsculas.
    pub fn account(host_key: &str, share: Option<&str>) -> String {
        match share {
            Some(share) => format!("smb://{}/{}", host_key.to_lowercase(), share.to_lowercase()),
            None => format!("smb://{}", host_key.to_lowercase()),
        }
    }

    fn keyring_get(account: &str) -> Option<SmbCredential> {
        let entry = keyring::Entry::new(SERVICE, account).ok()?;
        let secret = entry.get_password().ok()?;
        serde_json::from_str(&secret).ok()
    }

    /// Primeiro o compartilhamento, depois o servidor; memória antes do cofre.
    pub fn lookup(host_keys: &[String], share: Option<&str>) -> Option<SmbCredential> {
        let mut accounts = Vec::new();
        if let Some(share) = share {
            accounts.extend(host_keys.iter().map(|k| account(k, Some(share))));
        }
        accounts.extend(host_keys.iter().map(|k| account(k, None)));
        if let Ok(guard) = session().lock() {
            if let Some(found) = accounts.iter().find_map(|a| guard.get(a).cloned()) {
                return Some(found);
            }
        }
        accounts.iter().find_map(|a| keyring_get(a))
    }

    /// Guarda para o compartilhamento e para o servidor (outros compartilhamentos do
    /// mesmo servidor costumam aceitar a mesma conta). Devolve se o cofre aceitou.
    pub fn store(
        host_key: &str,
        share: Option<&str>,
        credential: &SmbCredential,
        remember: bool,
    ) -> Result<bool, String> {
        let mut accounts = vec![account(host_key, None)];
        if share.is_some() {
            accounts.insert(0, account(host_key, share));
        }
        if let Ok(mut guard) = session().lock() {
            for a in &accounts {
                guard.insert(a.clone(), credential.clone());
            }
        }
        if !remember {
            return Ok(false);
        }
        let secret = serde_json::to_string(credential).map_err(|e| e.to_string())?;
        for a in &accounts {
            let entry = keyring::Entry::new(SERVICE, a).map_err(|e| e.to_string())?;
            entry.set_password(&secret).map_err(|e| e.to_string())?;
        }
        Ok(true)
    }

    /// Remove da memória e do cofre. Devolve se havia algo salvo.
    pub fn forget(host_keys: &[String], share: Option<&str>) -> bool {
        let mut accounts: Vec<String> = host_keys.iter().map(|k| account(k, None)).collect();
        if let Some(share) = share {
            accounts.extend(host_keys.iter().map(|k| account(k, Some(share))));
        }
        let mut removed = false;
        if let Ok(mut guard) = session().lock() {
            for a in &accounts {
                removed |= guard.remove(a).is_some();
            }
        }
        for a in &accounts {
            if let Ok(entry) = keyring::Entry::new(SERVICE, a) {
                removed |= entry.delete_credential().is_ok();
            }
        }
        removed
    }
}

pub fn is_network_uri(raw: &str) -> bool {
    raw.trim()
        .get(..4)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("smb:"))
}

/// Decompõe `smb://HOST/SHARE/resto` (aceita `\` como separador). Rejeita `..`.
pub fn parse_smb_uri(raw: &str) -> Option<SmbUri> {
    if !is_network_uri(raw) {
        return None;
    }
    let body = &raw.trim()[4..];
    let parts: Vec<String> = body
        .split(['/', '\\'])
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect();
    if parts.iter().any(|p| p == ".." || p == ".") {
        return None;
    }
    let mut iter = parts.into_iter();
    Some(SmbUri {
        host: iter.next(),
        share: iter.next(),
        rest: iter.collect(),
    })
}

pub fn host_uri(host: &str) -> String {
    format!("{NETWORK_ROOT}{host}")
}

#[cfg(target_os = "linux")]
fn share_uri(host: &str, share: &str) -> String {
    format!("{NETWORK_ROOT}{host}/{share}")
}

#[cfg(target_os = "linux")]
fn virtual_dir_entry(name: &str, path: String) -> ExplorerEntry {
    ExplorerEntry {
        name: name.to_string(),
        path,
        is_dir: true,
        is_symlink: false,
        is_hidden: false,
        size_bytes: None,
        modified_unix_ms: None,
        extension: None,
        readonly: true,
    }
}

#[cfg(any(target_os = "linux", windows))]
fn root_crumb() -> BreadcrumbSegment {
    BreadcrumbSegment {
        name: NETWORK_ROOT_LABEL.to_string(),
        path: NETWORK_ROOT.to_string(),
    }
}

#[cfg(target_os = "linux")]
fn host_crumb(host: &str) -> BreadcrumbSegment {
    BreadcrumbSegment {
        name: host.to_string(),
        path: host_uri(host),
    }
}

// ============================================================================
// Execução de comandos com prazo (só Linux usa ferramentas externas)
// ============================================================================

/// Executa `program args` com stdin fechado e devolve o stdout coletado até sair
/// ou até o prazo (o processo é encerrado no prazo; a saída parcial é mantida).
/// `None` quando a ferramenta não existe ou não pôde ser iniciada.
#[cfg(target_os = "linux")]
fn run_with_timeout(program: &str, args: &[&str], timeout: Duration) -> Option<(bool, String)> {
    run_command(program, args, &[], None, timeout).map(|out| (out.success, out.stdout))
}

#[cfg(target_os = "linux")]
struct CommandOutput {
    success: bool,
    stdout: String,
    stderr: String,
}

/// Variante completa: variáveis de ambiente extras, texto enviado pela entrada
/// padrão (credenciais nunca vão na linha de comando, que qualquer usuário lê em
/// `/proc`) e stderr coletado para classificar a falha.
#[cfg(target_os = "linux")]
fn run_command(
    program: &str,
    args: &[&str],
    envs: &[(&str, &str)],
    input: Option<String>,
    timeout: Duration,
) -> Option<CommandOutput> {
    let mut command = Command::new(program);
    command
        .args(args)
        .env("LC_ALL", "C")
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, value) in envs {
        command.env(key, value);
    }
    let mut child = command.spawn().ok()?;
    if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
        std::thread::spawn(move || {
            use std::io::Write;
            let _ = stdin.write_all(text.as_bytes());
            // `stdin` sai de escopo aqui: o EOF encerra novas perguntas do programa.
        });
    }
    let collect = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut buf);
            }
            buf
        })
    };
    let reader = collect(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let err_reader = collect(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let deadline = Instant::now() + timeout;
    let success = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(40));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    let bytes = reader.join().unwrap_or_default();
    let err_bytes = err_reader.join().unwrap_or_default();
    Some(CommandOutput {
        success,
        stdout: String::from_utf8_lossy(&bytes).into_owned(),
        stderr: String::from_utf8_lossy(&err_bytes).into_owned(),
    })
}

// ============================================================================
// Descoberta de servidores (Linux)
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredHost {
    /// Nome exibido (ex.: `DC`).
    pub name: String,
    /// Nome mDNS (ex.: `dc.local`).
    pub hostname: Option<String>,
    pub address: Option<String>,
}

/// Decodifica os escapes decimais do `avahi-browse -p` (`\032` = espaço).
fn decode_avahi_escapes(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 4 <= bytes.len() {
            let digits = &bytes[i + 1..i + 4];
            if digits.iter().all(u8::is_ascii_digit) {
                let code = digits
                    .iter()
                    .fold(0u16, |acc, d| acc * 10 + u16::from(d - b'0'));
                if let Ok(byte) = u8::try_from(code) {
                    out.push(byte);
                    i += 4;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Interpreta a saída de `avahi-browse -rtp _smb._tcp`. Linhas `=` trazem a
/// resolução (`=;iface;proto;nome;tipo;domínio;hostname;endereço;porta;txt`);
/// prefere IPv4 e deduplica por nome.
pub fn parse_avahi_browse(output: &str) -> Vec<DiscoveredHost> {
    let mut hosts: Vec<DiscoveredHost> = Vec::new();
    for line in output.lines() {
        let fields: Vec<&str> = line.split(';').collect();
        if fields.len() < 4 || !(fields[0] == "=" || fields[0] == "+") {
            continue;
        }
        let name = decode_avahi_escapes(fields[3]).trim().to_string();
        if name.is_empty() {
            continue;
        }
        let ipv4 = fields.get(2).is_some_and(|p| *p == "IPv4");
        let resolved = fields[0] == "=" && fields.len() >= 8;
        let hostname = resolved
            .then(|| fields[6].trim().to_string())
            .filter(|h| !h.is_empty());
        let address = resolved
            .then(|| fields[7].trim().to_string())
            .filter(|a| !a.is_empty());

        if let Some(existing) = hosts
            .iter_mut()
            .find(|h| h.name.eq_ignore_ascii_case(&name))
        {
            if existing.hostname.is_none() {
                existing.hostname = hostname;
            }
            let existing_is_v4 = existing
                .address
                .as_deref()
                .is_some_and(|a| a.parse::<std::net::Ipv4Addr>().is_ok());
            if address.is_some() && (existing.address.is_none() || (ipv4 && !existing_is_v4)) {
                existing.address = address;
            }
            continue;
        }
        hosts.push(DiscoveredHost {
            name,
            hostname,
            address,
        });
    }
    hosts.sort_by_key(|h| h.name.to_lowercase());
    hosts
}

/// Interpreta `smbclient -L //host -N -g`: linhas `Disk|nome|comentário`.
/// Compartilhamentos administrativos (`print$`, `C$`) ficam de fora.
pub fn parse_smbclient_shares(output: &str) -> Vec<String> {
    let mut shares: Vec<String> = output
        .lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '|');
            let kind = parts.next()?;
            let name = parts.next()?.trim();
            (kind.eq_ignore_ascii_case("Disk") && !name.is_empty() && !name.ends_with('$'))
                .then(|| name.to_string())
        })
        .collect();
    shares.sort_by_key(|s| s.to_lowercase());
    shares.dedup();
    shares
}

/// Compartilhamento montado pelo GVfs (`smb-share:server=X,share=Y[,user=…]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GvfsShare {
    pub server: String,
    pub share: String,
    pub path: PathBuf,
}

pub fn parse_gvfs_share_dir(dir_name: &str) -> Option<(String, String)> {
    let spec = dir_name.strip_prefix("smb-share:")?;
    let mut server = None;
    let mut share = None;
    for pair in spec.split(',') {
        let (key, value) = pair.split_once('=')?;
        match key {
            "server" => server = Some(value.to_string()),
            "share" => share = Some(value.to_string()),
            _ => {}
        }
    }
    Some((server?, share?))
}

#[cfg(target_os = "linux")]
fn gvfs_dir() -> PathBuf {
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(runtime).join("gvfs");
    }
    // SAFETY: getuid não tem pré-condições e nunca falha.
    let uid = unsafe { libc::getuid() };
    PathBuf::from(format!("/run/user/{uid}/gvfs"))
}

#[cfg(target_os = "linux")]
fn gvfs_shares() -> Vec<GvfsShare> {
    let Ok(read_dir) = std::fs::read_dir(gvfs_dir()) else {
        return Vec::new();
    };
    let mut shares: Vec<GvfsShare> = read_dir
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let (server, share) = parse_gvfs_share_dir(&name)?;
            Some(GvfsShare {
                server,
                share,
                path: entry.path(),
            })
        })
        .collect();
    shares.sort_by(|a, b| (&a.server, &a.share).cmp(&(&b.server, &b.share)));
    shares
}

/// Decodifica escapes octais de `/proc/mounts` (`\040` = espaço).
fn decode_mount_escapes(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 4 <= bytes.len() {
            let digits = &bytes[i + 1..i + 4];
            if digits.iter().all(|d| (b'0'..=b'7').contains(d)) {
                let code = digits
                    .iter()
                    .fold(0u16, |acc, d| acc * 8 + u16::from(d - b'0'));
                if let Ok(byte) = u8::try_from(code) {
                    out.push(byte);
                    i += 4;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Montagens de rede do kernel (`cifs`, `smb3`, `nfs`, `sshfs`) em `/proc/mounts`.
/// Devolve `(origem, ponto de montagem, tipo)`.
pub fn parse_network_mounts(proc_mounts: &str) -> Vec<(String, String, String)> {
    proc_mounts
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let source = decode_mount_escapes(fields.next()?);
            let target = decode_mount_escapes(fields.next()?);
            let fstype = fields.next()?.to_string();
            matches!(
                fstype.as_str(),
                "cifs" | "smb3" | "smbfs" | "nfs" | "nfs4" | "fuse.sshfs"
            )
            .then_some((source, target, fstype))
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn kernel_network_mounts() -> Vec<(String, String, String)> {
    std::fs::read_to_string("/proc/mounts")
        .map(|content| parse_network_mounts(&content))
        .unwrap_or_default()
}

#[cfg(target_os = "linux")]
struct HostCache {
    fetched_at: Option<Instant>,
    hosts: Vec<DiscoveredHost>,
}

#[cfg(target_os = "linux")]
fn host_cache() -> &'static Mutex<HostCache> {
    static CACHE: OnceLock<Mutex<HostCache>> = OnceLock::new();
    CACHE.get_or_init(|| {
        Mutex::new(HostCache {
            fetched_at: None,
            hosts: Vec::new(),
        })
    })
}

#[cfg(target_os = "linux")]
fn discover_hosts(force: bool) -> Vec<DiscoveredHost> {
    if !force {
        if let Ok(guard) = host_cache().lock() {
            if guard
                .fetched_at
                .is_some_and(|at| at.elapsed() < HOST_CACHE_TTL)
            {
                return guard.hosts.clone();
            }
        }
    }

    let mut hosts = run_with_timeout("avahi-browse", &["-rtp", "_smb._tcp"], DISCOVERY_TIMEOUT)
        .map(|(_, out)| parse_avahi_browse(&out))
        .unwrap_or_default();

    // Servidores já montados também contam, mesmo sem anúncio mDNS.
    let mut extra: Vec<String> = gvfs_shares().into_iter().map(|s| s.server).collect();
    for (source, _, fstype) in kernel_network_mounts() {
        if fstype.starts_with("cifs") || fstype.starts_with("smb") {
            if let Some(server) = source.trim_start_matches('/').split('/').next() {
                extra.push(server.to_string());
            }
        }
    }
    for server in extra {
        let known = hosts.iter().any(|h| {
            h.name.eq_ignore_ascii_case(&server)
                || h.address.as_deref() == Some(server.as_str())
                || h.hostname
                    .as_deref()
                    .is_some_and(|n| n.eq_ignore_ascii_case(&server))
        });
        if !known && !server.is_empty() {
            let is_ip = server.parse::<std::net::IpAddr>().is_ok();
            hosts.push(DiscoveredHost {
                name: server.clone(),
                hostname: None,
                address: is_ip.then_some(server),
            });
        }
    }

    if let Ok(mut guard) = host_cache().lock() {
        guard.fetched_at = Some(Instant::now());
        guard.hosts = hosts.clone();
    }
    hosts
}

#[cfg(target_os = "linux")]
fn cached_hosts() -> Vec<DiscoveredHost> {
    host_cache()
        .lock()
        .map(|guard| guard.hosts.clone())
        .unwrap_or_default()
}

#[cfg(target_os = "linux")]
fn find_host<'a>(hosts: &'a [DiscoveredHost], key: &str) -> Option<&'a DiscoveredHost> {
    hosts.iter().find(|h| {
        h.name.eq_ignore_ascii_case(key)
            || h.hostname
                .as_deref()
                .is_some_and(|n| n.eq_ignore_ascii_case(key))
            || h.address.as_deref() == Some(key)
    })
}

/// Endereço IP de um servidor: o próprio valor se já for IP, o cache mDNS ou o
/// resolvedor do sistema (preferindo IPv4).
#[cfg(target_os = "linux")]
fn resolve_address(host: &str) -> Option<String> {
    if host.parse::<std::net::IpAddr>().is_ok() {
        return Some(host.to_string());
    }
    let from_cache =
        |hosts: &[DiscoveredHost]| find_host(hosts, host).and_then(|h| h.address.clone());
    if let Some(addr) = from_cache(&cached_hosts()) {
        return Some(addr);
    }
    if let Some(addr) = from_cache(&discover_hosts(false)) {
        return Some(addr);
    }
    use std::net::ToSocketAddrs;
    let addrs: Vec<std::net::SocketAddr> = (host, 445).to_socket_addrs().ok()?.collect();
    addrs
        .iter()
        .find(|a| a.is_ipv4())
        .or_else(|| addrs.first())
        .map(|a| a.ip().to_string())
}

/// Nome amigável de um servidor a partir do IP/nome usado na montagem.
#[cfg(target_os = "linux")]
fn display_host(server: &str) -> String {
    find_host(&cached_hosts(), server)
        .map(|h| h.name.clone())
        .unwrap_or_else(|| server.to_string())
}

/// Nomes de compartilhamento como o servidor os anuncia: o GVfs grava o diretório
/// em minúsculas (`share=publico`), e a interface deve mostrar `Publico`.
#[cfg(target_os = "linux")]
fn known_share_names() -> &'static Mutex<Vec<String>> {
    static NAMES: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
    NAMES.get_or_init(|| Mutex::new(Vec::new()))
}

#[cfg(target_os = "linux")]
fn display_share(share: &str) -> String {
    known_share_names()
        .lock()
        .ok()
        .and_then(|names| {
            names
                .iter()
                .find(|n| n.eq_ignore_ascii_case(share))
                .cloned()
        })
        .unwrap_or_else(|| share.to_string())
}

/// Chaves de um servidor para achar credenciais: o nome como veio, o nome
/// anunciado, o nome mDNS e o IP. A primeira é a usada para gravar (nome
/// anunciado quando conhecido), assim `DC` e `192.168.1.125` acham a mesma senha.
#[cfg(target_os = "linux")]
fn host_keys(host: &str) -> Vec<String> {
    let mut hosts = cached_hosts();
    if find_host(&hosts, host).is_none() {
        hosts = discover_hosts(false);
    }
    let mut keys = Vec::new();
    if let Some(known) = find_host(&hosts, host) {
        keys.push(known.name.to_lowercase());
        keys.extend(known.hostname.iter().map(|h| h.to_lowercase()));
        keys.extend(known.address.iter().cloned());
    }
    keys.push(host.to_lowercase());
    if let Some(address) = resolve_address(host) {
        keys.push(address);
    }
    let mut unique: Vec<String> = Vec::new();
    for key in keys {
        if !key.is_empty() && !unique.contains(&key) {
            unique.push(key);
        }
    }
    unique
}

/// Respostas do `smbclient` que indicam falta de permissão (e não servidor fora do ar).
#[cfg(target_os = "linux")]
fn smbclient_denied(output: &str) -> bool {
    [
        "NT_STATUS_ACCESS_DENIED",
        "NT_STATUS_LOGON_FAILURE",
        "NT_STATUS_WRONG_PASSWORD",
        "NT_STATUS_ACCOUNT_",
        "NT_STATUS_PASSWORD_",
    ]
    .iter()
    .any(|code| output.contains(code))
}

/// `smbclient -L`: anônimo ou com credencial. A senha vai pela variável
/// `PASSWD` (lida pelo próprio smbclient), nunca pela linha de comando.
#[cfg(target_os = "linux")]
fn smbclient_shares(
    address: &str,
    credential: Option<&credentials::SmbCredential>,
) -> (Vec<String>, bool) {
    let target = format!("//{address}");
    let output = match credential {
        Some(cred) => {
            let mut args = vec!["-L", target.as_str(), "-g"];
            if !cred.domain.is_empty() {
                args.extend(["-W", cred.domain.as_str()]);
            }
            run_command(
                "smbclient",
                &args,
                &[
                    ("USER", cred.username.as_str()),
                    ("PASSWD", cred.password.as_str()),
                ],
                None,
                SHARE_LIST_TIMEOUT,
            )
        }
        None => run_command(
            "smbclient",
            &["-L", &target, "-N", "-g"],
            &[],
            None,
            SHARE_LIST_TIMEOUT,
        ),
    };
    match output {
        Some(out) => {
            let denied = smbclient_denied(&out.stdout) || smbclient_denied(&out.stderr);
            (parse_smbclient_shares(&out.stdout), denied)
        }
        None => (Vec::new(), false),
    }
}

#[cfg(target_os = "linux")]
fn list_shares(host: &str) -> Result<Vec<String>, String> {
    let address = resolve_address(host).unwrap_or_else(|| host.to_string());
    let (mut shares, mut denied) = smbclient_shares(&address, None);

    let mut saved = None;
    if shares.is_empty() {
        saved = credentials::lookup(&host_keys(host), None);
        if let Some(cred) = saved.as_ref() {
            let (with_login, login_denied) = smbclient_shares(&address, Some(cred));
            shares = with_login;
            denied = login_denied;
        }
    }

    if shares.is_empty() {
        let uri = format!("smb://{address}/");
        shares = run_with_timeout("gio", &["list", &uri], SHARE_LIST_TIMEOUT)
            .map(|(_, out)| {
                let mut names: Vec<String> = out
                    .lines()
                    .map(str::trim)
                    .filter(|n| !n.is_empty() && !n.ends_with('$'))
                    .map(str::to_string)
                    .collect();
                names.sort_by_key(|n| n.to_lowercase());
                names
            })
            .unwrap_or_default();
    }

    if let Ok(mut names) = known_share_names().lock() {
        for share in &shares {
            if !names.iter().any(|n| n == share) {
                names.push(share.clone());
            }
        }
    }

    if shares.is_empty() {
        if denied {
            return Err(auth_request(host, None, saved.as_ref()));
        }
        return Err(format!(
            "Nenhum compartilhamento acessível em {host}. O servidor pode estar fora do ar \
             ou faltar o pacote smbclient/gvfs-smb."
        ));
    }
    Ok(shares)
}

#[cfg(target_os = "linux")]
fn find_mounted_share(server_keys: &[&str], share: &str) -> Option<PathBuf> {
    if let Some(found) = gvfs_shares().into_iter().find(|s| {
        s.share.eq_ignore_ascii_case(share)
            && server_keys.iter().any(|k| s.server.eq_ignore_ascii_case(k))
    }) {
        return Some(found.path);
    }
    kernel_network_mounts()
        .into_iter()
        .find(|(source, _, _)| {
            let mut parts = source.trim_start_matches('/').split('/');
            let server = parts.next().unwrap_or_default();
            let mounted_share = parts.next().unwrap_or_default();
            mounted_share.eq_ignore_ascii_case(share)
                && server_keys.iter().any(|k| server.eq_ignore_ascii_case(k))
        })
        .map(|(_, target, _)| PathBuf::from(target))
}

#[cfg(target_os = "linux")]
enum MountFailure {
    /// O servidor pediu ou recusou usuário e senha.
    Auth,
    Other(String),
}

/// Classifica a saída de um `gio mount` que falhou. Com credencial, o gio repete a
/// pergunta quando a senha é recusada e desiste no EOF da entrada.
#[cfg(target_os = "linux")]
fn classify_mount_failure(stdout: &str, stderr: &str, with_credential: bool) -> MountFailure {
    let prompts = stdout.matches("Password:").count() + stdout.matches("User [").count();
    if (with_credential && prompts > 2) || (!with_credential && prompts > 0) {
        return MountFailure::Auth;
    }
    let lower = stderr.to_lowercase();
    let auth_markers = [
        "denied",
        "permission",
        "password",
        "authentication",
        "logon",
        "cancel",
        "abort",
    ];
    if auth_markers.iter().any(|m| lower.contains(m)) {
        return MountFailure::Auth;
    }
    let detail = stderr
        .lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty())
        .unwrap_or("o servidor não respondeu")
        .trim_start_matches("gio: ")
        .to_string();
    MountFailure::Other(detail)
}

/// Monta pelo IP (o GVfs não resolve `.local`), anônimo ou com credencial
/// respondida pela entrada padrão: usuário, domínio e senha, nessa ordem.
#[cfg(target_os = "linux")]
fn try_mount(
    host: &str,
    share: &str,
    credential: Option<&credentials::SmbCredential>,
) -> Result<PathBuf, MountFailure> {
    let address = resolve_address(host);
    let mut keys: Vec<&str> = vec![host];
    if let Some(addr) = address.as_deref() {
        keys.push(addr);
    }
    let hosts = cached_hosts();
    if let Some(known) = find_host(&hosts, host) {
        keys.push(known.name.as_str());
        if let Some(hostname) = known.hostname.as_deref() {
            keys.push(hostname);
        }
    }
    if let Some(path) = find_mounted_share(&keys, share) {
        return Ok(path);
    }

    let target = address.as_deref().unwrap_or(host);
    let uri = format!("smb://{target}/{share}");
    let output = match credential {
        Some(cred) => run_command(
            "gio",
            &["mount", &uri],
            &[],
            Some(format!(
                "{}\n{}\n{}\n",
                cred.username, cred.domain, cred.password
            )),
            MOUNT_TIMEOUT,
        ),
        None => run_command("gio", &["mount", "-a", &uri], &[], None, MOUNT_TIMEOUT),
    };
    let Some(output) = output else {
        return Err(MountFailure::Other(
            "o utilitário `gio` (GVfs) não está instalado".to_string(),
        ));
    };
    if let Some(path) = find_mounted_share(&keys, share) {
        return Ok(path);
    }
    if output.success {
        return Err(MountFailure::Other(
            "a montagem terminou, mas a pasta não apareceu no GVfs".to_string(),
        ));
    }
    Err(classify_mount_failure(
        &output.stdout,
        &output.stderr,
        credential.is_some(),
    ))
}

/// Garante o compartilhamento montado e devolve a pasta local correspondente.
/// Usa a credencial salva quando há; sem ela, tenta anônimo. Se o servidor
/// exigir senha, devolve o pedido de credencial ([`AUTH_REQUIRED_PREFIX`]).
#[cfg(target_os = "linux")]
fn mount_share(host: &str, share: &str) -> Result<PathBuf, String> {
    let saved = credentials::lookup(&host_keys(host), Some(share));
    match try_mount(host, share, saved.as_ref()) {
        Ok(path) => Ok(path),
        Err(MountFailure::Auth) => Err(auth_request(host, Some(share), saved.as_ref())),
        Err(MountFailure::Other(detail)) => Err(format!(
            "Não foi possível abrir \\\\{host}\\{share}: {detail}."
        )),
    }
}

/// Valida o texto digitado: as respostas vão linha a linha para o `gio`.
#[cfg(target_os = "linux")]
fn sanitize_login_field(value: Option<String>, label: &str) -> Result<String, String> {
    let value = value.unwrap_or_default();
    if value.contains(['\n', '\r', '\0']) {
        return Err(format!("O campo {label} não pode ter quebra de linha."));
    }
    Ok(value)
}

#[cfg(target_os = "linux")]
fn login_sync(
    path: &str,
    username: Option<String>,
    domain: Option<String>,
    password: Option<String>,
    remember: bool,
) -> Result<NetworkLoginOutcome, String> {
    let uri = parse_smb_uri(path).ok_or_else(|| format!("Endereço de rede inválido: {path}"))?;
    let host = uri
        .host
        .ok_or_else(|| "Escolha um servidor antes de entrar.".to_string())?;
    let username = sanitize_login_field(username, "usuário")?
        .trim()
        .to_string();
    if username.is_empty() {
        return Err("Informe o usuário.".to_string());
    }
    let credential = credentials::SmbCredential {
        username,
        domain: sanitize_login_field(domain, "domínio")?.trim().to_string(),
        password: sanitize_login_field(password, "senha")?,
    };
    let rejected =
        || format!("O servidor {host} recusou o usuário ou a senha. Confira e tente de novo.");

    let target = match uri.share.as_deref() {
        Some(share) => match try_mount(&host, share, Some(&credential)) {
            Ok(_) => share_uri(&host, share),
            Err(MountFailure::Auth) => return Err(rejected()),
            Err(MountFailure::Other(detail)) => {
                return Err(format!(
                    "Não foi possível abrir \\\\{host}\\{share}: {detail}."
                ))
            }
        },
        None => {
            let address = resolve_address(&host).unwrap_or_else(|| host.clone());
            let (shares, denied) = smbclient_shares(&address, Some(&credential));
            if shares.is_empty() {
                return Err(if denied {
                    rejected()
                } else {
                    format!("Nenhum compartilhamento acessível em {host} com esse usuário.")
                });
            }
            host_uri(&host)
        }
    };

    let keys = host_keys(&host);
    let primary = keys.first().cloned().unwrap_or_else(|| host.to_lowercase());
    let (remembered, note) =
        match credentials::store(&primary, uri.share.as_deref(), &credential, remember) {
            Ok(saved) => (saved, None),
            Err(error) => (
                false,
                Some(format!(
                    "Conectado, mas o cofre de senhas do sistema não aceitou guardar a senha \
                     ({error}). Ela vale até fechar o Pulse."
                )),
            ),
        };
    Ok(NetworkLoginOutcome {
        path: target,
        remembered,
        note,
    })
}

#[cfg(target_os = "linux")]
fn forget_sync(path: &str) -> Result<bool, String> {
    let uri = parse_smb_uri(path).ok_or_else(|| format!("Endereço de rede inválido: {path}"))?;
    let host = uri
        .host
        .ok_or_else(|| "Escolha um servidor ou compartilhamento.".to_string())?;
    Ok(credentials::forget(&host_keys(&host), uri.share.as_deref()))
}

/// Breadcrumbs e pasta-pai "de rede" para caminhos dentro de um compartilhamento
/// montado pelo GVfs: `Rede › DC › Publico › Scanner` em vez de
/// `/run/user/1000/gvfs/smb-share:server=…`.
#[cfg(target_os = "linux")]
pub fn network_breadcrumbs(path: &Path) -> Option<(Vec<BreadcrumbSegment>, Option<String>)> {
    let base = gvfs_dir();
    let relative = path.strip_prefix(&base).ok()?;
    let mut components = relative.components();
    let share_dir = components
        .next()?
        .as_os_str()
        .to_string_lossy()
        .into_owned();
    let (server, share) = parse_gvfs_share_dir(&share_dir)?;
    let host = display_host(&server);
    let share = display_share(&share);
    let share_root = base.join(&share_dir);

    let mut crumbs = vec![root_crumb(), host_crumb(&host)];
    crumbs.push(BreadcrumbSegment {
        name: share.clone(),
        path: share_root.to_string_lossy().into_owned(),
    });
    let mut acc = share_root.clone();
    for comp in components {
        acc.push(comp.as_os_str());
        crumbs.push(BreadcrumbSegment {
            name: comp.as_os_str().to_string_lossy().into_owned(),
            path: acc.to_string_lossy().into_owned(),
        });
    }
    let parent = if path == share_root {
        Some(host_uri(&host))
    } else {
        path.parent().map(|p| p.to_string_lossy().into_owned())
    };
    Some((crumbs, parent))
}

#[cfg(not(target_os = "linux"))]
pub fn network_breadcrumbs(_path: &Path) -> Option<(Vec<BreadcrumbSegment>, Option<String>)> {
    None
}

/// Caminho dentro de um compartilhamento GVfs que deixou de existir (montagem
/// expirou, reinício da sessão): remonta e devolve o caminho atualizado. Mantém
/// fixados e histórico funcionando. `None` quando o caminho não é de rede.
#[cfg(target_os = "linux")]
pub fn remount_if_needed(path: &Path) -> Option<Result<PathBuf, String>> {
    let relative = path.strip_prefix(gvfs_dir()).ok()?;
    if path.exists() {
        return None;
    }
    let mut components = relative.components();
    let share_dir = components
        .next()?
        .as_os_str()
        .to_string_lossy()
        .into_owned();
    let (server, share) = parse_gvfs_share_dir(&share_dir)?;
    Some(mount_share(&server, &share).map(|mut local| {
        for comp in components {
            local.push(comp.as_os_str());
        }
        local
    }))
}

#[cfg(not(target_os = "linux"))]
pub fn remount_if_needed(_path: &Path) -> Option<Result<PathBuf, String>> {
    None
}

/// Nome amigável para fixar a raiz de um compartilhamento GVfs.
pub fn friendly_share_name(dir_name: &str) -> Option<String> {
    let (_, share) = parse_gvfs_share_dir(dir_name)?;
    #[cfg(target_os = "linux")]
    let share = display_share(&share);
    Some(share)
}

// ============================================================================
// Resolução de caminhos `smb://`
// ============================================================================

pub fn resolve(raw: &str) -> Result<NetworkTarget, String> {
    let uri = parse_smb_uri(raw).ok_or_else(|| format!("Endereço de rede inválido: {raw}"))?;
    resolve_uri(uri)
}

#[cfg(target_os = "linux")]
fn resolve_uri(uri: SmbUri) -> Result<NetworkTarget, String> {
    match (uri.host, uri.share) {
        (None, _) => {
            let entries = discover_hosts(false)
                .iter()
                .map(|h| virtual_dir_entry(&h.name, host_uri(&h.name)))
                .collect();
            Ok(NetworkTarget::Virtual {
                path: NETWORK_ROOT.to_string(),
                parent: None,
                breadcrumbs: vec![root_crumb()],
                entries,
            })
        }
        (Some(host), None) => {
            let entries = list_shares(&host)?
                .iter()
                .map(|share| virtual_dir_entry(share, share_uri(&host, share)))
                .collect();
            Ok(NetworkTarget::Virtual {
                path: host_uri(&host),
                parent: Some(NETWORK_ROOT.to_string()),
                breadcrumbs: vec![root_crumb(), host_crumb(&host)],
                entries,
            })
        }
        (Some(host), Some(share)) => {
            let mut local = mount_share(&host, &share)?;
            for part in uri.rest {
                local.push(part);
            }
            Ok(NetworkTarget::Local(local))
        }
    }
}

#[cfg(windows)]
fn resolve_uri(uri: SmbUri) -> Result<NetworkTarget, String> {
    match (uri.host, uri.share) {
        (None, _) => Ok(NetworkTarget::Virtual {
            path: NETWORK_ROOT.to_string(),
            parent: None,
            breadcrumbs: vec![root_crumb()],
            entries: Vec::new(),
        }),
        (Some(host), None) => Err(format!(
            "A lista de compartilhamentos não está disponível no Windows nesta versão. \
             Digite \\\\{host}\\<compartilhamento> na barra de caminho."
        )),
        (Some(host), Some(share)) => {
            let share_root = format!("\\\\{host}\\{share}");
            if let Err(error) = std::fs::read_dir(&share_root) {
                if let Some(request) = windows_auth_request(&host, &share, &error) {
                    return Err(request);
                }
            }
            let mut unc = share_root;
            for part in uri.rest {
                unc.push('\\');
                unc.push_str(&part);
            }
            Ok(NetworkTarget::Local(PathBuf::from(unc)))
        }
    }
}

/// Erros do Windows que pedem outra credencial: acesso negado, senha inválida,
/// não autenticado e convidado bloqueado.
#[cfg(windows)]
fn windows_auth_request(host: &str, share: &str, error: &std::io::Error) -> Option<String> {
    const AUTH_ERRORS: [i32; 5] = [5, 86, 1244, 1272, 1326];
    if !error
        .raw_os_error()
        .is_some_and(|code| AUTH_ERRORS.contains(&code))
    {
        return None;
    }
    Some(auth_required_error(&NetworkAuthRequest {
        path: format!("smb://{host}/{share}"),
        host: host.to_string(),
        share: Some(share.to_string()),
        mode: "native".to_string(),
        message: format!("\\\\{host}\\{share} exige usuário e senha."),
        saved_rejected: false,
        username: None,
        domain: None,
    }))
}

/// Caminho local cuja leitura falhou: no Windows, um `\\servidor\compartilhamento`
/// negado vira pedido de credencial; nos demais casos, `None`.
#[cfg(windows)]
pub fn auth_request_for_local(path: &Path, error: &std::io::Error) -> Option<String> {
    let text = path.to_string_lossy();
    let rest = text.strip_prefix("\\\\")?;
    if rest.starts_with("?\\") || rest.starts_with(".\\") {
        return None;
    }
    let mut parts = rest.split('\\').filter(|p| !p.is_empty());
    let host = parts.next()?;
    let share = parts.next()?;
    windows_auth_request(host, share, error)
}

#[cfg(not(windows))]
pub fn auth_request_for_local(_path: &Path, _error: &std::io::Error) -> Option<String> {
    None
}

/// Conecta `\\host\share` pedindo a credencial pela janela padrão do Windows
/// ("Segurança do Windows", com "Lembrar minhas credenciais"): o Pulse nunca vê
/// a senha, e o Gerenciador de Credenciais guarda quando o usuário marca.
#[cfg(windows)]
fn login_windows(hwnd: Option<isize>, path: &str) -> Result<NetworkLoginOutcome, String> {
    use windows_sys::Win32::NetworkManagement::WNet::{
        WNetAddConnection3W, CONNECT_INTERACTIVE, CONNECT_PROMPT, NETRESOURCEW, RESOURCETYPE_DISK,
    };

    let uri = parse_smb_uri(path).ok_or_else(|| format!("Endereço de rede inválido: {path}"))?;
    let (Some(host), Some(share)) = (uri.host, uri.share) else {
        return Err(
            "No Windows, informe o compartilhamento: \\\\servidor\\compartilhamento.".to_string(),
        );
    };
    let remote = format!("\\\\{host}\\{share}");
    let mut remote_wide: Vec<u16> = remote.encode_utf16().chain(std::iter::once(0)).collect();
    let resource = NETRESOURCEW {
        dwType: RESOURCETYPE_DISK,
        lpRemoteName: remote_wide.as_mut_ptr(),
        ..Default::default()
    };
    let owner = hwnd.map_or(std::ptr::null_mut(), |h| h as *mut core::ffi::c_void);
    // SAFETY: `resource` e `remote_wide` vivem até o fim da chamada; senha e
    // usuário nulos fazem o Windows pedir a credencial na própria janela.
    let code = unsafe {
        WNetAddConnection3W(
            owner,
            &resource,
            std::ptr::null(),
            std::ptr::null(),
            CONNECT_INTERACTIVE | CONNECT_PROMPT,
        )
    };
    match code {
        0 => Ok(NetworkLoginOutcome {
            path: format!("smb://{host}/{share}"),
            remembered: false,
            note: Some(
                "Conectado. Se você marcou \"Lembrar minhas credenciais\", o Windows guarda a \
                 senha no Gerenciador de Credenciais."
                    .to_string(),
            ),
        }),
        1223 => Err("Login cancelado.".to_string()),
        86 | 1326 => Err(format!(
            "O servidor {host} recusou o usuário ou a senha. Confira e tente de novo."
        )),
        1219 => Err(format!(
            "O Windows já tem uma conexão com {host} usando outro usuário. Desconecte-a \
             (net use) ou use o mesmo usuário."
        )),
        other => Err(format!(
            "O Windows não conseguiu conectar {remote} (código {other})."
        )),
    }
}

#[cfg(all(not(windows), not(target_os = "linux")))]
fn resolve_uri(_uri: SmbUri) -> Result<NetworkTarget, String> {
    Err("A navegação por servidores SMB está disponível apenas no Linux e no Windows nesta versão. \
         Monte o compartilhamento pelo sistema e abra-o em /Volumes."
        .to_string())
}

// ============================================================================
// Visão geral da rede (barra lateral)
// ============================================================================

#[cfg(target_os = "linux")]
pub fn overview(_drives: &[ExplorerDrive], refresh: bool) -> NetworkOverview {
    let tools_present = ["avahi-browse", "smbclient", "gio"].iter().any(|tool| {
        run_with_timeout("which", &[tool], Duration::from_secs(2)).is_some_and(|(ok, _)| ok)
    });

    let hosts = discover_hosts(refresh);
    let mut locations: Vec<NetworkLocation> = hosts
        .iter()
        .map(|h| NetworkLocation {
            path: host_uri(&h.name),
            label: h.name.clone(),
            kind: "host".to_string(),
            detail: h.address.clone().or_else(|| h.hostname.clone()),
        })
        .collect();

    for share in gvfs_shares() {
        locations.push(NetworkLocation {
            path: share.path.to_string_lossy().into_owned(),
            label: display_share(&share.share),
            kind: "share".to_string(),
            detail: Some(format!("em {}", display_host(&share.server))),
        });
    }
    for (source, target, fstype) in kernel_network_mounts() {
        let label = Path::new(&target)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| target.clone());
        locations.push(NetworkLocation {
            path: target,
            label,
            kind: "mount".to_string(),
            detail: Some(format!("{source} ({fstype})")),
        });
    }

    NetworkOverview {
        discovery_available: tools_present,
        unavailable_reason: (!tools_present).then(|| {
            "Descoberta indisponível: instale avahi, smbclient ou gvfs-smb para listar servidores da rede."
                .to_string()
        }),
        locations,
    }
}

#[cfg(not(target_os = "linux"))]
pub fn overview(drives: &[ExplorerDrive], _refresh: bool) -> NetworkOverview {
    let locations = drives
        .iter()
        .filter(|d| d.kind == "remote")
        .map(|d| NetworkLocation {
            path: d.path.clone(),
            label: d.label.clone(),
            kind: "mount".to_string(),
            detail: Some("Unidade de rede mapeada".to_string()),
        })
        .collect();
    NetworkOverview {
        discovery_available: false,
        unavailable_reason: Some(
            "Descoberta automática de servidores disponível apenas no Linux nesta versão. \
             Digite \\\\servidor\\compartilhamento na barra de caminho."
                .to_string(),
        ),
        locations,
    }
}

#[tauri::command]
pub async fn explorer_get_network(refresh: Option<bool>) -> Result<NetworkOverview, String> {
    let started = std::time::Instant::now();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let drives = crate::file_explorer::collect_drives_public();
        overview(&drives, refresh.unwrap_or(false))
    })
    .await
    .map_err(|e| e.to_string());
    crate::debug::record_result(
        "file_explorer_network",
        started.elapsed().as_millis(),
        &result,
        "Falha ao consultar locais de rede do explorador",
    );
    result
}

/// Entra em um servidor/compartilhamento que exigiu senha. No Linux recebe o que
/// o usuário digitou no Pulse; no Windows abre a janela de credenciais do sistema.
#[tauri::command]
pub async fn explorer_network_login(
    window: tauri::WebviewWindow,
    path: String,
    username: Option<String>,
    domain: Option<String>,
    password: Option<String>,
    remember: Option<bool>,
) -> Result<NetworkLoginOutcome, String> {
    let started = std::time::Instant::now();
    #[cfg(windows)]
    let hwnd = window.hwnd().ok().map(|h| h.0 as isize);
    #[cfg(not(windows))]
    let _ = &window;
    let result = tauri::async_runtime::spawn_blocking(move || {
        #[cfg(target_os = "linux")]
        {
            login_sync(&path, username, domain, password, remember.unwrap_or(true))
        }
        #[cfg(windows)]
        {
            let _ = (username, domain, password, remember);
            login_windows(hwnd, &path)
        }
        #[cfg(all(not(windows), not(target_os = "linux")))]
        {
            let _ = (path, username, domain, password, remember);
            Err::<NetworkLoginOutcome, String>(
                "Login em compartilhamentos disponível apenas no Linux e no Windows nesta versão."
                    .to_string(),
            )
        }
    })
    .await
    .map_err(|e| e.to_string())
    .and_then(|r| r);
    crate::debug::record_result(
        "file_explorer_network_login",
        started.elapsed().as_millis(),
        &result,
        "Falha ao entrar no compartilhamento de rede",
    );
    result
}

/// Esquece a senha salva de um servidor/compartilhamento. Devolve se havia uma.
#[tauri::command]
pub async fn explorer_network_forget(path: String) -> Result<bool, String> {
    let started = std::time::Instant::now();
    let result = tauri::async_runtime::spawn_blocking(move || {
        #[cfg(target_os = "linux")]
        {
            forget_sync(&path)
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = path;
            Err::<bool, String>(
                "No Windows, as senhas de rede ficam no Gerenciador de Credenciais \
                 (Painel de Controle › Gerenciador de Credenciais › Credenciais do Windows)."
                    .to_string(),
            )
        }
    })
    .await
    .map_err(|e| e.to_string())
    .and_then(|r| r);
    crate::debug::record_result(
        "file_explorer_network_forget",
        started.elapsed().as_millis(),
        &result,
        "Falha ao esquecer a senha de rede",
    );
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_smb_uris_and_rejects_traversal() {
        assert_eq!(
            parse_smb_uri("smb://"),
            Some(SmbUri {
                host: None,
                share: None,
                rest: vec![]
            })
        );
        assert_eq!(
            parse_smb_uri("SMB:"),
            Some(SmbUri {
                host: None,
                share: None,
                rest: vec![]
            })
        );
        let uri = parse_smb_uri("smb://DC/Publico/Scanner/2026").unwrap();
        assert_eq!(uri.host.as_deref(), Some("DC"));
        assert_eq!(uri.share.as_deref(), Some("Publico"));
        assert_eq!(uri.rest, vec!["Scanner", "2026"]);
        assert_eq!(parse_smb_uri("smb://DC/Publico/../x"), None);
        assert_eq!(parse_smb_uri("/home/user"), None);
        assert!(is_network_uri(" smb://dc "));
        assert!(!is_network_uri("C:\\"));
        assert!(!is_network_uri("ã"));
    }

    #[test]
    fn parses_avahi_output_preferring_ipv4() {
        let out = "+;wlp0s20f3;IPv6;DC;Microsoft Windows Network;local\n\
                   +;wlp0s20f3;IPv4;DC;Microsoft Windows Network;local\n\
                   =;wlp0s20f3;IPv6;DC;Microsoft Windows Network;local;dc.local;fe80::1;445;\n\
                   =;wlp0s20f3;IPv4;DC;Microsoft Windows Network;local;dc.local;192.168.1.125;445;\n\
                   =;eth0;IPv4;Sala\\032Reuniao;Microsoft Windows Network;local;sala.local;10.0.0.9;445;\n";
        let hosts = parse_avahi_browse(out);
        assert_eq!(hosts.len(), 2);
        assert_eq!(hosts[0].name, "DC");
        assert_eq!(hosts[0].hostname.as_deref(), Some("dc.local"));
        assert_eq!(hosts[0].address.as_deref(), Some("192.168.1.125"));
        assert_eq!(hosts[1].name, "Sala Reuniao");
    }

    #[test]
    fn parses_smbclient_disk_shares_without_admin_shares() {
        let out = "Disk|print$|Printer drivers\nDisk|Publico|Pasta publica\n\
                   Disk|Administrativo|Setor\nIPC|IPC$|IPC Service\nSMB1 disabled -- no workgroup available\n";
        assert_eq!(
            parse_smbclient_shares(out),
            vec!["Administrativo", "Publico"]
        );
    }

    #[test]
    fn parses_gvfs_dirs_and_network_mounts() {
        assert_eq!(
            parse_gvfs_share_dir("smb-share:server=192.168.1.125,share=publico"),
            Some(("192.168.1.125".to_string(), "publico".to_string()))
        );
        assert_eq!(
            parse_gvfs_share_dir("smb-share:domain=X,server=dc,share=rh,user=ana"),
            Some(("dc".to_string(), "rh".to_string()))
        );
        assert_eq!(parse_gvfs_share_dir("sftp:host=x"), None);
        let mounts = "/dev/nvme0n1p2 / ext4 rw 0 0\n\
                      //dc/Publico /mnt/rede\\040publica cifs rw 0 0\n\
                      srv:/export /mnt/nfs nfs4 rw 0 0\n";
        let parsed = parse_network_mounts(mounts);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].1, "/mnt/rede publica");
        assert_eq!(parsed[1].2, "nfs4");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn classifies_mount_failures_and_smbclient_denials() {
        // Anônimo recusado: o gio avisa no stderr.
        assert!(matches!(
            classify_mount_failure(
                "",
                "gio: smb://10.0.0.5/diretoria/: Anonymous access denied\n",
                false
            ),
            MountFailure::Auth
        ));
        // Senha errada: o gio pergunta de novo e desiste no EOF da entrada.
        let reprompt = "Authentication required\nUser [ana]: Domain [WORKGROUP]: Password: \n\
                        Authentication required\nUser [ana]: ";
        assert!(matches!(
            classify_mount_failure(reprompt, "", true),
            MountFailure::Auth
        ));
        // Uma rodada só de perguntas com credencial não é recusa por si.
        assert!(matches!(
            classify_mount_failure(
                "User [ana]: Domain [WORKGROUP]: Password: ",
                "gio: smb://10.0.0.5/x/: Host is down\n",
                true
            ),
            MountFailure::Other(detail) if detail.contains("Host is down")
        ));
        assert!(smbclient_denied(
            "session setup failed: NT_STATUS_LOGON_FAILURE"
        ));
        assert!(!smbclient_denied(
            "do_connect: Connection to 10.0.0.5 failed (Error NT_STATUS_HOST_UNREACHABLE)"
        ));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn auth_request_is_a_parseable_marker() {
        let previous = credentials::SmbCredential {
            username: "ana".to_string(),
            domain: "EMPRESA".to_string(),
            password: "segredo".to_string(),
        };
        let error = auth_request("DC", Some("Diretoria"), Some(&previous));
        let json = error.strip_prefix(AUTH_REQUIRED_PREFIX).expect("prefixo");
        let value: serde_json::Value = serde_json::from_str(json).expect("json");
        assert_eq!(value["path"], "smb://DC/Diretoria");
        assert_eq!(value["mode"], "form");
        assert_eq!(value["savedRejected"], true);
        assert_eq!(value["username"], "ana");
        assert_eq!(value["domain"], "EMPRESA");
        assert!(!error.contains("segredo"), "a senha nunca vai no pedido");
        assert_eq!(
            credentials::account("DC", Some("Diretoria")),
            "smb://dc/diretoria"
        );
    }
}
