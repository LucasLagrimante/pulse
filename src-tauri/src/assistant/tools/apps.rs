//! Tool `abrir_app`: abre só itens do índice de apps do Pulse Runner.
//! Nunca executa comando arbitrário vindo do modelo.

use crate::launcher::indexer;

/// Pontuação mínima para abrir sem perguntar (escala de `indexer::score_match`:
/// 360 = contém o nome, 540+ = começo de palavra).
const MIN_SCORE: i32 = 300;

pub struct OpenResult {
    pub ok: bool,
    pub message: String,
    pub title: Option<String>,
}

pub fn open_app(name: &str) -> OpenResult {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return OpenResult {
            ok: false,
            message: "Nome de app inválido.".into(),
            title: None,
        };
    }
    let response = indexer::query_sync(name, Some("apps"));
    let apps: Vec<_> = response
        .items
        .into_iter()
        .filter(|i| i.kind == "app")
        .collect();
    let Some(best) = apps.first().filter(|i| i.score >= MIN_SCORE) else {
        let options: Vec<String> = apps.iter().take(3).map(|i| i.title.clone()).collect();
        return OpenResult {
            ok: false,
            message: if options.is_empty() {
                format!("Nenhum app instalado parecido com \"{name}\".")
            } else {
                format!(
                    "Não tenho certeza de qual app é \"{name}\". Parecidos: {}.",
                    options.join(", ")
                )
            },
            title: None,
        };
    };
    match crate::launcher::launch_item(&best.kind, &best.target) {
        Ok(()) => {
            indexer::record_usage(&best.id, &best.kind, &best.title, &best.target);
            OpenResult {
                ok: true,
                message: format!("App aberto: {}.", best.title),
                title: Some(best.title.clone()),
            }
        }
        Err(e) => OpenResult {
            ok: false,
            message: format!("Não consegui abrir {}: {e}", best.title),
            title: Some(best.title.clone()),
        },
    }
}
