//! Memória do usuário em dois arquivos Markdown, pequenos e com teto rígido
//! (modelo do Hermes Agent: perfil ~1.375 e memória ~2.200 caracteres):
//!
//! - `SOUL.md` (alma): quem o usuário é e como quer ser tratado; muda pouco.
//! - `MEMORY.md` (memória): contexto em andamento (projetos, planos, situação
//!   atual); entra e sai com mais frequência.
//!
//! Os dois vão inteiros no prompt de toda pergunta (~1.300 tokens no máximo).
//! A curadoria ("sonho") lê os dois com o uso de cada um, consolida quando
//! enchem e **promove** para a alma o que se mostrou estável na memória.
//!
//! - Um fato por linha (`- …`); o usuário edita pelo Hub ou no próprio
//!   arquivo. Linha sem origem conhecida conta como escrita por ele e a
//!   curadoria nunca a reescreve, move nem apaga.
//! - Conversas **não** vão para o disco: a curadoria lê só o histórico em
//!   memória desta execução.
//! - Todo texto passa pelo bloqueio de credenciais/CPF antes de ser salvo.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

/// Teto da alma (caracteres dos itens), igual ao `USER.md` do Hermes.
pub const SOUL_LIMIT: usize = 1375;
/// Teto da memória (caracteres dos itens), igual ao `MEMORY.md` do Hermes.
pub const MEMORY_LIMIT: usize = 2200;
/// Tamanho máximo de um item.
pub const MAX_TEXT: usize = 200;
/// Trocas lidas por curadoria (as mais recentes) e corte de cada resposta.
pub const CURATION_TURNS: usize = 30;
const CURATION_ANSWER_CHARS: usize = 500;

/// Origem: curadoria automática, pedido em conversa ou escrito à mão.
pub const SOURCE_AUTO: &str = "curadoria";
pub const SOURCE_ASKED: &str = "pedido";
pub const SOURCE_MANUAL: &str = "manual";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[serde(rename = "alma")]
    Soul,
    #[serde(rename = "memoria")]
    Memory,
}

impl Kind {
    pub fn parse(raw: &str) -> Option<Kind> {
        match raw.trim().to_lowercase().as_str() {
            "alma" | "soul" => Some(Kind::Soul),
            "memoria" | "memória" | "memory" => Some(Kind::Memory),
            _ => None,
        }
    }

    pub fn limit(self) -> usize {
        match self {
            Kind::Soul => SOUL_LIMIT,
            Kind::Memory => MEMORY_LIMIT,
        }
    }

