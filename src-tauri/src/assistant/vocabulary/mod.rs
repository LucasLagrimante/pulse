//! Palavras aprendidas por modelo de voz a partir do histórico de ditados e
//! das reuniões gravadas, aplicadas nos dois. Veja [`learn`] para como são
//! descobertas, [`meetings`] para como as reuniões entram e [`store`] para
//! onde ficam.

pub mod learn;
pub mod meetings;
pub mod store;

pub use store::{apply_learned_spellings, custom_words_for};

use super::config::DictationConfig;

/// O vocabulário de uma transcrição (ditado ou reunião) feita no modelo
/// `model_id` e as grafias aprendidas a trocar localmente. Com as palavras
/// aprendidas desligadas, só o manual.
pub fn for_model(
    cfg: &DictationConfig,
    model_id: Option<&str>,
) -> (Vec<String>, Vec<(String, String)>) {
    if !cfg.learned_words_enabled {
        return (cfg.custom_words.clone(), Vec::new());
    }
    (
        custom_words_for(model_id, &cfg.custom_words),
        store::learned_spellings(model_id),
    )
}
