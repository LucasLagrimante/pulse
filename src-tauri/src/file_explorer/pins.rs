//! Persistência de pastas fixadas do Explorador (`explorer-pins.json`) — ver `mod.rs`.

use super::*;

const PINS_FILE_NAME: &str = "explorer-pins.json";

pub(super) fn pins_file_path() -> PathBuf {
    crate::storage::paths::pulse_local_dir().join(PINS_FILE_NAME)
}

pub(super) fn load_pins_from(file: &Path) -> Vec<PinnedFolder> {
    let Ok(content) = fs::read_to_string(file) else {
        return Vec::new();
    };
    let Ok(mut pins) = serde_json::from_str::<Vec<PinnedFolder>>(&content) else {
        return Vec::new();
    };
    pins.retain(|p| !p.path.trim().is_empty());
    pins
}

pub(super) fn save_pins_to(file: &Path, pins: &[PinnedFolder]) -> Result<(), String> {
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Não foi possível criar diretório de configuração: {e}"))?;
    }
    let json = serde_json::to_string_pretty(pins)
        .map_err(|e| format!("Não foi possível serializar favoritos do explorador: {e}"))?;
    let temp = file.with_extension("json.tmp");
    fs::write(&temp, json)
        .map_err(|e| format!("Não foi possível gravar favoritos do explorador: {e}"))?;
    fs::rename(&temp, file)
        .map_err(|e| format!("Não foi possível finalizar favoritos do explorador: {e}"))?;
    Ok(())
}

pub(super) fn build_pinned_folder(raw_path: &str) -> Result<PinnedFolder, String> {
    let clean = normalize_input_path(raw_path);
    if clean.is_empty() {
        return Err("O caminho da pasta não pode ficar vazio.".to_string());
    }

    if crate::explorer_network::is_network_uri(raw_path) {
        let uri = crate::explorer_network::parse_smb_uri(raw_path)
            .ok_or_else(|| "Endereço de rede inválido.".to_string())?;
        let name = uri
            .rest
            .last()
            .cloned()
            .or(uri.share.clone())
            .or(uri.host.clone())
            .unwrap_or_else(|| crate::explorer_network::NETWORK_ROOT_LABEL.to_string());
        return Ok(PinnedFolder {
            name,
            path: raw_path.trim().to_string(),
            pinned_at_unix_ms: now_unix_ms(),
        });
    }

    let target = Path::new(&clean);
    if !target.is_dir() {
        return Err("Somente pastas existentes podem ser fixadas no acesso rápido.".to_string());
    }

    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .map(|n| crate::explorer_network::friendly_share_name(&n).unwrap_or(n))
        .unwrap_or_else(|| clean.clone());

    Ok(PinnedFolder {
        name,
        path: clean,
        pinned_at_unix_ms: now_unix_ms(),
    })
}

pub(super) fn toggle_pin_in(file: &Path, raw_path: &str) -> Result<Vec<PinnedFolder>, String> {
    let clean = normalize_input_path(raw_path);
    if clean.is_empty() {
        return Err("O caminho da pasta não pode ficar vazio.".to_string());
    }

    let mut pins = load_pins_from(file);
    if let Some(pos) = pins.iter().position(|p| same_path(&p.path, &clean)) {
        pins.remove(pos);
        save_pins_to(file, &pins)?;
        return Ok(pins);
    }

    pins.push(build_pinned_folder(raw_path)?);
    save_pins_to(file, &pins)?;
    Ok(pins)
}

/// Reordena os favoritos fixados conforme a lista de caminhos recebida.
/// Caminhos desconhecidos ou duplicados são ignorados; pins existentes omitidos
/// por concorrência são preservados ao final.
pub(super) fn reorder_pins_in(
    file: &Path,
    ordered_paths: &[String],
) -> Result<Vec<PinnedFolder>, String> {
    let mut existing = load_pins_from(file);
    if existing.len() <= 1 {
        return Ok(existing);
    }

    let mut reordered = Vec::with_capacity(existing.len());
    for raw in ordered_paths {
        let clean = normalize_input_path(raw);
        if clean.is_empty() {
            continue;
        }
        if let Some(pos) = existing.iter().position(|p| same_path(&p.path, &clean)) {
            reordered.push(existing.remove(pos));
        }
    }
    reordered.append(&mut existing);
    save_pins_to(file, &reordered)?;
    Ok(reordered)
}

/// Fixa uma pasta em uma posição específica (ou move o favorito existente para
/// essa posição).
pub(super) fn pin_at_in(
    file: &Path,
    raw_path: &str,
    index: Option<usize>,
) -> Result<Vec<PinnedFolder>, String> {
    let clean = normalize_input_path(raw_path);
    if clean.is_empty() {
        return Err("O caminho da pasta não pode ficar vazio.".to_string());
    }

    let mut pins = load_pins_from(file);
    let item = if let Some(pos) = pins.iter().position(|p| same_path(&p.path, &clean)) {
        pins.remove(pos)
    } else {
        build_pinned_folder(raw_path)?
    };

    let target_idx = match index {
        Some(idx) => idx.min(pins.len()),
        None => pins.len(),
    };
    pins.insert(target_idx, item);
    save_pins_to(file, &pins)?;
    Ok(pins)
}
