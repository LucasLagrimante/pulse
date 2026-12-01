//! Atualização do Pulse no Linux e no macOS.
//!
//! - Linux AppImage (`APPIMAGE` definido e pasta gravável): baixa
//!   `Pulse_<versão>_amd64.AppImage` da GitHub Release oficial, valida o cabeçalho
//!   ELF e o `SHA-256` (quando publicado no manifesto), substitui o arquivo
//!   atomicamente via `rename` no mesmo diretório e relança o novo AppImage.
//! - Linux `.deb` (binário em `/usr/bin` e pacote `pulse` registrado no dpkg):
//!   baixa `Pulse_<versão>_amd64.deb` da GitHub Release oficial, exige o `SHA-256`
//!   do manifesto (o pacote é instalado como root), valida o formato `ar` do
//!   Debian, instala com `pkexec apt-get install` (janela de senha do polkit) e
//!   relança `/usr/bin/pulse-windows`. Senha cancelada vira aviso, não erro.
//! - Outros empacotamentos (rpm, AppImage em pasta somente leitura, `.deb` sem
//!   `pkexec`/SHA-256 no manifesto): apenas informa a nova versão com o link da
//!   GitHub Release.
//! - macOS: apenas informa a nova versão com o link da GitHub Release.
//!   // TODO(macos): validar em hardware.

#[cfg(target_os = "linux")]
use super::{current_version, now_ms, save_config, sha256_hex, UPDATED_RELAUNCH_ARG};
#[cfg(any(target_os = "linux", test))]
use super::{parse_semver, validate_sha256_hex, ALLOWED_URL_PREFIXES};
use super::{update_and_emit, ReleaseManifest, SelfUpdateConfig, SelfUpdateStatus};
#[cfg(target_os = "linux")]
use reqwest::blocking::Client;
use std::time::Instant;
#[cfg(target_os = "linux")]
use std::{
    env,
    io::Read,
    path::PathBuf,
    process::{Command, Stdio},
    time::Duration,
};
#[cfg(any(target_os = "linux", test))]
use std::{fs, os::unix::fs::PermissionsExt, path::Path};
use tauri::AppHandle;
#[cfg(target_os = "linux")]
use tauri::Manager;

const RELEASE_TAG_BASE_URL: &str = "https://github.com/LucasLagrimante/pulse/releases/tag/v";
#[cfg(any(target_os = "linux", test))]
const GITHUB_RELEASE_DOWNLOAD_BASE: &str =
    "https://github.com/LucasLagrimante/pulse/releases/download";

#[cfg(target_os = "linux")]
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(180);
#[cfg(any(target_os = "linux", test))]
const MIN_APPIMAGE_BYTES: usize = 512 * 1024;
#[cfg(any(target_os = "linux", test))]
const MAX_APPIMAGE_BYTES: usize = 250 * 1024 * 1024;
#[cfg(any(target_os = "linux", test))]
const MIN_DEB_BYTES: usize = 512 * 1024;
#[cfg(any(target_os = "linux", test))]
const MAX_DEB_BYTES: usize = 120 * 1024 * 1024;
/// Todo `.deb` é um arquivo `ar` cujo primeiro membro é `debian-binary`.
#[cfg(any(target_os = "linux", test))]
const DEB_MAGIC: &[u8] = b"!<arch>\ndebian-binary";

#[cfg(target_os = "linux")]
const DEB_PACKAGE_NAME: &str = "pulse";
#[cfg(target_os = "linux")]
const DEB_INSTALLED_BINARY: &str = "/usr/bin/pulse-windows";
/// Caminhos fixos (nunca `PATH`): o que roda via `pkexec` roda como root, e um
/// `apt-get` falso em `~/.local/bin` não pode ser o escolhido.
#[cfg(target_os = "linux")]
const PKEXEC_CANDIDATES: [&str; 2] = ["/usr/bin/pkexec", "/bin/pkexec"];
#[cfg(target_os = "linux")]
const APT_GET_CANDIDATES: [&str; 2] = ["/usr/bin/apt-get", "/bin/apt-get"];
#[cfg(target_os = "linux")]
const ENV_CANDIDATES: [&str; 2] = ["/usr/bin/env", "/bin/env"];
/// A janela de senha espera o usuário; o apt depois leva segundos.
#[cfg(target_os = "linux")]
const DEB_INSTALL_TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// URL oficial da página da release para atualização manual.
pub(super) fn release_page_url(version: &str) -> String {
    let clean = version.trim().trim_start_matches(['v', 'V']);
    format!("{RELEASE_TAG_BASE_URL}{clean}")
}

/// Tamanho formatado do artefato correspondente à plataforma atual.
/// Nunca reaproveita o tamanho do instalador `.exe` do Windows.
pub(super) fn release_size_formatted(manifest: &ReleaseManifest) -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        let linux = manifest.linux.as_ref()?;
        if detect_appimage_path().is_some() {
            linux
                .appimage
                .as_ref()
                .and_then(|asset| asset.size_formatted.clone())
        } else {
            linux
                .deb
                .as_ref()
                .and_then(|asset| asset.size_formatted.clone())
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = manifest;
        None
    }
}

