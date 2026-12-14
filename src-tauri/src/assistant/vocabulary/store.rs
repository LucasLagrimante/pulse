//! Palavras aprendidas por modelo de reconhecimento de voz, guardadas em
//! `assistant/learned-vocabulary.json`, venham de ditados ou de reuniões.
//! Somam-se ao vocabulário manual no ditado e na reunião, mas só quando
//! aquele modelo é o que transcreve: cada modelo erra palavras diferentes.
//!
//! Cada palavra conta em quantos trechos (ditados ou falas de reunião) o
//! modelo a errou, para as mais fortes
//! (as mais erradas) virem primeiro e sobreviverem ao limite. Termos que a IA
//! viu errados mas não soube corrigir (um produto interno que nenhum modelo
//! conhece) esperam como suspeitos, para o usuário nomear ou dispensar.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

const FILE_NAME: &str = "learned-vocabulary.json";
/// Grafias que o modelo usou, guardadas por palavra.
const MAX_HEARD_AS: usize = 6;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LearnedWord {
    pub word: String,
    /// Trechos (ditados ou falas de reunião) em que o modelo a errou.
    pub count: u32,
    /// Como o modelo escreveu, da mais recente para a mais antiga.
    #[serde(default)]
    pub heard_as: Vec<String>,
    /// Última vez em que foi errada, segundos Unix.
    #[serde(default)]
    pub last_seen: i64,
}

/// Termo que a IA viu errado mas não soube corrigir.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Suspect {
    /// O termo como o modelo escreveu.
    pub heard_as: String,
    /// Ditados em que apareceu.
    pub count: u32,
    /// Trecho curto em volta dele, do ditado mais recente.
    #[serde(default)]
    pub context: String,
    #[serde(default)]
    pub last_seen: i64,
    /// Dispensado pelo usuário: fica guardado para não voltar, nunca aparece.
    #[serde(default)]
    pub dismissed: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelVocabulary {
    #[serde(default)]
    pub words: Vec<LearnedWord>,
    #[serde(default)]
    pub suspects: Vec<Suspect>,
}

impl ModelVocabulary {
    fn is_empty(&self) -> bool {
        self.words.is_empty() && self.suspects.is_empty()
    }

    /// Pares (grafia ouvida, palavra certa), das grafias mais longas para as
    /// mais curtas. Ver [`learned_spellings`].
    pub fn spellings(&self) -> Vec<(String, String)> {
        let mut pairs: Vec<(String, String)> = Vec::new();
        for word in &self.words {
            for heard in &word.heard_as {
                let heard = heard.trim();
                let lower = heard.to_lowercase();
                if heard.chars().filter(|c| c.is_alphanumeric()).count() < 4
                    || lower == word.word.to_lowercase()
                    || pairs.iter().any(|(h, _)| h.to_lowercase() == lower)
                {
                    continue;
                }
                pairs.push((heard.to_owned(), word.word.clone()));
            }
        }
        pairs.sort_by_key(|(heard, _)| std::cmp::Reverse(heard.chars().count()));
        pairs
    }

    /// As palavras, das mais fortes para as mais fracas: mais erradas, depois
    /// mais recentes.
    pub fn words_by_strength(&self) -> Vec<String> {
        let mut words: Vec<&LearnedWord> = self.words.iter().collect();
        words.sort_by(|a, b| b.count.cmp(&a.count).then(b.last_seen.cmp(&a.last_seen)));
        words.into_iter().map(|w| w.word.clone()).collect()
    }

    pub fn word_index(&self, word: &str) -> Option<usize> {
        let word = word.to_lowercase();
        self.words
            .iter()
            .position(|w| w.word.to_lowercase() == word)
    }

    fn suspect_index(&self, heard_as: &str) -> Option<usize> {
        let heard_as = heard_as.to_lowercase();
        self.suspects
            .iter()
            .position(|s| s.heard_as.to_lowercase() == heard_as)
    }
}

/// Palavra errada em `dictations` ditados de uma execução.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub word: String,
    pub heard_as: Vec<String>,
    pub dictations: u32,
}