    fn file_name(self) -> &'static str {
        match self {
            Kind::Soul => "SOUL.md",
            Kind::Memory => "MEMORY.md",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Kind::Soul => "Alma",
            Kind::Memory => "Memória",
        }
    }

    fn header(self) -> String {
        let what = match self {
            Kind::Soul => "quem é o usuário e como ele quer ser tratado (estável)",
            Kind::Memory => "contexto em andamento: projetos, planos e situação atual",
        };
        format!(
            "# {} do Pulse Assistente — {what}\n\n<!-- Um fato por linha, começando com \"- \". Limite: {} caracteres somando os itens. -->\n\n",
            self.label(),
            self.limit()
        )
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MemoryItem {
    pub id: String,
    pub text: String,
    pub source: String,
}

/// Origem dos itens (pelo texto normalizado) e data da última curadoria.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Meta {
    pub sources: HashMap<String, String>,
    pub last_curation_ms: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Store {
    pub soul: Vec<MemoryItem>,
    pub memory: Vec<MemoryItem>,
    pub last_curation_ms: Option<i64>,
}

impl Store {
    pub fn items(&self, kind: Kind) -> &Vec<MemoryItem> {
        match kind {
            Kind::Soul => &self.soul,
            Kind::Memory => &self.memory,
        }
    }

    fn items_mut(&mut self, kind: Kind) -> &mut Vec<MemoryItem> {
        match kind {
            Kind::Soul => &mut self.soul,
            Kind::Memory => &mut self.memory,
        }
    }

    pub fn used(&self, kind: Kind) -> usize {
        used_chars(self.items(kind))
    }

    fn find(&self, id: &str) -> Option<(Kind, usize)> {
        [Kind::Soul, Kind::Memory].into_iter().find_map(|k| {
            self.items(k)
                .iter()
                .position(|i| i.id == id)
                .map(|p| (k, p))
        })
    }

    fn contains_text(&self, text: &str) -> bool {
        let key = normalized(text);
        self.soul
            .iter()
            .chain(self.memory.iter())
            .any(|i| normalized(&i.text) == key)
    }
}

pub fn used_chars(items: &[MemoryItem]) -> usize {
    items.iter().map(|i| i.text.chars().count()).sum()
}

static LOCK: Mutex<()> = Mutex::new(());

fn dir() -> PathBuf {
    crate::storage::paths::pulse_local_dir().join("assistant")
}

pub fn file_path(kind: Kind) -> PathBuf {
    dir().join(kind.file_name())
}

fn meta_path() -> PathBuf {
    dir().join("memory-meta.json")
}

/// Uma linha limpa: espaços colapsados, sem marcador de lista, sem
/// credenciais, no máximo `MAX_TEXT` caracteres. `None` se ficar vazia.
pub fn clean_text(raw: &str) -> Option<String> {
    let one_line = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = one_line
        .trim_start_matches(['-', '*', '•', ' '])
        .trim()
        .to_owned();
    let redacted = super::secrets::redact_text(&trimmed).text;
    let text: String = redacted.chars().take(MAX_TEXT).collect();
    let text = text.trim().to_owned();
    (!text.is_empty()).then_some(text)
}

fn normalized(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// ID estável (FNV-1a do arquivo + texto normalizado).
fn item_id(kind: Kind, text: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let prefix = match kind {
        Kind::Soul => "a:",
        Kind::Memory => "m:",
    };
    for byte in prefix.bytes().chain(normalized(text).bytes()) {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{}{hash:012x}", &prefix[..1])
}

fn make_item(kind: Kind, text: String, source: &str) -> MemoryItem {
    MemoryItem {
        id: item_id(kind, &text),
        text,
        source: source.to_owned(),
    }
}

/// Itens de um arquivo Markdown: só linhas de lista (`- ` ou `* `).
pub fn parse_markdown(kind: Kind, content: &str, meta: &Meta) -> Vec<MemoryItem> {
    let mut out: Vec<MemoryItem> = Vec::new();
    for line in content.lines() {
        let line = line.trim();
        let Some(body) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) else {
            continue;
        };
        let Some(text) = clean_text(body) else {
            continue;
        };
        if out.iter().any(|i| normalized(&i.text) == normalized(&text)) {
            continue;
        }
        let source = meta
            .sources
            .get(&normalized(&text))
            .cloned()
            .unwrap_or_else(|| SOURCE_MANUAL.to_owned());
        out.push(make_item(kind, text, &source));
    }
    out
}

pub fn render_markdown(kind: Kind, items: &[MemoryItem]) -> String {
    let mut out = kind.header();
    for item in items {
        out.push_str("- ");
        out.push_str(&item.text);
        out.push('\n');
    }
    out
}

fn read_meta() -> Meta {
    fs::read_to_string(meta_path())
        .ok()
        .and_then(|c| serde_json::from_str::<Meta>(&c).ok())
        .unwrap_or_default()
}

fn write_atomic(path: &PathBuf, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, content).map_err(|e| format!("Não foi possível salvar a memória: {e}"))?;
    fs::rename(&tmp, path).map_err(|e| format!("Não foi possível salvar a memória: {e}"))
}

/// Versão anterior (lista única em `memory.json`): vira `MEMORY.md` uma vez.
fn migrate_legacy(meta: &mut Meta) -> Vec<MemoryItem> {
    let legacy = dir().join("memory.json");
    let Ok(content) = fs::read_to_string(&legacy) else {
        return Vec::new();
    };
    let value: Value = serde_json::from_str(&content).unwrap_or(Value::Null);
    let mut items: Vec<MemoryItem> = Vec::new();
    for raw in value["items"].as_array().into_iter().flatten() {
        let Some(text) = raw["text"].as_str().and_then(clean_text) else {
            continue;
        };
        if used_chars(&items) + text.chars().count() > MEMORY_LIMIT {
            break;
        }
        let source = raw["source"].as_str().unwrap_or(SOURCE_MANUAL).to_owned();
        meta.sources.insert(normalized(&text), source.clone());
        items.push(make_item(Kind::Memory, text, &source));
    }
    if meta.last_curation_ms.is_none() {
        meta.last_curation_ms = value["lastCurationMs"].as_i64();
    }
    let _ = fs::rename(&legacy, legacy.with_extension("json.migrado"));
    items
}

fn read_unlocked() -> Store {
    let mut meta = read_meta();
    let read = |kind: Kind, meta: &Meta| {
        fs::read_to_string(file_path(kind))
            .ok()
            .map(|c| parse_markdown(kind, &c, meta))
    };
    let soul = read(Kind::Soul, &meta).unwrap_or_default();
    let memory = match read(Kind::Memory, &meta) {
        Some(items) => items,
        None => {
            let migrated = migrate_legacy(&mut meta);
            if !migrated.is_empty() {
                let store = Store {
                    soul: soul.clone(),
                    memory: migrated.clone(),
                    last_curation_ms: meta.last_curation_ms,
                };
                let _ = write_unlocked(&store);
            }
            migrated
        }
    };
    Store {
        soul,
        memory,
        last_curation_ms: meta.last_curation_ms,
    }
}

fn write_unlocked(store: &Store) -> Result<(), String> {
    for kind in [Kind::Soul, Kind::Memory] {
        write_atomic(&file_path(kind), &render_markdown(kind, store.items(kind)))?;
    }
    // Só a origem do que não é manual: linha desconhecida = do usuário.
    let mut meta = Meta {
        sources: HashMap::new(),
        last_curation_ms: store.last_curation_ms,
    };
    for item in store.soul.iter().chain(store.memory.iter()) {
        if item.source != SOURCE_MANUAL {
            meta.sources
                .insert(normalized(&item.text), item.source.clone());
        }
    }
    let content = serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?;
    write_atomic(&meta_path(), &content)
}

fn modify<T>(f: impl FnOnce(&mut Store) -> Result<T, String>) -> Result<T, String> {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut store = read_unlocked();
    let out = f(&mut store)?;
    write_unlocked(&store)?;
    Ok(out)
}

pub fn load() -> Store {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    read_unlocked()
}

fn full_error(kind: Kind, store: &Store, extra: usize) -> String {
    format!(
        "{} cheia: {} de {} caracteres; este item tem {extra}. Resuma ou apague um item antes.",
        kind.label(),
        store.used(kind),
        kind.limit()
    )
}

/// Acrescenta respeitando o teto. Na memória, um pedido automático tira os
/// itens automáticos mais antigos para caber; na alma (e para o que o
/// usuário escreve) o teto recusa, para nada sumir sem ele ver.
pub fn add_to(
    store: &mut Store,
    kind: Kind,
    text: &str,
    source: &str,
) -> Result<MemoryItem, String> {
    let text = clean_text(text).ok_or("Escreva algo para lembrar.")?;
    if store.contains_text(&text) {
        let key = normalized(&text);
        let existing = store
            .soul
            .iter()
            .chain(store.memory.iter())
            .find(|i| normalized(&i.text) == key)
            .cloned();
        return existing.ok_or_else(|| "Item repetido.".into());
    }
    let size = text.chars().count();
    if kind == Kind::Memory && source != SOURCE_MANUAL {
        while store.used(kind) + size > kind.limit() {
            let Some(oldest) = store.memory.iter().position(|i| i.source != SOURCE_MANUAL) else {
                break;
            };
            store.memory.remove(oldest);
        }
    }
    if store.used(kind) + size > kind.limit() {
        return Err(full_error(kind, store, size));
    }
    let item = make_item(kind, text, source);
    store.items_mut(kind).push(item.clone());
    Ok(item)
}

pub fn add(kind: Kind, text: &str, source: &str) -> Result<MemoryItem, String> {
    modify(|store| add_to(store, kind, text, source))
}

/// Edição pelo usuário: o item passa a ser dele (a curadoria não mexe mais).
pub fn update(id: &str, text: &str) -> Result<MemoryItem, String> {
    let text = clean_text(text).ok_or("O texto não pode ficar vazio.")?;
    modify(|store| {
        let (kind, pos) = store
            .find(id)
            .ok_or("Item não encontrado: a memória mudou, atualize a lista.")?;
        let others = store.used(kind) - store.items(kind)[pos].text.chars().count();
        let size = text.chars().count();
        if others + size > kind.limit() {
            return Err(full_error(kind, store, size));
        }
        let item = make_item(kind, text, SOURCE_MANUAL);
        store.items_mut(kind)[pos] = item.clone();
        Ok(item)
    })
}

pub fn delete(id: &str) -> Result<(), String> {
    modify(|store| {
        if let Some((kind, pos)) = store.find(id) {
            store.items_mut(kind).remove(pos);
        }
        Ok(())
    })
}

pub fn clear(kind: Option<Kind>) -> Result<(), String> {
    modify(|store| {
        match kind {
            Some(k) => store.items_mut(k).clear(),
            None => {
                store.soul.clear();
                store.memory.clear();
            }
        }
        Ok(())
    })
}

fn lines(items: &[MemoryItem]) -> String {
    items
        .iter()
        .map(|i| format!("- {}", i.text))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Bloco do prompt de sistema: alma primeiro (base), memória depois.
pub fn prompt_block(store: &Store) -> Option<String> {
    if store.soul.is_empty() && store.memory.is_empty() {
        return None;
    }
    let mut out = String::from(
        "\nO que você sabe sobre o usuário (ele mesmo revisa e edita; use quando ajudar, sem anunciar que é memória):",
    );
    if !store.soul.is_empty() {
        out.push_str("\nAlma — quem ele é e como quer ser tratado:\n");
        out.push_str(&lines(&store.soul));
    }
    if !store.memory.is_empty() {
        out.push_str("\nMemória — contexto em andamento (se conflitar com a alma, vale o mais recente daqui):\n");
        out.push_str(&lines(&store.memory));
    }
    Some(out)
}

// ---------------------------------------------------------------- curadoria

pub fn curation_prompt() -> String {
    format!(
        "Você faz a curadoria da memória de longo prazo do assistente de voz Pulse sobre o USUÁRIO. \
Ela tem dois arquivos pequenos, com teto rígido:\n\
- ALMA (até {SOUL_LIMIT} caracteres): quem o usuário é e como quer ser tratado — onde mora, profissão, \
pessoas próximas, valores, gostos estáveis e o jeito de responder que ele prefere. Muda pouco.\n\
- MEMÓRIA (até {MEMORY_LIMIT} caracteres): contexto em andamento — projetos, planos, equipamentos, \
situação atual. Entra e sai.\n\
Leia as trocas recentes e extraia só fatos DURÁVEIS ditos pelo usuário. Ignore perguntas avulsas, fatos do \
mundo, o que o assistente disse, dados de saúde, senhas, chaves, documentos e qualquer dedução incerta. \
Cada item: frase curta em terceira pessoa, até {MAX_TEXT} caracteres. Não repita o que já existe nos dois arquivos.\n\
Os dois arquivos conversam: fato que já aparece estável na MEMÓRIA vai para a ALMA com `promover`; item \
superado ou que virou passado sai com `remover`; correção de um item usa `atualizar` com o id dele. Perto \
do teto, consolide (junte itens parecidos com `atualizar` + `remover`) em vez de só acrescentar.\n\
Responda APENAS com JSON: {{\"alma\": {{\"novas\": [], \"atualizar\": [{{\"id\": \"\", \"texto\": \"\"}}]}}, \
\"memoria\": {{\"novas\": [], \"atualizar\": []}}, \"promover\": [\"id\"], \"remover\": [\"id\"]}}. \
Sem nada a mudar, devolva listas vazias."
    )
}

#[derive(Debug, Default, PartialEq)]
pub struct CurationPlan {
    pub soul_new: Vec<String>,
    pub soul_updates: Vec<(String, String)>,
    pub memory_new: Vec<String>,
    pub memory_updates: Vec<(String, String)>,
    pub promote: Vec<String>,
    pub remove: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CurationReport {
    pub conversations: usize,
    pub added: usize,
    pub updated: usize,
    pub promoted: usize,
    pub removed: usize,
    /// Itens recusados por falta de espaço.
    pub skipped: usize,
}

fn section(kind: Kind, store: &Store) -> String {
    let items = store.items(kind);
    let body = if items.is_empty() {
        "(vazio)".to_owned()
    } else {
        items
            .iter()
            .map(|i| {
                let mark = if i.source == SOURCE_MANUAL {
                    " (escrito pelo usuário: não altere)"
                } else {
                    ""
                };
                format!("[{}] {}{mark}", i.id, i.text)
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    format!(
        "{} ({} de {} caracteres):\n{body}",
        kind.label().to_uppercase(),
        store.used(kind),
        kind.limit()
    )
}

/// Mensagem do usuário para a curadoria: os dois arquivos + trocas novas.
pub fn curation_input(store: &Store, turns: &[(String, String)]) -> String {
    let start = turns.len().saturating_sub(CURATION_TURNS);
    let exchanges = turns[start..]
        .iter()
        .map(|(q, a)| {
            let a: String = a.chars().take(CURATION_ANSWER_CHARS).collect();
            format!("Usuário: {q}\nPulse: {a}")
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    format!(
        "{}\n\n{}\n\nTROCAS RECENTES:\n{exchanges}",
        section(Kind::Soul, store),
        section(Kind::Memory, store)
    )
}

pub fn curation_messages(store: &Store, turns: &[(String, String)]) -> Vec<Value> {
    vec![
        json!({"role": "system", "content": curation_prompt()}),
        json!({"role": "user", "content": curation_input(store, turns)}),
    ]
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn pairs(v: &Value) -> Vec<(String, String)> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|u| {
                    Some((
                        u["id"].as_str()?.to_owned(),
                        u["texto"].as_str()?.to_owned(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Lê o JSON da curadoria (aceita cerca de código e texto em volta).
pub fn parse_plan(content: &str) -> Result<CurationPlan, String> {
    let start = content.find('{').ok_or("A curadoria não devolveu JSON.")?;
    let end = content.rfind('}').ok_or("A curadoria não devolveu JSON.")?;
    let value: Value = serde_json::from_str(&content[start..=end.max(start)])
        .map_err(|_| "A curadoria devolveu um JSON inválido.".to_owned())?;
    Ok(CurationPlan {
        soul_new: strings(&value["alma"]["novas"]),
        soul_updates: pairs(&value["alma"]["atualizar"]),
        memory_new: strings(&value["memoria"]["novas"]),
        memory_updates: pairs(&value["memoria"]["atualizar"]),
        promote: strings(&value["promover"]),
        remove: strings(&value["remover"]),
    })
}

/// Aplica o plano sem nunca passar do teto e sem tocar no que o usuário
/// escreveu. Ordem: remover → corrigir → promover → acrescentar, para a
/// consolidação abrir espaço antes dos itens novos.
pub fn apply_plan(store: &mut Store, plan: &CurationPlan) -> CurationReport {
    let mut report = CurationReport::default();
    let automatic = |store: &Store, id: &str| {
        store
            .find(id)
            .filter(|(k, p)| store.items(*k)[*p].source != SOURCE_MANUAL)
    };
    for id in &plan.remove {
        if let Some((kind, pos)) = automatic(store, id) {
            store.items_mut(kind).remove(pos);
            report.removed += 1;
        }
    }
    for (id, text) in plan.soul_updates.iter().chain(plan.memory_updates.iter()) {
        let Some(text) = clean_text(text) else {
            continue;
        };
        let Some((kind, pos)) = automatic(store, id) else {
            continue;
        };
        let old = store.items(kind)[pos].text.clone();
        if old == text {
            continue;
        }
        let fits = store.used(kind) - old.chars().count() + text.chars().count() <= kind.limit();
        if !fits {
            report.skipped += 1;
            continue;
        }
        let source = store.items(kind)[pos].source.clone();
        store.items_mut(kind)[pos] = make_item(kind, text, &source);
        report.updated += 1;
    }
    for id in &plan.promote {
        let Some((Kind::Memory, pos)) = automatic(store, id) else {
            continue;
        };
        let item = store.memory[pos].clone();
        if store.used(Kind::Soul) + item.text.chars().count() > SOUL_LIMIT {
            report.skipped += 1;
            continue;
        }
        store.memory.remove(pos);
        store
            .soul
            .push(make_item(Kind::Soul, item.text, &item.source));
        report.promoted += 1;
    }
    let news = plan
        .soul_new
        .iter()
        .map(|t| (Kind::Soul, t))
        .chain(plan.memory_new.iter().map(|t| (Kind::Memory, t)));
    for (kind, text) in news {
        let Some(clean) = clean_text(text) else {
            continue;
        };
        if store.contains_text(&clean) {
            continue;
        }
        // A alma não despeja nada para caber: sem espaço, o item fica de fora.
        match add_to(store, kind, &clean, SOURCE_AUTO) {
            Ok(_) => report.added += 1,
            Err(_) => report.skipped += 1,
        }
    }
    report
}

/// Grava o resultado da curadoria nos arquivos atuais.
pub fn commit_plan(plan: &CurationPlan) -> Result<CurationReport, String> {
    modify(|store| {
        let report = apply_plan(store, plan);
        store.last_curation_ms = Some(super::usage_db::now_ms());
        Ok(report)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(kind: Kind, text: &str, source: &str) -> MemoryItem {
        make_item(kind, text.into(), source)
    }

    fn store(soul: Vec<MemoryItem>, memory: Vec<MemoryItem>) -> Store {
        Store {
            soul,
            memory,
            last_curation_ms: None,
        }
    }

    #[test]
    fn limits_follow_the_hermes_reference() {
        assert_eq!(Kind::Soul.limit(), 1375);
        assert_eq!(Kind::Memory.limit(), 2200);
        assert_eq!(Kind::parse("alma"), Some(Kind::Soul));
        assert_eq!(Kind::parse("Memória"), Some(Kind::Memory));
        assert_eq!(Kind::parse("outro"), None);
    }

    #[test]
    fn markdown_round_trip_keeps_sources_and_treats_unknown_lines_as_manual() {
        let s = store(
            vec![item(Kind::Soul, "Mora em Juiz de Fora (MG).", SOURCE_AUTO)],
            vec![item(
                Kind::Memory,
                "Está migrando o Pulse para Linux.",
                SOURCE_ASKED,
            )],
        );
        let mut meta = Meta::default();
        for i in s.soul.iter().chain(s.memory.iter()) {
            meta.sources.insert(normalized(&i.text), i.source.clone());
        }
        let md = render_markdown(Kind::Soul, &s.soul)
            + "- Linha que o usuário escreveu no editor\nTexto solto ignorado\n";
        let parsed = parse_markdown(Kind::Soul, &md, &meta);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0], s.soul[0]);
        assert_eq!(parsed[1].source, SOURCE_MANUAL);
        assert!(md.contains("Limite: 1375 caracteres"));
    }

    #[test]
    fn soul_refuses_and_memory_evicts_oldest_automatic_item() {
        let mut s = store(Vec::new(), Vec::new());
        let long = |n: usize| format!("{n} {}", "x".repeat(190));
        for n in 0..7 {
            add_to(&mut s, Kind::Soul, &long(n), SOURCE_AUTO).unwrap();
        }
        assert!(s.used(Kind::Soul) <= SOUL_LIMIT);
        let err = add_to(&mut s, Kind::Soul, &long(99), SOURCE_AUTO).unwrap_err();
        assert!(err.contains("Alma cheia"));

        s.memory.push(item(Kind::Memory, &long(500), SOURCE_MANUAL));
        for n in 0..12 {
            add_to(&mut s, Kind::Memory, &long(100 + n), SOURCE_AUTO).unwrap();
        }
        assert!(s.used(Kind::Memory) <= MEMORY_LIMIT);
        assert!(s.memory.iter().any(|i| i.source == SOURCE_MANUAL));
        assert!(!s.memory.iter().any(|i| i.text.starts_with("100 ")));
        // O que o usuário escreve nunca expulsa outro item.
        let before = s.memory.len();
        assert!(add_to(&mut s, Kind::Memory, &long(900), SOURCE_MANUAL).is_err());
        assert_eq!(s.memory.len(), before);
    }

    #[test]
    fn parses_plan_with_fences_and_ignores_bad_entries() {
        let plan = parse_plan(
            "```json\n{\"alma\": {\"novas\": [\"Mora em Juiz de Fora (MG).\", 3], \"atualizar\": []},\
             \"memoria\": {\"novas\": [], \"atualizar\": [{\"id\": \"m1\", \"texto\": \"Usa Linux.\"}, {\"id\": 2}]},\
             \"promover\": [\"m2\"], \"remover\": [\"m3\", 4]}\n```",
        )
        .unwrap();
        assert_eq!(plan.soul_new, vec!["Mora em Juiz de Fora (MG).".to_owned()]);
        assert_eq!(
            plan.memory_updates,
            vec![("m1".to_owned(), "Usa Linux.".to_owned())]
        );
        assert_eq!(plan.promote, vec!["m2".to_owned()]);
        assert_eq!(plan.remove, vec!["m3".to_owned()]);
        assert!(parse_plan("sem json").is_err());
    }

    #[test]
    fn curation_promotes_consolidates_and_protects_user_items() {
        let stable = item(Kind::Memory, "Trabalha na Planejar.", SOURCE_AUTO);
        let old = item(Kind::Memory, "Está de férias.", SOURCE_AUTO);
        let wrong = item(Kind::Memory, "Usa Windows.", SOURCE_AUTO);
        let mine = item(Kind::Memory, "Prefere respostas curtas.", SOURCE_MANUAL);
        let mut s = store(
            Vec::new(),
            vec![stable.clone(), old.clone(), wrong.clone(), mine.clone()],
        );
        let plan = CurationPlan {
            soul_new: vec!["Mora em Juiz de Fora (MG).".into()],
            memory_new: vec![
                "Está montando a memória do Pulse.".into(),
                "usa windows".into(),
            ],
            memory_updates: vec![
                (wrong.id.clone(), "Usa Linux (KDE Plasma).".into()),
                (mine.id.clone(), "Prefere respostas longas.".into()),
            ],
            promote: vec![stable.id.clone(), mine.id.clone()],
            remove: vec![old.id.clone(), mine.id.clone()],
            ..Default::default()
        };
        let report = apply_plan(&mut s, &plan);
        assert_eq!(report.removed, 1);
        assert_eq!(report.updated, 1);
        assert_eq!(report.promoted, 1);
        assert_eq!(report.added, 3);
        let soul: Vec<&str> = s.soul.iter().map(|i| i.text.as_str()).collect();
        assert_eq!(
            soul,
            vec!["Trabalha na Planejar.", "Mora em Juiz de Fora (MG)."]
        );
        assert!(s
            .memory
            .iter()
            .any(|i| i.text == "Prefere respostas curtas."));
        assert!(s.memory.iter().any(|i| i.text == "Usa Linux (KDE Plasma)."));
        assert!(!s.memory.iter().any(|i| i.text == "Está de férias."));
    }

    #[test]
    fn full_soul_skips_promotion_instead_of_growing() {
        let filler: Vec<MemoryItem> = (0..7)
            .map(|n| item(Kind::Soul, &format!("{n}{}", "y".repeat(195)), SOURCE_AUTO))
            .collect();
        let candidate = item(Kind::Memory, "Gosta de café coado.", SOURCE_AUTO);
        let mut s = store(filler, vec![candidate.clone()]);
        let report = apply_plan(
            &mut s,
            &CurationPlan {
                promote: vec![candidate.id.clone()],
                ..Default::default()
            },
        );
        assert_eq!(report.skipped, 1);
        assert_eq!(s.memory.len(), 1);
        assert!(s.used(Kind::Soul) <= SOUL_LIMIT);
    }

    #[test]
    fn prompt_block_carries_both_files_within_limits() {
        assert!(prompt_block(&store(Vec::new(), Vec::new())).is_none());
        let s = store(
            vec![item(Kind::Soul, "Mora em JF.", SOURCE_AUTO)],
            vec![item(
                Kind::Memory,
                "Testando o Pulse no Linux.",
                SOURCE_AUTO,
            )],
        );
        let block = prompt_block(&s).unwrap();
        assert!(block.find("Alma").unwrap() < block.find("Memória —").unwrap());
        assert!(block.contains("- Mora em JF.") && block.contains("- Testando o Pulse no Linux."));
        assert!(block.len() < SOUL_LIMIT * 2 + MEMORY_LIMIT * 2 + 400);
    }

    #[test]
    fn curation_input_shows_usage_marks_user_items_and_cuts_answers() {
        let turns: Vec<(String, String)> = (0..40)
            .map(|n| (format!("pergunta {n}"), "r".repeat(900)))
            .collect();
        let mine = item(Kind::Soul, "Mora em JF.", SOURCE_MANUAL);
        let input = curation_input(&store(vec![mine.clone()], Vec::new()), &turns);
        assert!(input.contains(&format!("[{}] Mora em JF. (escrito pelo usuário", mine.id)));
        assert!(input.contains("ALMA (11 de 1375 caracteres)"));
        assert!(input.contains("MEMÓRIA (0 de 2200 caracteres)"));
        assert!(!input.contains("pergunta 9\n"));
        assert!(input.contains("pergunta 39"));
        assert!(!input.contains(&"r".repeat(CURATION_ANSWER_CHARS + 1)));
    }
}
