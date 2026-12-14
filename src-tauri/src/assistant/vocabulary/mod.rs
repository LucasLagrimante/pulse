//! Palavras aprendidas por modelo de voz a partir do histórico de ditados.
//! Veja [`learn`] para como são descobertas e [`store`] para onde ficam.

pub mod learn;
pub mod store;

pub use store::custom_words_for;