/// Termo que a IA não soube corrigir, visto em `dictations` ditados.
#[derive(Clone, Debug, PartialEq)]
pub struct SuspectHit {
    pub heard_as: String,
    pub context: String,
    pub dictations: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LearnedVocabulary {
    /// Palavras aprendidas e suspeitos por id do modelo de voz.
    #[serde(default)]
    pub models: BTreeMap<String, ModelVocabulary>,
    /// Modelo que retranscreve o histórico; `None` escolhe o mais preciso
    /// instalado.
    #[serde(default)]
    pub reference_model: Option<String>,
}

static CACHE: Mutex<Option<LearnedVocabulary>> = Mutex::new(None);

fn file_path() -> PathBuf {
    crate::storage::paths::pulse_local_dir()
        .join("assistant")
        .join(FILE_NAME)
}

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// O vocabulário aprendido; vazio quando o arquivo falta ou não é legível.
pub fn load() -> LearnedVocabulary {
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(vocabulary) = cache.as_ref() {
        return vocabulary.clone();
    }
    let vocabulary = std::fs::read_to_string(file_path())
        .ok()
        .and_then(|text| serde_json::from_str::<LearnedVocabulary>(&text).ok())
        .unwrap_or_default();
    *cache = Some(vocabulary.clone());
    vocabulary
}

/// Altera o vocabulário aprendido e salva, devolvendo o novo estado.
pub fn update(change: impl FnOnce(&mut LearnedVocabulary)) -> Result<LearnedVocabulary, String> {
    let mut vocabulary = load();
    change(&mut vocabulary);
    vocabulary.models.retain(|_, model| !model.is_empty());

    let path = file_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(&vocabulary).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, text)
        .map_err(|e| format!("Falha ao salvar as palavras aprendidas: {e}"))?;
    std::fs::rename(&tmp, &path)
        .map_err(|e| format!("Falha ao salvar as palavras aprendidas: {e}"))?;

    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some(vocabulary.clone());
    Ok(vocabulary)
}

/// Grafias que o modelo `model_id` usou para cada palavra aprendida, como
/// pares (ouvido, certo), das mais longas para as mais curtas. São o que
/// corrige o ditado sem IA: "jay que grid" não está a uma letra de "jqGrid".
/// Grafias de menos de 4 letras ficam de fora, para não trocar palavra comum.
pub fn learned_spellings(model_id: Option<&str>) -> Vec<(String, String)> {
    model_id
        .and_then(|id| load().models.get(id).map(ModelVocabulary::spellings))
        .unwrap_or_default()
}

/// Troca em `text` cada grafia ouvida pela palavra certa, só como palavras
/// inteiras e sem diferenciar maiúsculas.
pub fn apply_learned_spellings(text: &str, pairs: &[(String, String)]) -> String {
    let mut out = text.to_owned();
    for (heard, word) in pairs {
        let pattern = format!(
            r"(?i)(^|[^\p{{L}}\p{{N}}]){}($|[^\p{{L}}\p{{N}}])",
            regex::escape(heard).replace(' ', r"\s+")
        );
        let Ok(re) = regex::Regex::new(&pattern) else {
            continue;
        };
        if re.is_match(word) {
            continue;
        }
        // Uma segunda passada pega a ocorrência colada na anterior (o
        // separador é consumido na primeira).
        for _ in 0..2 {
            let next = re
                .replace_all(&out, |c: &regex::Captures| {
                    format!("{}{}{}", &c[1], word, &c[2])
                })
                .into_owned();
            if next == out {
                break;
            }
            out = next;
        }
    }
    out
}

/// O vocabulário de um ditado no modelo `model_id`: o do usuário, depois o
/// aprendido para aquele modelo, dos mais fortes para os mais fracos. Só o
/// ditado usa: a reunião lê apenas o vocabulário manual.
pub fn custom_words_for(model_id: Option<&str>, manual: &[String]) -> Vec<String> {
    let Some(model_id) = model_id else {
        return manual.to_vec();
    };
    match load().models.get(model_id) {
        Some(learned) => merge_words(manual, &learned.words_by_strength()),
        None => manual.to_vec(),
    }
}

