//! Descoberta de caminho/CLI (nativo e WSL) dos provedores.

use super::*;

/// Variável com a pasta pessoal do usuário em cada plataforma.
#[cfg(windows)]
pub(super) const HOME_VAR: &str = "USERPROFILE";
#[cfg(not(windows))]
pub(super) const HOME_VAR: &str = "HOME";

/// Fora do Windows: procura o executável no `PATH` e nas pastas onde os
/// instaladores das CLIs costumam colocá-lo (apps abertos pelo menu gráfico
/// nem sempre herdam o `PATH` do shell).
#[cfg(not(windows))]
pub(super) fn command_path(name: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    if name.is_empty() || name.contains('/') {
        return None;
    }
    let mut directories: Vec<PathBuf> = env::var_os("PATH")
        .map(|path| env::split_paths(&path).collect())
        .unwrap_or_default();
    if let Some(home) = crate::storage::paths::user_home() {
        for relative in [".local/bin", ".bun/bin", ".npm-global/bin", ".cargo/bin"] {
            directories.push(home.join(relative));
        }
    }
    directories.push(PathBuf::from("/usr/local/bin"));
    directories.push(PathBuf::from("/opt/homebrew/bin"));
    directories
        .into_iter()
        .filter(|directory| directory.is_absolute())
        .map(|directory| directory.join(name))
        .find(|candidate| {
            fs::metadata(candidate)
                .map(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
                .unwrap_or(false)
        })
}

#[cfg(windows)]
pub(super) fn command_path(name: &str) -> Option<PathBuf> {
    let output = crate::process::hidden_command("where.exe")
        .arg(name)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(PathBuf::from)
        .find(|path| path.is_file())
}

pub(super) fn decode_command_output(bytes: &[u8]) -> String {
    let looks_like_utf16le = bytes.len() >= 2
        && bytes.len().is_multiple_of(2)
        && bytes
            .as_chunks::<2>()
            .0
            .iter()
            .filter(|pair| pair[1] == 0)
            .count()
            >= bytes.len() / 4;
    if looks_like_utf16le {
        let units = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair));
        return String::from_utf16_lossy(&units.collect::<Vec<_>>());
    }
    String::from_utf8_lossy(bytes).into_owned()
}

pub(super) fn wsl_output(args: &[&str]) -> Option<String> {
    let output = crate::process::hidden_command("wsl.exe")
        .args(args)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(decode_command_output(&output.stdout))
}

pub(super) fn wsl_distros() -> Vec<String> {
    // WSL só existe no Windows; fora dele não há distros para consultar.
    if !cfg!(windows) {
        return Vec::new();
    }
    let mut distros = wsl_output(&["-l", "-q"])
        .unwrap_or_default()
        .lines()
        .map(|line| {
            line.trim_matches(|character| character == '\u{feff}' || character == '\0')
                .trim()
                .to_owned()
        })
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>();
    distros.sort_unstable();
    distros.dedup();
    distros
}

pub(super) fn wsl_home(distro: &str) -> Option<String> {
    let output = crate::process::hidden_command("wsl.exe")
        .args(["-d", distro, "--", "sh", "-lc", "printf %s \"$HOME\""])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let home = decode_command_output(&output.stdout).trim().to_owned();
    home.starts_with('/').then_some(home)
}

pub(super) fn wsl_cli_output(command: &str) -> Option<(String, String)> {
    for distro in wsl_distros() {
        let mut child = crate::process::hidden_command("wsl.exe")
            .args(["-d", &distro, "--", "sh", "-lc", command])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok();
        let Some(mut child) = child.take() else {
            continue;
        };
        let deadline = Instant::now() + WSL_CLI_TIMEOUT;
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    if !status.success() {
                        break;
                    }
                    let output = child.wait_with_output().ok()?;
                    return Some((distro, decode_command_output(&output.stdout)));
                }
                Ok(None) if Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(50));
                }
                Ok(None) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                Err(_) => break,
            }
        }
    }
    None
}

pub(super) fn wsl_file_candidates(relative_path: &str) -> Vec<PathBuf> {
    let relative_path = relative_path.trim_start_matches(['/', '\\']);
    let mut candidates = Vec::new();
    for distro in wsl_distros() {
        let Some(home) = wsl_home(&distro) else {
            continue;
        };
        let home = home.replace('/', "\\");
        let home = home.trim_start_matches(['/', '\\']);
        let relative_path = relative_path.replace('/', "\\");
        for prefix in [r"\\wsl.localhost", r"\\wsl$"] {
            let path = PathBuf::from(format!(r"{}\{}\{}\{}", prefix, distro, home, relative_path));
            if !candidates.contains(&path) {
                candidates.push(path);
            }
        }
    }
    candidates
}

pub(super) fn wsl_has_file(relative_path: &str) -> bool {
    wsl_file_candidates(relative_path)
        .iter()
        .any(|path| path.is_file())
}

pub(super) fn codex_executable() -> Option<PathBuf> {
    let packaged = env::var_os("LOCALAPPDATA").map(PathBuf::from).map(|path| {
        path.join("OpenAI")
            .join("Codex")
            .join("bin")
            .join("codex.exe")
    });
    if packaged.as_ref().is_some_and(|path| path.is_file()) {
        return packaged;
    }
    command_path("codex")
}
