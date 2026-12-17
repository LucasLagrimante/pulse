use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::Serialize;

use crate::file_explorer::normalize_input_path;

/// Resultado de uma operação de arraste nativo para fora do Pulse.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DragOutOutcome {
    /// Efeito reportado pelo alvo (`copy`, `move`, `link` ou `none`).
    pub effect: String,
}

/// Valida e deduplica os caminhos informados antes de iniciar o arraste nativo.
pub fn validate_drag_paths(raw_paths: &[String]) -> Result<Vec<PathBuf>, String> {
    if raw_paths.is_empty() {
        return Err("Nenhum item selecionado para arrastar.".to_string());
    }

    let mut resolved = Vec::with_capacity(raw_paths.len());
    let mut seen_keys = Vec::with_capacity(raw_paths.len());

    for raw in raw_paths {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if crate::explorer_network::is_network_uri(trimmed) {
            return Err(
                "Abra o compartilhamento de rede antes de arrastar arquivos para fora.".to_string(),
            );
        }
        let clean = normalize_input_path(trimmed);
        if clean.is_empty() {
            continue;
        }
        let key = dedup_key(&clean);
        if seen_keys.contains(&key) {
            continue;
        }
        let path = PathBuf::from(&clean);
        if !path.exists() {
            return Err(format!(
                "O item '{}' não existe ou não pôde ser acessado.",
                path.display()
            ));
        }
        seen_keys.push(key);
        resolved.push(path);
    }

    if resolved.is_empty() {
        return Err("Nenhum item válido selecionado para arrastar.".to_string());
    }

    Ok(resolved)
}

fn dedup_key(path: &str) -> String {
    if cfg!(windows) {
        path.to_ascii_lowercase()
    } else {
        path.to_string()
    }
}

/// Converte um caminho local em URI `file://` com percent-encoding (RFC 8089),
/// usada no formato `text/uri-list` no Linux.
#[allow(dead_code)]
pub fn path_to_file_uri(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let normalized = raw.replace('\\', "/");
    let mut out = String::with_capacity(normalized.len() + 16);
    out.push_str("file://");
    if !normalized.starts_with('/') {
        out.push('/');
    }
    for byte in normalized.as_bytes() {
        let is_unreserved =
            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/' | b':');
        if is_unreserved {
            out.push(*byte as char);
        } else {
            use std::fmt::Write;
            let _ = write!(&mut out, "%{byte:02X}");
        }
    }
    out
}

#[cfg(windows)]
fn drop_effect_label(effect: windows::Win32::System::Ole::DROPEFFECT) -> &'static str {
    use windows::Win32::System::Ole::{DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE};

    if (effect.0 & DROPEFFECT_MOVE.0) != 0 {
        "move"
    } else if (effect.0 & DROPEFFECT_COPY.0) != 0 {
        "copy"
    } else if (effect.0 & DROPEFFECT_LINK.0) != 0 {
        "link"
    } else {
        "none"
    }
}

#[cfg(windows)]
fn run_windows_drag(
    window: &tauri::WebviewWindow,
    paths: &[PathBuf],
) -> Result<DragOutOutcome, String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    use windows::core::PCWSTR;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::IDataObject;
    use windows::Win32::System::Ole::{
        OleInitialize, OleUninitialize, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK,
    };
    use windows::Win32::UI::Shell::{
        BHID_DataObject, ILCreateFromPathW, ILFree, SHCreateShellItemArrayFromIDLists, SHDoDragDrop,
    };

    struct OleGuard(bool);
    impl Drop for OleGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { OleUninitialize() };
            }
        }
    }

    // Garante OLE ativo na thread STA; se já estiver inicializado (S_FALSE),
    // o par OleInitialize/OleUninitialize mantém a contagem balanceada.
    let ole_init = unsafe { OleInitialize(None) };
    let _ole_guard = OleGuard(ole_init.is_ok());

    let mut raw_pidls = Vec::with_capacity(paths.len());
    for path in paths {
        let wide: Vec<u16> = OsStr::new(path)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let pidl = unsafe { ILCreateFromPathW(PCWSTR(wide.as_ptr())) };
        if pidl.is_null() {
            for prev in raw_pidls {
                unsafe { ILFree(Some(prev)) };
            }
            return Err(format!(
                "O Windows não conseguiu preparar '{}' para arraste.",
                path.display()
            ));
        }
        raw_pidls.push(pidl as *const _);
    }

    let array_res = unsafe { SHCreateShellItemArrayFromIDLists(&raw_pidls) };
    for pidl in raw_pidls {
        unsafe { ILFree(Some(pidl)) };
    }
    let shell_array = array_res
        .map_err(|e| format!("Não foi possível montar lista de itens para arraste: {e}"))?;

    let data_object: IDataObject = unsafe { shell_array.BindToHandler(None, &BHID_DataObject) }
        .map_err(|e| format!("Não foi possível criar dados de arraste do Shell: {e}"))?;

    let hwnd = window.hwnd().ok().map(|h| HWND(h.0));

    let allowed: DROPEFFECT = DROPEFFECT_COPY | DROPEFFECT_LINK;
    // `pdsrc = None`: o próprio Shell do Windows fornece IDropSource com imagem
    // nativa de arraste, suporte a Escape e alternância Copy/Link.
    let effect = unsafe { SHDoDragDrop(hwnd, &data_object, None, allowed) }
        .map_err(|err| format!("Falha ao executar arraste no Windows: {err}"))?;

    Ok(DragOutOutcome {
        effect: drop_effect_label(effect).to_string(),
    })
}