/// `first` seguido das palavras de `second` que ele ainda não tem, sem
/// diferenciar maiúsculas.
pub fn merge_words(first: &[String], second: &[String]) -> Vec<String> {
    let mut merged = first.to_vec();
    for word in second {
        if !contains_ignoring_case(&merged, word) {
            merged.push(word.clone());
        }
    }
    merged
}

pub fn contains_ignoring_case(words: &[String], word: &str) -> bool {
    let word = word.to_lowercase();
    words.iter().any(|w| w.to_lowercase() == word)
}

/// Põe as grafias `new` na frente de `heard_as`, sem repetir, guardando poucas.
fn merge_heard_as(heard_as: &mut Vec<String>, new: &[String], word: &str) {
    for spelling in new.iter().rev() {
        let spelling = spelling.trim();
        if spelling.is_empty() || spelling.to_lowercase() == word.to_lowercase() {
            continue;
        }
        let lower = spelling.to_lowercase();
        heard_as.retain(|h| h.to_lowercase() != lower);
        heard_as.insert(0, spelling.to_string());
    }
    heard_as.truncate(MAX_HEARD_AS);
}

/// Soma `hits` nas palavras de um modelo, criando as novas. Um suspeito
/// escrito como uma das grafias do acerto fica resolvido e se junta à palavra.
/// Além de `max` palavras, saem as mais fracas: menos erradas, depois as mais
/// antigas.
pub fn record_hits(model: &mut ModelVocabulary, hits: &[Hit], now: i64, max: usize) {
    for hit in hits {
        let mut count = hit.dictations;
        for spelling in &hit.heard_as {
            if let Some(index) = model.suspect_index(spelling) {
                let suspect = model.suspects.remove(index);
                if !suspect.dismissed {
                    count += suspect.count;
                }
            }
        }
        match model.word_index(&hit.word) {
            Some(index) => {
                let word = &mut model.words[index];
                word.count += count;
                word.last_seen = now;
                let name = word.word.clone();
                merge_heard_as(&mut word.heard_as, &hit.heard_as, &name);
            }
            None => {
                let mut heard_as = Vec::new();
                merge_heard_as(&mut heard_as, &hit.heard_as, &hit.word);
                model.words.push(LearnedWord {
                    word: hit.word.clone(),
                    count,
                    heard_as,
                    last_seen: now,
                });
            }
        }
    }
    keep_strongest(&mut model.words, max, |w| (w.count, w.last_seen));
}

/// Soma `suspects` nos suspeitos de um modelo, criando os novos. Dispensados
/// continuam dispensados. Além de `max`, saem os mais fracos.
pub fn record_suspects(model: &mut ModelVocabulary, suspects: &[SuspectHit], now: i64, max: usize) {
    for hit in suspects {
        match model.suspect_index(&hit.heard_as) {
            Some(index) => {
                let suspect = &mut model.suspects[index];
                if suspect.dismissed {
                    continue;
                }
                suspect.count += hit.dictations;
                suspect.last_seen = now;
                if !hit.context.is_empty() {
                    suspect.context = hit.context.clone();
                }
            }
            None => model.suspects.push(Suspect {
                heard_as: hit.heard_as.clone(),
                count: hit.dictations,
                context: hit.context.clone(),
                last_seen: now,
                dismissed: false,
            }),
        }
    }
    keep_strongest(&mut model.suspects, max, |s| (s.count, s.last_seen));
}

/// Tira as entradas mais fracas (menor `strength`) além de `max`.
fn keep_strongest<T>(items: &mut Vec<T>, max: usize, strength: impl Fn(&T) -> (u32, i64)) {
    while items.len() > max {
        let Some(weakest) = items
            .iter()
            .enumerate()
            .min_by_key(|(_, item)| strength(item))
            .map(|(index, _)| index)
        else {
            return;
        };
        items.remove(weakest);
    }
}