/// Escolhe a URL e o SHA-256 opcional do AppImage a partir do manifesto.
///
/// Se `manifest.linux.appimage` estiver presente, valida a URL contra a lista
/// oficial e o SHA-256 (se publicado). Caso o manifesto só contenha a seção
/// Windows, deriva a URL canônica da GitHub Release (`Pulse_<ver>_amd64.AppImage`).
#[cfg(any(target_os = "linux", test))]
pub(super) fn select_and_validate_appimage_asset(
    manifest: &ReleaseManifest,
    remote_version: &str,
) -> Result<(String, Option<String>), String> {
    if let Some(asset) = manifest.linux.as_ref().and_then(|l| l.appimage.as_ref()) {
        let candidate = asset
            .asset_url
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| asset.url.as_deref().filter(|s| !s.trim().is_empty()));
        if let Some(url) = candidate.map(str::trim) {
            if !ALLOWED_URL_PREFIXES
                .iter()
                .any(|prefix| url.starts_with(prefix))
            {
                return Err(
                    "A URL do AppImage no manifesto não pertence ao repositório ou domínio oficial do Pulse."
                        .to_owned(),
                );
            }
            if !url.ends_with(".AppImage")
                || url.contains('"')
                || url.contains('\'')
                || url.chars().any(char::is_whitespace)
            {
                return Err("A URL do AppImage no manifesto tem formato inválido.".to_owned());
            }
            let sha = if asset.sha256.trim().is_empty() {
                None
            } else {
                Some(validate_sha256_hex(&asset.sha256)?)
            };
            return Ok((url.to_owned(), sha));
        }
        // Manifesto trouxe só o sha256 sem URL explícita: deriva a URL oficial.
        let sha = if asset.sha256.trim().is_empty() {
            None
        } else {
            Some(validate_sha256_hex(&asset.sha256)?)
        };
        let url = canonical_appimage_url(remote_version)?;
        return Ok((url, sha));
    }

    Ok((canonical_appimage_url(remote_version)?, None))
}

#[cfg(any(target_os = "linux", test))]
fn canonical_appimage_url(version: &str) -> Result<String, String> {
    let (major, minor, patch) = parse_semver(version).ok_or_else(|| {
        format!("Versão de release inválida para download do AppImage: {version}")
    })?;
    let ver = format!("{major}.{minor}.{patch}");
    Ok(format!(
        "{GITHUB_RELEASE_DOWNLOAD_BASE}/v{ver}/Pulse_{ver}_amd64.AppImage"
    ))
}

/// Detecta execução via AppImage (`$APPIMAGE` apontando para um arquivo real).
#[cfg(target_os = "linux")]
fn detect_appimage_path() -> Option<PathBuf> {
    let raw = env::var_os("APPIMAGE").filter(|v| !v.is_empty())?;
    let path = PathBuf::from(raw);
    path.is_file().then_some(path)
}

/// Verifica se conseguimos criar arquivo temporário ao lado do AppImage para
/// garantir `rename(2)` atômico sem cruzar sistemas de arquivos.
#[cfg(target_os = "linux")]
fn is_appimage_parent_writable(target: &Path) -> bool {
    let Some(parent) = target.parent() else {
        return false;
    };
    let probe = parent.join(format!(".pulse-update-probe-{}", std::process::id()));
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(_) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

#[cfg(any(target_os = "linux", test))]
pub(super) fn validate_appimage_bytes(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() > MAX_APPIMAGE_BYTES {
        return Err("O AppImage baixado excede o tamanho máximo permitido (250 MB).".to_owned());
    }
    if bytes.len() < MIN_APPIMAGE_BYTES {
        return Err("O AppImage baixado está incompleto ou corrompido.".to_owned());
    }
    // Todo AppImage é um executável ELF (assinatura 0x7F 'E' 'L' 'F').
    if bytes.get(0..4) != Some(b"\x7fELF") {
        return Err("O arquivo baixado não é um AppImage ELF válido do Linux.".to_owned());
    }
    Ok(())
}

/// Baixa até `max_bytes + 1` bytes (o excedente é o que denuncia o arquivo
/// grande demais na validação seguinte). `label` nomeia o artefato nas mensagens.
#[cfg(target_os = "linux")]
fn download_release_bytes(url: &str, max_bytes: usize, label: &str) -> Result<Vec<u8>, String> {
    let client = Client::builder()
        .timeout(DOWNLOAD_TIMEOUT)
        .user_agent(format!("Pulse/{}", current_version()))
        .build()
        .map_err(|error| format!("Não foi possível iniciar o download da atualização: {error}"))?;

    let response = client
        .get(url)
        .send()
        .map_err(|error| format!("Falha ao baixar o {label} do Pulse: {error}"))?;

    if !response.status().is_success() {
        return Err(format!(
            "Falha ao baixar o {label} (status HTTP {})",
            response.status().as_u16()
        ));
    }

    let mut bytes = Vec::new();
    let mut limited = response.take((max_bytes as u64) + 1);
    limited
        .read_to_end(&mut bytes)
        .map_err(|error| format!("Erro durante a leitura do {label}: {error}"))?;
    Ok(bytes)
}

#[cfg(target_os = "linux")]
fn download_appimage_bytes(url: &str) -> Result<Vec<u8>, String> {
    let bytes = download_release_bytes(url, MAX_APPIMAGE_BYTES, "AppImage")?;
    validate_appimage_bytes(&bytes)?;
    Ok(bytes)
}

// ---------------------------------------------------------------------------
// Pacote .deb
// ---------------------------------------------------------------------------

/// URL e SHA-256 do `.deb` no manifesto. `Ok(None)` quando o manifesto não
/// publica a seção `linux.deb` (atualização cai no aviso manual). Diferente do
/// AppImage, o SHA-256 é **obrigatório**: o pacote é instalado como root.
#[cfg(any(target_os = "linux", test))]
pub(super) fn select_and_validate_deb_asset(
    manifest: &ReleaseManifest,
) -> Result<Option<(String, String)>, String> {
    let Some(asset) = manifest.linux.as_ref().and_then(|l| l.deb.as_ref()) else {
        return Ok(None);
    };
    if asset.sha256.trim().is_empty() {
        return Ok(None);
    }
    let sha = validate_sha256_hex(&asset.sha256)?;
    let url = asset
        .asset_url
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| asset.url.as_deref().filter(|s| !s.trim().is_empty()))
        .map(str::trim)
        .ok_or_else(|| "O manifesto publica o .deb sem URL de download.".to_owned())?;
    if !ALLOWED_URL_PREFIXES
        .iter()
        .any(|prefix| url.starts_with(prefix))
    {
        return Err(
            "A URL do .deb no manifesto não pertence ao repositório ou domínio oficial do Pulse."
                .to_owned(),
        );
    }
    if !url.ends_with(".deb")
        || url.contains('"')
        || url.contains('\'')
        || url.chars().any(char::is_whitespace)
    {
        return Err("A URL do .deb no manifesto tem formato inválido.".to_owned());
    }
    Ok(Some((url.to_owned(), sha)))
}