#[cfg(windows)]
async fn start_drag_native(
    window: tauri::WebviewWindow,
    paths: Vec<PathBuf>,
) -> Result<DragOutOutcome, String> {
    let (tx, rx) = std::sync::mpsc::channel::<Result<DragOutOutcome, String>>();
    let win_for_main = window.clone();
    window
        .run_on_main_thread(move || {
            let res = run_windows_drag(&win_for_main, &paths);
            let _ = tx.send(res);
        })
        .map_err(|e| format!("Não foi possível iniciar o arraste na janela principal: {e}"))?;

    tauri::async_runtime::spawn_blocking(move || {
        rx.recv()
            .map_err(|_| "Operação de arraste interrompida antes de concluir.".to_string())?
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(target_os = "linux")]
async fn start_drag_native(
    window: tauri::WebviewWindow,
    paths: Vec<PathBuf>,
) -> Result<DragOutOutcome, String> {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk::prelude::*;

    let uris: Vec<String> = paths.iter().map(|p| path_to_file_uri(p)).collect();
    let (tx, rx) = std::sync::mpsc::channel::<Result<DragOutOutcome, String>>();
    let win_for_main = window.clone();

    window
        .run_on_main_thread(move || {
            let result = (|| -> Result<DragOutOutcome, String> {
                let gtk_win = win_for_main
                    .gtk_window()
                    .map_err(|e| format!("Não foi possível acessar a janela GTK: {e}"))?;

                let entry = gtk::TargetEntry::new("text/uri-list", gtk::TargetFlags::empty(), 0);
                let targets = gtk::TargetList::new(&[entry]);

                let uris_for_get = uris.clone();
                let data_get_id = gtk_win.connect_drag_data_get(move |_, _, selection, _, _| {
                    let refs: Vec<&str> = uris_for_get.iter().map(|s| s.as_str()).collect();
                    selection.set_uris(&refs);
                });

                let data_get_slot = Rc::new(RefCell::new(Some(data_get_id)));
                let end_slot: Rc<RefCell<Option<gtk::glib::SignalHandlerId>>> =
                    Rc::new(RefCell::new(None));
                let end_slot_cb = Rc::clone(&end_slot);
                let data_get_slot_cb = Rc::clone(&data_get_slot);

                let end_id = gtk_win.connect_drag_end(move |w, _| {
                    if let Some(id) = data_get_slot_cb.borrow_mut().take() {
                        w.disconnect(id);
                    }
                    if let Some(id) = end_slot_cb.borrow_mut().take() {
                        w.disconnect(id);
                    }
                });
                *end_slot.borrow_mut() = Some(end_id);

                let actions = gtk::gdk::DragAction::COPY | gtk::gdk::DragAction::LINK;
                let started = gtk_win
                    .drag_begin_with_coordinates(&targets, actions, 1, None, -1, -1)
                    .is_some();

                if !started {
                    if let Some(id) = data_get_slot.borrow_mut().take() {
                        gtk_win.disconnect(id);
                    }
                    if let Some(id) = end_slot.borrow_mut().take() {
                        gtk_win.disconnect(id);
                    }
                    return Ok(DragOutOutcome {
                        effect: "none".to_string(),
                    });
                }

                Ok(DragOutOutcome {
                    effect: "copy".to_string(),
                })
            })();
            let _ = tx.send(result);
        })
        .map_err(|e| format!("Não foi possível iniciar o arraste na janela principal: {e}"))?;

    tauri::async_runtime::spawn_blocking(move || {
        rx.recv()
            .map_err(|_| "Operação de arraste interrompida antes de concluir.".to_string())?
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(not(any(windows, target_os = "linux")))]
async fn start_drag_native(
    _window: tauri::WebviewWindow,
    _paths: Vec<PathBuf>,
) -> Result<DragOutOutcome, String> {
    Err("Arrastar arquivos para outros aplicativos ainda não está disponível neste sistema operacional.".to_string())
}

#[tauri::command]
pub async fn explorer_start_drag(
    window: tauri::WebviewWindow,
    paths: Vec<String>,
) -> Result<DragOutOutcome, String> {
    let started = Instant::now();
    let validated = tauri::async_runtime::spawn_blocking(move || validate_drag_paths(&paths))
        .await
        .map_err(|e| e.to_string())
        .and_then(|inner| inner);

    let result = match validated {
        Ok(valid_paths) => start_drag_native(window, valid_paths).await,
        Err(err) => Err(err),
    };

    crate::debug::record_result(
        "file_explorer_start_drag",
        started.elapsed().as_millis(),
        &result,
        "Falha ao arrastar item para fora do explorador",
    );
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(1);

    fn temp_dir(label: &str) -> PathBuf {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("pulse_drag_{label}_{}_{}", std::process::id(), id));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn validate_drag_paths_rejects_empty_virtual_and_missing() {
        assert!(validate_drag_paths(&[]).is_err());
        assert!(validate_drag_paths(&["smb://servidor/pasta".to_string()]).is_err());
        assert!(validate_drag_paths(&["/caminho/inexistente/pulse_404.txt".to_string()]).is_err());
    }

    #[test]
    fn validate_drag_paths_accepts_existing_and_deduplicates() {
        let dir = temp_dir("valid");
        let file = dir.join("relatorio.pdf");
        fs::write(&file, b"ok").unwrap();

        let p = file.to_string_lossy().into_owned();
        let out = validate_drag_paths(&[p.clone(), p]).unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0], file);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn path_to_file_uri_encodes_spaces_and_special_chars() {
        let uri = path_to_file_uri(Path::new("/home/dev/Meus Docs/relatório #1.pdf"));
        assert_eq!(
            uri,
            "file:///home/dev/Meus%20Docs/relat%C3%B3rio%20%231.pdf"
        );
    }
}