/// Corrige a grafia de uma palavra aprendida, mantendo o contador. Se `new`
/// já existe, as duas se juntam.
pub fn rename_word(model: &mut ModelVocabulary, old: &str, new: &str) {
    let new = new.trim();
    let Some(index) = model.word_index(old) else {
        return;
    };
    if new.is_empty() || model.words[index].word == new {
        return;
    }
    match model.word_index(new) {
        Some(other) if other != index => {
            let old = model.words.remove(index);
            let other = if other > index { other - 1 } else { other };
            let target = &mut model.words[other];
            target.count += old.count;
            target.last_seen = target.last_seen.max(old.last_seen);
            let mut spellings = old.heard_as;
            spellings.push(old.word);
            let name = target.word.clone();
            merge_heard_as(&mut target.heard_as, &spellings, &name);
        }
        _ => {
            let word = &mut model.words[index];
            let previous = std::mem::replace(&mut word.word, new.to_string());
            // Só mudar maiúsculas não é uma grafia que o modelo escreveu.
            if previous.to_lowercase() != new.to_lowercase() {
                merge_heard_as(&mut word.heard_as, &[previous], new);
            }
        }
    }
}

/// O usuário nomeou um suspeito: vira palavra aprendida com o contador dele.
pub fn resolve_suspect(
    model: &mut ModelVocabulary,
    heard_as: &str,
    word: &str,
    now: i64,
    max: usize,
) {
    let word = word.trim();
    if word.is_empty() {
        return;
    }
    let Some(index) = model.suspect_index(heard_as) else {
        return;
    };
    let suspect = model.suspects.remove(index);
    let hit = Hit {
        word: word.to_string(),
        heard_as: vec![suspect.heard_as],
        dictations: suspect.count,
    };
    record_hits(model, &[hit], now, max);
}