#[cfg(any(target_os = "linux", test))]
pub(super) fn validate_deb_bytes(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() > MAX_DEB_BYTES {
        return Err("O .deb baixado excede o tamanho máximo permitido (120 MB).".to_owned());
    }
    if bytes.len() < MIN_DEB_BYTES {
        return Err("O .deb baixado está incompleto ou corrompido.".to_owned());
    }
    if !bytes.starts_with(DEB_MAGIC) {
        return Err("O arquivo baixado não é um pacote .deb válido.".to_owned());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn first_existing(candidates: &[&'static str]) -> Option<&'static str> {
    candidates
        .iter()
        .copied()
        .find(|path| Path::new(path).is_file())
}

/// O Pulse em execução veio do pacote `.deb`: binário em `/usr/bin` e pacote
/// `pulse` instalado segundo o dpkg. Build manual ou rpm ficam de fora.
#[cfg(target_os = "linux")]
fn is_deb_installation() -> bool {
    let Ok(exe) = env::current_exe() else {
        return false;
    };
    let exe = fs::canonicalize(&exe).unwrap_or(exe);
    if exe != Path::new(DEB_INSTALLED_BINARY) {
        return false;
    }
    Command::new("dpkg-query")
        .args(["-W", "-f=${Status}", DEB_PACKAGE_NAME])
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map(|out| {
            out.status.success()
                && String::from_utf8_lossy(&out.stdout).trim() == "install ok installed"
        })
        .unwrap_or(false)
}

/// Grava o `.deb` em `~/.local/share/Pulse/updates/` (pasta `0700`), de onde o
/// apt o lê como root.
#[cfg(target_os = "linux")]
fn write_deb_to_cache(version: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let dir = crate::storage::paths::local_data_base()
        .join("Pulse")
        .join("updates");
    fs::create_dir_all(&dir)
        .map_err(|error| format!("Não foi possível criar a pasta de atualizações: {error}"))?;
    let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
    let sanitized: String = version
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '.' || *ch == '-')
        .collect();
    let path = dir.join(format!("Pulse_{sanitized}_amd64.deb"));
    fs::write(&path, bytes)
        .map_err(|error| format!("Não foi possível gravar o .deb baixado: {error}"))?;
    let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o644));
    Ok(path)
}

/// Resultado da instalação privilegiada do `.deb`.
#[cfg(any(target_os = "linux", test))]
#[derive(Debug, PartialEq, Eq)]
pub(super) enum DebInstallOutcome {
    Installed,
    /// `126`: janela de senha fechada/cancelada.
    Cancelled,
    Failed(String),
}

/// Traduz a saída do `pkexec apt-get install`. `126`/`127` são do pkexec
/// (cancelado / autorização negada); o resto é o código do apt.
#[cfg(any(target_os = "linux", test))]
pub(super) fn classify_deb_install(
    status: Option<i32>,
    timed_out: bool,
    tail: &[String],
) -> DebInstallOutcome {
    let detail = if tail.is_empty() {
        String::new()
    } else {
        format!(": {}", tail.join(" | "))
    };
    match status {
        Some(0) if !timed_out => DebInstallOutcome::Installed,
        Some(126) => DebInstallOutcome::Cancelled,
        Some(127) => DebInstallOutcome::Failed(
            "A autorização de administrador falhou (senha incorreta ou polkit indisponível)."
                .to_owned(),
        ),
        _ if timed_out => DebInstallOutcome::Failed(
            "A instalação do .deb não terminou no prazo; confira o apt e tente de novo.".to_owned(),
        ),
        Some(code) => DebInstallOutcome::Failed(format!(
            "O apt-get terminou com código {code} ao instalar o .deb{detail}"
        )),
        None => DebInstallOutcome::Failed(format!(
            "A instalação do .deb foi interrompida antes de terminar{detail}"
        )),
    }
}

#[cfg(target_os = "linux")]
fn install_deb_with_pkexec(pkexec: &str, apt_get: &str, deb: &Path) -> DebInstallOutcome {
    let env_bin = first_existing(&ENV_CANDIDATES).unwrap_or("/usr/bin/env");
    let deb_arg = deb.to_string_lossy();
    // `DEBIAN_FRONTEND=noninteractive` + conffiles antigos mantidos: sem
    // terminal, uma pergunta do debconf/dpkg penduraria o apt para sempre.
    let args = [
        env_bin,
        "DEBIAN_FRONTEND=noninteractive",
        apt_get,
        "install",
        "-y",
        "--no-install-recommends",
        "-o",
        "Dpkg::Options::=--force-confdef",
        "-o",
        "Dpkg::Options::=--force-confold",
        deb_arg.as_ref(),
    ];
    match crate::uninstall::installed_unix::run_command(pkexec, &args, DEB_INSTALL_TIMEOUT, false) {
        Ok(output) => classify_deb_install(output.status, output.timed_out, &output.tail(3)),
        Err(error) => {
            DebInstallOutcome::Failed(format!("Não foi possível executar o pkexec: {error}"))
        }
    }
}

/// Snapshot de status com os campos de histórico vindos da configuração.
#[cfg(target_os = "linux")]
#[allow(clippy::too_many_arguments)]
fn deb_status(
    config: &SelfUpdateConfig,
    curr: &str,
    remote_version: &str,
    size_formatted: &Option<String>,
    phase: &str,
    message: Option<String>,
    error: Option<String>,
) -> SelfUpdateStatus {
    SelfUpdateStatus {
        enabled: config.enabled,
        current_version: curr.to_owned(),
        phase: phase.to_owned(),
        available_version: Some(remote_version.to_owned()),
        release_size_formatted: size_formatted.clone(),
        last_checked_at_unix_ms: config.last_checked_at_unix_ms,
        last_updated_to_version: config.last_updated_to_version.clone(),
        last_updated_from_version: config.last_updated_from_version.clone(),
        last_updated_at_unix_ms: config.last_updated_at_unix_ms,
        message,
        error,
    }
}

/// Falha do fluxo `.deb`: grava `last_error`, emite `error` e devolve o erro.
#[cfg(target_os = "linux")]
#[allow(clippy::too_many_arguments)]
fn fail_deb(
    app: &AppHandle,
    config: &mut SelfUpdateConfig,
    curr: &str,
    remote_version: &str,
    size_formatted: &Option<String>,
    started: Instant,
    stage: &str,
    error: String,
) -> Result<SelfUpdateStatus, String> {
    crate::debug::record(stage, started.elapsed().as_millis(), Err(&error));
    config.last_error = Some(error.clone());
    let _ = save_config(config);
    update_and_emit(
        Some(app),
        deb_status(
            config,
            curr,
            remote_version,
            size_formatted,
            "error",
            None,
            Some(error.clone()),
        ),
    );
    Err(error)
}

/// Atualização de instalação `.deb`. Devolve `None` quando este caminho não se
/// aplica (sem `pkexec`/`apt-get` ou manifesto sem SHA-256 do `.deb`) e o
/// chamador deve cair no aviso manual.
#[cfg(target_os = "linux")]
fn install_deb(
    app: &AppHandle,
    manifest: &ReleaseManifest,
    config: &mut SelfUpdateConfig,
    curr: &str,
    remote_version: &str,
    size_formatted: &Option<String>,
    started: Instant,
) -> Option<Result<SelfUpdateStatus, String>> {
    let pkexec = first_existing(&PKEXEC_CANDIDATES)?;
    let apt_get = first_existing(&APT_GET_CANDIDATES)?;
    let (url, expected_sha256) = match select_and_validate_deb_asset(manifest) {
        Ok(Some(asset)) => asset,
        Ok(None) => return None,
        Err(error) => {
            return Some(fail_deb(
                app,
                config,
                curr,
                remote_version,
                size_formatted,
                started,
                "self_update_check",
                error,
            ))
        }
    };

    update_and_emit(
        Some(app),
        deb_status(
            config,
            curr,
            remote_version,
            size_formatted,
            "downloading",
            Some(format!("Baixando Pulse {remote_version} (.deb)…")),
            None,
        ),
    );
    let bytes = match download_release_bytes(&url, MAX_DEB_BYTES, ".deb")
        .and_then(|bytes| validate_deb_bytes(&bytes).map(|()| bytes))
    {
        Ok(bytes) => bytes,
        Err(error) => {
            return Some(fail_deb(
                app,
                config,
                curr,
                remote_version,
                size_formatted,
                started,
                "self_update_download",
                error,
            ))
        }
    };

    update_and_emit(
        Some(app),
        deb_status(
            config,
            curr,
            remote_version,
            size_formatted,
            "verifying",
            Some("Verificando integridade SHA-256 do .deb…".to_owned()),
            None,
        ),
    );
    let actual = sha256_hex(&bytes);
    if actual != expected_sha256 {
        return Some(fail_deb(
            app,
            config,
            curr,
            remote_version,
            size_formatted,
            started,
            "self_update_verify",
            "O SHA-256 do .deb baixado não confere com o manifesto oficial; atualização abortada."
                .to_owned(),
        ));
    }

    let deb_path = match write_deb_to_cache(remote_version, &bytes) {
        Ok(path) => path,
        Err(error) => {
            return Some(fail_deb(
                app,
                config,
                curr,
                remote_version,
                size_formatted,
                started,
                "self_update_install",
                error,
            ))
        }
    };

    // Registrado antes da janela de senha: cancelar na partida não deve
    // reabrir a janela a cada inicialização (cooldown de 6 h).
    config.last_attempted_version = Some(remote_version.to_owned());
    config.last_attempt_at_unix_ms = Some(now_ms());
    config.last_updated_from_version = Some(curr.to_owned());
    config.last_error = None;
    let _ = save_config(config);

    update_and_emit(
        Some(app),
        deb_status(
            config,
            curr,
            remote_version,
            size_formatted,
            "installing",
            Some(format!(
                "Instalando Pulse {remote_version}: confirme a senha de administrador na janela do sistema…"
            )),
            None,
        ),
    );

    let outcome = install_deb_with_pkexec(pkexec, apt_get, &deb_path);
    let _ = fs::remove_file(&deb_path);
    match outcome {
        DebInstallOutcome::Installed => {
            let status = update_and_emit(
                Some(app),
                deb_status(
                    config,
                    curr,
                    remote_version,
                    size_formatted,
                    "installing",
                    Some(format!("Pulse {remote_version} instalado; reiniciando…")),
                    None,
                ),
            );
            crate::debug::record_message(
                "self_update_install",
                started.elapsed().as_millis(),
                "ok",
                &format!("SHA-256 validado ({actual}); .deb v{remote_version} instalado via pkexec apt-get"),
            );
            Some(spawn_relaunch_and_exit(app, Path::new(DEB_INSTALLED_BINARY)).map(|()| status))
        }
        DebInstallOutcome::Cancelled => {
            let message = format!(
                "Atualização para {remote_version} cancelada na janela de senha. Use \"Verificar atualização\" quando quiser instalar."
            );
            crate::debug::record_message(
                "self_update_install",
                started.elapsed().as_millis(),
                "ok",
                &message,
            );
            Some(Ok(update_and_emit(
                Some(app),
                deb_status(
                    config,
                    curr,
                    remote_version,
                    size_formatted,
                    "available",
                    Some(message),
                    None,
                ),
            )))
        }
        DebInstallOutcome::Failed(error) => Some(fail_deb(
            app,
            config,
            curr,
            remote_version,
            size_formatted,
            started,
            "self_update_install",
            error,
        )),
    }
}

/// Substitui o arquivo do AppImage atomicamente: grava um arquivo temporário no
/// mesmo diretório, aplica bit de execução e troca via `rename(2)`.
#[cfg(any(target_os = "linux", test))]
pub(super) fn replace_appimage_atomically(
    target: &Path,
    version: &str,
    bytes: &[u8],
) -> Result<(), String> {
    let parent = target
        .parent()
        .ok_or_else(|| "Não foi possível determinar a pasta do AppImage atual.".to_owned())?;
    let sanitized_version: String = version
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '.' || *ch == '-')
        .collect();
    let temp_path = parent.join(format!(
        ".Pulse_{sanitized_version}.{}.AppImage.part",
        std::process::id()
    ));

    let mode = fs::metadata(target)
        .map(|meta| meta.permissions().mode() | 0o700)
        .unwrap_or(0o755);

    if let Err(error) = fs::write(&temp_path, bytes) {
        let _ = fs::remove_file(&temp_path);
        return Err(format!("Não foi possível gravar o novo AppImage: {error}"));
    }
    if let Err(error) = fs::set_permissions(&temp_path, fs::Permissions::from_mode(mode)) {
        let _ = fs::remove_file(&temp_path);
        return Err(format!(
            "Não foi possível marcar o novo AppImage como executável: {error}"
        ));
    }
    if let Err(error) = fs::rename(&temp_path, target) {
        let _ = fs::remove_file(&temp_path);
        return Err(format!(
            "Não foi possível substituir o AppImage atomicamente: {error}"
        ));
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn spawn_relaunch_and_exit(app: &AppHandle, appimage_path: &Path) -> Result<(), String> {
    let main_visible = app
        .get_webview_window("main")
        .and_then(|window| window.is_visible().ok())
        .unwrap_or(false);
    let mut cmd = Command::new(appimage_path);
    // Limpa variáveis internas do runtime do AppImage antigo para o novo
    // montar seu próprio squashfs sem herdar o ponto de montagem prestes a sair.
    for var in ["APPDIR", "APPIMAGE", "ARGV0", "OWD"] {
        cmd.env_remove(var);
    }
    cmd.arg(UPDATED_RELAUNCH_ARG);
    if !main_visible {
        cmd.arg("--minimized-to-tray");
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("Não foi possível reiniciar a nova versão do Pulse: {error}"))?;

    std::thread::sleep(Duration::from_millis(150));
    app.exit(0);
    Ok(())
}

fn manual_update_message(remote_version: &str, appimage_readonly: bool) -> String {
    let url = release_page_url(remote_version);
    if cfg!(target_os = "macos") {
        // TODO(macos): validar em hardware.
        format!("Nova versão {remote_version} disponível para macOS. Baixe manualmente em: {url}")
    } else if appimage_readonly {
        format!(
            "Nova versão {remote_version} disponível. O AppImage atual está em uma pasta sem permissão de escrita; baixe em: {url}"
        )
    } else {
        format!(
            "Nova versão {remote_version} disponível. Para pacotes .deb/sistema, baixe a atualização em: {url}"
        )
    }
}

fn notify_manual_update(
    app: &AppHandle,
    config: SelfUpdateConfig,
    curr: String,
    remote_version: String,
    size_formatted: Option<String>,
    started: Instant,
    appimage_readonly: bool,
) -> SelfUpdateStatus {
    let message = manual_update_message(&remote_version, appimage_readonly);
    crate::debug::record_message(
        "self_update_check",
        started.elapsed().as_millis(),
        "ok",
        &message,
    );
    update_and_emit(
        Some(app),
        SelfUpdateStatus {
            enabled: config.enabled,
            current_version: curr,
            phase: "available".to_owned(),
            available_version: Some(remote_version),
            release_size_formatted: size_formatted,
            last_checked_at_unix_ms: config.last_checked_at_unix_ms,
            last_updated_to_version: config.last_updated_to_version,
            last_updated_from_version: config.last_updated_from_version,
            last_updated_at_unix_ms: config.last_updated_at_unix_ms,
            message: Some(message),
            error: None,
        },
    )
}

#[cfg(target_os = "linux")]
pub(super) fn install_or_notify(
    app: &AppHandle,
    manifest: &ReleaseManifest,
    mut config: SelfUpdateConfig,
    curr: String,
    remote_version: String,
    size_formatted: Option<String>,
    started: Instant,
) -> Result<SelfUpdateStatus, String> {
    let Some(appimage_path) = detect_appimage_path() else {
        if is_deb_installation() {
            if let Some(result) = install_deb(
                app,
                manifest,
                &mut config,
                &curr,
                &remote_version,
                &size_formatted,
                started,
            ) {
                return result;
            }
        }
        return Ok(notify_manual_update(
            app,
            config,
            curr,
            remote_version,
            size_formatted,
            started,
            false,
        ));
    };

    if !is_appimage_parent_writable(&appimage_path) {
        return Ok(notify_manual_update(
            app,
            config,
            curr,
            remote_version,
            size_formatted,
            started,
            true,
        ));
    }

    let (download_url, expected_sha256) =
        select_and_validate_appimage_asset(manifest, &remote_version)?;

    update_and_emit(
        Some(app),
        SelfUpdateStatus {
            enabled: config.enabled,
            current_version: curr.clone(),
            phase: "downloading".to_owned(),
            available_version: Some(remote_version.clone()),
            release_size_formatted: size_formatted.clone(),
            last_checked_at_unix_ms: config.last_checked_at_unix_ms,
            last_updated_to_version: config.last_updated_to_version.clone(),
            last_updated_from_version: config.last_updated_from_version.clone(),
            last_updated_at_unix_ms: config.last_updated_at_unix_ms,
            message: Some(format!("Baixando Pulse {remote_version} (AppImage)…")),
            error: None,
        },
    );

    let bytes = match download_appimage_bytes(&download_url) {
        Ok(bytes) => bytes,
        Err(error) => {
            crate::debug::record(
                "self_update_download",
                started.elapsed().as_millis(),
                Err(&error),
            );
            config.last_error = Some(error.clone());
            let _ = save_config(&config);
            update_and_emit(
                Some(app),
                SelfUpdateStatus {
                    enabled: config.enabled,
                    current_version: curr,
                    phase: "error".to_owned(),
                    available_version: Some(remote_version),
                    release_size_formatted: size_formatted,
                    last_checked_at_unix_ms: config.last_checked_at_unix_ms,
                    last_updated_to_version: config.last_updated_to_version,
                    last_updated_from_version: config.last_updated_from_version,
                    last_updated_at_unix_ms: config.last_updated_at_unix_ms,
                    message: None,
                    error: Some(error.clone()),
                },
            );
            return Err(error);
        }
    };

    let verification_note = if let Some(expected) = expected_sha256 {
        update_and_emit(
            Some(app),
            SelfUpdateStatus {
                enabled: config.enabled,
                current_version: curr.clone(),
                phase: "verifying".to_owned(),
                available_version: Some(remote_version.clone()),
                release_size_formatted: size_formatted.clone(),
                last_checked_at_unix_ms: config.last_checked_at_unix_ms,
                last_updated_to_version: config.last_updated_to_version.clone(),
                last_updated_from_version: config.last_updated_from_version.clone(),
                last_updated_at_unix_ms: config.last_updated_at_unix_ms,
                message: Some("Verificando integridade SHA-256 do AppImage…".to_owned()),
                error: None,
            },
        );
        let actual = sha256_hex(&bytes);
        if actual != expected {
            let error = "O SHA-256 do AppImage baixado não confere com o manifesto oficial; atualização abortada.".to_owned();
            crate::debug::record(
                "self_update_verify",
                started.elapsed().as_millis(),
                Err(&error),
            );
            config.last_error = Some(error.clone());
            let _ = save_config(&config);
            update_and_emit(
                Some(app),
                SelfUpdateStatus {
                    enabled: config.enabled,
                    current_version: curr,
                    phase: "error".to_owned(),
                    available_version: Some(remote_version),
                    release_size_formatted: size_formatted,
                    last_checked_at_unix_ms: config.last_checked_at_unix_ms,
                    last_updated_to_version: config.last_updated_to_version,
                    last_updated_from_version: config.last_updated_from_version,
                    last_updated_at_unix_ms: config.last_updated_at_unix_ms,
                    message: None,
                    error: Some(error.clone()),
                },
            );
            return Err(error);
        }
        format!("SHA-256 validado ({actual})")
    } else {
        "cabeçalho ELF validado (manifesto sem SHA-256 para AppImage)".to_owned()
    };

    if let Err(error) = replace_appimage_atomically(&appimage_path, &remote_version, &bytes) {
        crate::debug::record(
            "self_update_install",
            started.elapsed().as_millis(),
            Err(&error),
        );
        config.last_error = Some(error.clone());
        let _ = save_config(&config);
        update_and_emit(
            Some(app),
            SelfUpdateStatus {
                enabled: config.enabled,
                current_version: curr,
                phase: "error".to_owned(),
                available_version: Some(remote_version),
                release_size_formatted: size_formatted,
                last_checked_at_unix_ms: config.last_checked_at_unix_ms,
                last_updated_to_version: config.last_updated_to_version,
                last_updated_from_version: config.last_updated_from_version,
                last_updated_at_unix_ms: config.last_updated_at_unix_ms,
                message: None,
                error: Some(error.clone()),
            },
        );
        return Err(error);
    }

    config.last_attempted_version = Some(remote_version.clone());
    config.last_attempt_at_unix_ms = Some(now_ms());
    config.last_updated_from_version = Some(curr.clone());
    config.last_error = None;
    let _ = save_config(&config);

    let installing_status = update_and_emit(
        Some(app),
        SelfUpdateStatus {
            enabled: config.enabled,
            current_version: curr,
            phase: "installing".to_owned(),
            available_version: Some(remote_version.clone()),
            release_size_formatted: size_formatted,
            last_checked_at_unix_ms: config.last_checked_at_unix_ms,
            last_updated_to_version: config.last_updated_to_version,
            last_updated_from_version: config.last_updated_from_version,
            last_updated_at_unix_ms: config.last_updated_at_unix_ms,
            message: Some(format!(
                "AppImage substituído para Pulse {remote_version}; reiniciando…"
            )),
            error: None,
        },
    );

    crate::debug::record_message(
        "self_update_install",
        started.elapsed().as_millis(),
        "ok",
        &format!("{verification_note}; AppImage substituído atomicamente para v{remote_version}"),
    );

    spawn_relaunch_and_exit(app, &appimage_path)?;
    Ok(installing_status)
}

#[cfg(not(target_os = "linux"))]
pub(super) fn install_or_notify(
    app: &AppHandle,
    _manifest: &ReleaseManifest,
    config: SelfUpdateConfig,
    curr: String,
    remote_version: String,
    size_formatted: Option<String>,
    started: Instant,
) -> Result<SelfUpdateStatus, String> {
    Ok(notify_manual_update(
        app,
        config,
        curr,
        remote_version,
        size_formatted,
        started,
        false,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::self_update::{LinuxReleaseAssets, ReleaseInstaller};

    fn base_manifest(linux: Option<LinuxReleaseAssets>) -> ReleaseManifest {
        ReleaseManifest {
            version: "1.6.0".into(),
            installer: ReleaseInstaller {
                filename: Some("Pulse_1.6.0_x64-setup.exe".into()),
                url: None,
                asset_url: Some(
                    "https://github.com/LucasLagrimante/pulse/releases/download/v1.6.0/Pulse_1.6.0_x64-setup.exe"
                        .into(),
                ),
                size_bytes: Some(4_000_000),
                size_formatted: Some("3,8 MB".into()),
                sha256: "a".repeat(64),
            },
            updated_at: None,
            linux,
        }
    }

    #[test]
    fn derives_canonical_appimage_url_when_manifest_has_no_linux_section() {
        let manifest = base_manifest(None);
        let (url, sha) = select_and_validate_appimage_asset(&manifest, "v1.6.0").unwrap();
        assert_eq!(
            url,
            "https://github.com/LucasLagrimante/pulse/releases/download/v1.6.0/Pulse_1.6.0_amd64.AppImage"
        );
        assert!(sha.is_none());
    }

    #[test]
    fn validates_appimage_url_and_optional_sha_from_manifest() {
        let sha_hex = "420d69613d72db6e6059d226aa297d4af9fa29e410b357b5f98e51796f2f72bf";
        let manifest = base_manifest(Some(LinuxReleaseAssets {
            appimage: Some(ReleaseInstaller {
                filename: Some("Pulse_1.6.0_amd64.AppImage".into()),
                url: None,
                asset_url: Some(
                    "https://github.com/LucasLagrimante/pulse/releases/download/v1.6.0/Pulse_1.6.0_amd64.AppImage"
                        .into(),
                ),
                size_bytes: Some(15_000_000),
                size_formatted: Some("14,3 MB".into()),
                sha256: sha_hex.to_uppercase(),
            }),
            deb: None,
        }));
        let (url, sha) = select_and_validate_appimage_asset(&manifest, "1.6.0").unwrap();
        assert!(url.ends_with("Pulse_1.6.0_amd64.AppImage"));
        assert_eq!(sha.as_deref(), Some(sha_hex));

        // Domínio não oficial é rejeitado.
        let untrusted = base_manifest(Some(LinuxReleaseAssets {
            appimage: Some(ReleaseInstaller {
                filename: None,
                url: Some("https://evil.example/Pulse_1.6.0_amd64.AppImage".into()),
                asset_url: None,
                size_bytes: None,
                size_formatted: None,
                sha256: String::new(),
            }),
            deb: None,
        }));
        assert!(select_and_validate_appimage_asset(&untrusted, "1.6.0").is_err());

        // Extensão diferente de .AppImage é rejeitada.
        let wrong_ext = base_manifest(Some(LinuxReleaseAssets {
            appimage: Some(ReleaseInstaller {
                filename: None,
                url: None,
                asset_url: Some(
                    "https://github.com/LucasLagrimante/pulse/releases/download/v1.6.0/Pulse.sh"
                        .into(),
                ),
                size_bytes: None,
                size_formatted: None,
                sha256: String::new(),
            }),
            deb: None,
        }));
        assert!(select_and_validate_appimage_asset(&wrong_ext, "1.6.0").is_err());
    }

    #[test]
    fn validates_elf_header_and_size_bounds() {
        assert!(validate_appimage_bytes(b"\x7fELFcurto").is_err());
        let mut fake_elf = vec![0u8; MIN_APPIMAGE_BYTES];
        fake_elf[..4].copy_from_slice(b"\x7fELF");
        assert!(validate_appimage_bytes(&fake_elf).is_ok());

        let mut not_elf = vec![0u8; MIN_APPIMAGE_BYTES];
        not_elf[..2].copy_from_slice(b"MZ");
        assert!(validate_appimage_bytes(&not_elf).is_err());
    }

    #[test]
    fn replaces_appimage_atomically_and_preserves_executable_bit() {
        let dir = env::temp_dir().join(format!("pulse-appimage-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("Pulse.AppImage");
        fs::write(&target, b"versao-antiga").unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o755)).unwrap();

        let payload = b"\x7fELF-versao-nova";
        replace_appimage_atomically(&target, "1.6.0", payload).unwrap();

        assert_eq!(fs::read(&target).unwrap(), payload);
        let mode = fs::metadata(&target).unwrap().permissions().mode();
        assert_ne!(
            mode & 0o100,
            0,
            "o novo AppImage precisa continuar executável"
        );
        let leftovers: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().ends_with(".part"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "nenhum .part deve sobrar após o rename"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    fn deb_manifest(asset_url: Option<&str>, sha256: &str) -> ReleaseManifest {
        base_manifest(Some(LinuxReleaseAssets {
            appimage: None,
            deb: Some(ReleaseInstaller {
                filename: Some("Pulse-latest-amd64.deb".into()),
                url: Some("https://pulse.lagrimante.com.br/download/Pulse-latest-amd64.deb".into()),
                asset_url: asset_url.map(Into::into),
                size_bytes: Some(8_747_668),
                size_formatted: Some("8,3 MB".into()),
                sha256: sha256.into(),
            }),
        }))
    }

    #[test]
    fn deb_asset_requires_sha_and_official_url() {
        let sha_hex = "7b36abaa0653410d81705dca5c5401060f76e24ff44be5a158b1c8005601e333";
        let official =
            "https://github.com/LucasLagrimante/pulse/releases/download/v1.7.1/Pulse_1.7.1_amd64.deb";

        let (url, sha) =
            select_and_validate_deb_asset(&deb_manifest(Some(official), &sha_hex.to_uppercase()))
                .unwrap()
                .unwrap();
        assert_eq!(url, official);
        assert_eq!(sha, sha_hex);

        // Sem assetUrl, usa a URL do domínio canônico.
        let (url, _) = select_and_validate_deb_asset(&deb_manifest(None, sha_hex))
            .unwrap()
            .unwrap();
        assert!(url.starts_with("https://pulse.lagrimante.com.br/download/"));

        // Sem SHA-256 ou sem seção .deb: não instala como root, cai no aviso manual.
        assert_eq!(
            select_and_validate_deb_asset(&deb_manifest(Some(official), "")),
            Ok(None)
        );
        assert_eq!(
            select_and_validate_deb_asset(&base_manifest(None)),
            Ok(None)
        );

        assert!(select_and_validate_deb_asset(&deb_manifest(
            Some("https://evil.example/Pulse_1.7.1_amd64.deb"),
            sha_hex
        ))
        .is_err());
        assert!(select_and_validate_deb_asset(&deb_manifest(
            Some("https://github.com/LucasLagrimante/pulse/releases/download/v1.7.1/Pulse.sh"),
            sha_hex
        ))
        .is_err());
        assert!(select_and_validate_deb_asset(&deb_manifest(Some(official), "zz")).is_err());
    }

    #[test]
    fn validates_deb_magic_and_size_bounds() {
        let mut deb = vec![0u8; MIN_DEB_BYTES];
        deb[..DEB_MAGIC.len()].copy_from_slice(DEB_MAGIC);
        assert!(validate_deb_bytes(&deb).is_ok());
        assert!(validate_deb_bytes(DEB_MAGIC).is_err());

        let mut elf = vec![0u8; MIN_DEB_BYTES];
        elf[..4].copy_from_slice(b"\x7fELF");
        assert!(validate_deb_bytes(&elf).is_err());
    }

    #[test]
    fn classifies_pkexec_apt_exit_codes() {
        let tail = vec!["E: dpkg was interrupted".to_owned()];
        assert_eq!(
            classify_deb_install(Some(0), false, &[]),
            DebInstallOutcome::Installed
        );
        assert_eq!(
            classify_deb_install(Some(126), false, &[]),
            DebInstallOutcome::Cancelled
        );
        assert!(matches!(
            classify_deb_install(Some(127), false, &[]),
            DebInstallOutcome::Failed(msg) if msg.contains("autorização")
        ));
        assert!(matches!(
            classify_deb_install(Some(100), false, &tail),
            DebInstallOutcome::Failed(msg) if msg.contains("100") && msg.contains("dpkg was interrupted")
        ));
        assert!(matches!(
            classify_deb_install(None, true, &[]),
            DebInstallOutcome::Failed(msg) if msg.contains("prazo")
        ));
    }

    #[test]
    fn manual_update_message_includes_release_link() {
        let msg = manual_update_message("1.6.0", false);
        assert!(msg.contains("1.6.0"));
        assert!(msg.contains("https://github.com/LucasLagrimante/pulse/releases/tag/v1.6.0"));
        let ro_msg = manual_update_message("1.6.0", true);
        assert!(ro_msg.contains("sem permissão de escrita"));
    }
}