pub fn dismiss_suspect(model: &mut ModelVocabulary, heard_as: &str) {
    if let Some(index) = model.suspect_index(heard_as) {
        model.suspects[index].dismissed = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|w| w.to_string()).collect()
    }

    fn hit(word: &str, heard_as: &[&str], dictations: u32) -> Hit {
        Hit {
            word: word.into(),
            heard_as: words(heard_as),
            dictations,
        }
    }

    fn suspect(heard_as: &str, dictations: u32) -> SuspectHit {
        SuspectHit {
            heard_as: heard_as.into(),
            context: format!("... {heard_as} ..."),
            dictations,
        }
    }

    #[test]
    fn grafia_ouvida_vira_a_palavra_certa_sem_ia() {
        let model = ModelVocabulary {
            words: vec![
                LearnedWord {
                    word: "jqGrid".into(),
                    count: 3,
                    heard_as: words(&["jay que grid", "JQ grid"]),
                    last_seen: 1,
                },
                LearnedWord {
                    word: "Siplan".into(),
                    count: 1,
                    heard_as: words(&["sisplan", "sip", "siplan"]),
                    last_seen: 1,
                },
            ],
            suspects: Vec::new(),
        };
        let pairs = model.spellings();
        // "sip" é curta demais; "siplan" só muda a caixa e o ditado já resolve.
        assert_eq!(pairs.len(), 3);
        assert_eq!(pairs[0].0, "jay que grid");
        let text = "Abre o Jay que  grid no sisplan, sisplan. Sisplanejar não, sip não.";
        assert_eq!(
            apply_learned_spellings(text, &pairs),
            "Abre o jqGrid no Siplan, Siplan. Sisplanejar não, sip não."
        );
    }

    #[test]
    fn palavra_certa_que_contem_a_grafia_nao_e_trocada() {
        let pairs = vec![("code".to_owned(), "Claude code".to_owned())];
        assert_eq!(apply_learned_spellings("o code", &pairs), "o code");
    }

    #[test]
    fn aprendidas_vem_depois_das_manuais_sem_repetir() {
        let merged = merge_words(&words(&["Siplan", "jqGrid"]), &words(&["siplan", "Pulse"]));
        assert_eq!(merged, words(&["Siplan", "jqGrid", "Pulse"]));
    }

    #[test]
    fn acertos_somam_e_as_mais_fortes_vem_primeiro() {
        let mut model = ModelVocabulary::default();
        record_hits(&mut model, &[hit("jqGrid", &["jay que grid"], 1)], 10, 40);
        record_hits(&mut model, &[hit("Siplan", &["si plan"], 1)], 20, 40);
        record_hits(&mut model, &[hit("JQGRID", &["jota que grid"], 2)], 30, 40);

        assert_eq!(model.words_by_strength(), words(&["jqGrid", "Siplan"]));
        let jq = &model.words[model.word_index("jqgrid").unwrap()];
        assert_eq!(jq.count, 3);
        assert_eq!(jq.last_seen, 30);
        assert_eq!(jq.heard_as, words(&["jota que grid", "jay que grid"]));
    }

    #[test]
    fn no_limite_sai_a_mais_fraca_e_nao_a_mais_antiga() {
        let mut model = ModelVocabulary::default();
        record_hits(&mut model, &[hit("forte", &[], 5)], 1, 2);
        record_hits(&mut model, &[hit("fraca", &[], 1)], 2, 2);
        record_hits(&mut model, &[hit("nova", &[], 1)], 3, 2);
        assert_eq!(model.words_by_strength(), words(&["forte", "nova"]));
    }

    #[test]
    fn suspeito_resolvido_por_um_acerto_se_junta_a_palavra() {
        let mut model = ModelVocabulary::default();
        record_suspects(&mut model, &[suspect("plano x", 3)], 1, 40);
        record_hits(&mut model, &[hit("PlanoX", &["Plano X"], 1)], 2, 40);
        assert!(model.suspects.is_empty());
        assert_eq!(model.words[0].count, 4);
    }

    #[test]
    fn suspeitos_somam_e_dispensados_ficam_quietos() {
        let mut model = ModelVocabulary::default();
        record_suspects(&mut model, &[suspect("sisplan", 1)], 1, 40);
        record_suspects(&mut model, &[suspect("Sisplan", 2)], 2, 40);
        assert_eq!(model.suspects[0].count, 3);

        dismiss_suspect(&mut model, "SISPLAN");
        record_suspects(&mut model, &[suspect("sisplan", 1)], 3, 40);
        assert_eq!(model.suspects[0].count, 3);
        assert!(model.suspects[0].dismissed);
    }

    #[test]
    fn nomear_um_suspeito_vira_palavra_com_o_contador() {
        let mut model = ModelVocabulary::default();
        record_suspects(&mut model, &[suspect("sisplan", 3)], 1, 40);
        resolve_suspect(&mut model, "sisplan", "Siplan", 5, 40);
        assert!(model.suspects.is_empty());
        assert_eq!(model.words[0].word, "Siplan");
        assert_eq!(model.words[0].count, 3);
        assert_eq!(model.words[0].heard_as, words(&["sisplan"]));
    }

    #[test]
    fn renomear_mantem_o_contador_e_junta_com_palavra_existente() {
        let mut model = ModelVocabulary::default();
        record_hits(&mut model, &[hit("Jquery", &["jei query"], 2)], 1, 40);
        record_hits(&mut model, &[hit("jqGrid", &[], 1)], 2, 40);

        rename_word(&mut model, "Jquery", "jQuery");
        assert_eq!(model.words[0].word, "jQuery");
        assert_eq!(model.words[0].heard_as, words(&["jei query"]));

        rename_word(&mut model, "jQuery", "jqgrid");
        assert_eq!(model.words.len(), 1);
        assert_eq!(model.words[0].word, "jqGrid");
        assert_eq!(model.words[0].count, 3);
        assert_eq!(model.words[0].heard_as, words(&["jei query", "jQuery"]));
    }

    #[test]
    fn arquivo_faz_ida_e_volta() {
        let mut vocabulary = LearnedVocabulary::default();
        record_hits(
            vocabulary.models.entry("m".into()).or_default(),
            &[hit("Siplan", &["si plan"], 2)],
            1,
            40,
        );
        vocabulary.reference_model = Some("whisper-turbo".into());
        let text = serde_json::to_string(&vocabulary).unwrap();
        assert!(text.contains("\"referenceModel\""));
        let again: LearnedVocabulary = serde_json::from_str(&text).unwrap();
        assert_eq!(again, vocabulary);
    }
}
