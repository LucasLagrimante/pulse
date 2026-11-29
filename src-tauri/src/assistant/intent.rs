//! Decisões locais sobre o pedido, antes de qualquer chamada à nuvem.
//!
//! - `wants_screen`: a tool de captura de tela só é oferecida ao modelo quando
//!   a própria fala pede para olhar a tela. É a garantia de "print só quando
//!   pedido" — o modelo não consegue capturar a tela por iniciativa própria.
//! - `strip_wake`: reconhece a palavra de ativação no começo de uma fala.

use crate::launcher::indexer::normalize_text;

/// Palavras (normalizadas, sem acento) separadas por espaço.
fn words(text: &str) -> Vec<String> {
    normalize_text(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

const SCREEN_WORDS: &[&str] = &[
    "tela",
    "telas",
    "print",
    "printa",
    "screenshot",
    "captura",
    "monitor",
];

const SCREEN_PHRASES: &[&[&str]] = &[
    &["olha", "isso"],
    &["olha", "aqui"],
    &["olha", "so"],
    &["olhe", "isso"],
    &["olhe", "aqui"],
    &["ve", "isso"],
    &["veja", "isso"],
    &["ve", "aqui"],
    &["veja", "aqui"],
    &["isso", "aqui"],
    &["o", "que", "aparece"],
    &["o", "que", "esta", "aparecendo"],
    &["que", "estou", "vendo"],
    &["to", "vendo"],
    &["nessa", "imagem"],
    &["nesta", "imagem"],
    &["na", "imagem"],
    &["esse", "erro"],
    &["essa", "missao"],
    &["essa", "mensagem"],
    &["essa", "janela"],
];

/// O pedido fala da tela (e só então a captura é oferecida ao modelo).
pub fn wants_screen(text: &str) -> bool {
    let w = words(text);
    if w.iter().any(|x| SCREEN_WORDS.contains(&x.as_str())) {
        return true;
    }
    SCREEN_PHRASES.iter().any(|phrase| {
        w.windows(phrase.len())
            .any(|win| win.iter().zip(phrase.iter()).all(|(a, b)| a == b))
    })
}

/// Cumprimentos aceitos antes do nome (já normalizados, sem acento).
/// "rei" cobre "Hey" transcrito em português ("Rei Pulse").
const WAKE_PREFIXES: &[&str] = &[
    "ei", "hey", "hei", "rei", "rey", "ey", "hi", "oi", "oie", "ola", "alo", "e", "ai", "fala",
    "ok", "okay", "o",
];

/// Só letras e dígitos, minúsculas e sem acento.
fn letters(word: &str) -> String {
    normalize_text(word)
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// Esqueleto fonético simples: primeira letra + consoantes, sem repetição
/// ("pulse", "pulso", "puls" → "pls"; "clipper", "cliper" → "clpr").
fn skeleton(word: &str) -> String {
    let w = word.replace("ph", "f").replace("qu", "c");
    let mut out = String::new();
    for (i, c) in w.chars().enumerate() {
        let c = match c {
            'y' => 'i',
            'w' => 'u',
            'z' => 's',
            'k' => 'c',
            other => other,
        };
        if i > 0 && "aeiou".contains(c) {
            continue;
        }
        if out.ends_with(c) {
            continue;
        }
        out.push(c);
    }
    out
}

fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            cur[j + 1] = (prev[j] + cost).min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        prev = cur;
    }
    prev[b.len()]
}

/// A palavra ouvida soa como o nome de chamada (ambos já em `letters`).
fn sounds_like(heard: &str, name: &str) -> bool {
    if heard.is_empty() || name.is_empty() {
        return false;
    }
    if heard == name {
        return true;
    }
    // Nome curto ("Clip") só vale exato: tolerância confundiria "clipe".
    let len = name.chars().count();
    let tolerance = match len {
        0..=4 => return false,
        5..=6 => 1,
        _ => 2,
    };
    if edit_distance(heard, name) <= tolerance {
        return true;
    }
    let skel = skeleton(name);
    skel.chars().count() >= 3 && skeleton(heard) == skel
}

/// Tolerância maior usada **só** quando há um cumprimento antes ("Rei Paus",
/// "Ei Pois"): o reconhecimento erra a mesma palavra de jeitos que uma regra
/// de texto não prevê, e o cumprimento deixa claro que foi um chamado.
fn sounds_like_called(heard: &str, name: &str) -> bool {
    if sounds_like(heard, name) {
        return true;
    }
    if heard.is_empty() || name.is_empty() {
        return false;
    }
    if name.chars().count() < 4 {
        return false;
    }
    let tolerance = (name.chars().count() / 2).max(2);
    if edit_distance(heard, name) <= tolerance {
        return true;
    }
    // Mesmo esqueleto de consoantes com uma diferença ("paus"/"pois" → "pulse").
    let (a, b) = (skeleton(heard), skeleton(name));
    b.chars().count() >= 2 && edit_distance(&a, &b) <= 1
}

/// Remove um cumprimento colado no começo ("heipulse" → "pulse").
fn strip_greeting(word: &str) -> Option<&str> {
    // Do maior para o menor: "hey" antes de "he".
    let mut prefixes = WAKE_PREFIXES.to_vec();
    prefixes.sort_by_key(|p| std::cmp::Reverse(p.len()));
    prefixes.into_iter().find_map(|prefix| {
        word.strip_prefix(prefix)
            .filter(|rest| rest.chars().count() >= 3)
    })
}

/// Apelido aprendido casa com o que foi ouvido (tolerância pequena: são
/// transcrições da mesma voz).
fn alias_matches(heard: &str, aliases: &[String], lenient: bool) -> bool {
    aliases.iter().any(|alias| {
        alias == heard
            || (lenient && alias.chars().count() >= 5 && edit_distance(heard, alias) <= 1)
    })
}

/// Se a fala começa chamando o assistente pelo nome configurado, devolve o
/// resto do pedido (possivelmente vazio: "Ei, Pulse." sozinho abre a escuta).
/// Tolera variações da transcrição ("Pulso", "Rei Pulse", "Clíper") e nomes
/// partidos em duas palavras ("Pul se").
pub fn strip_wake(text: &str, name: &str) -> Option<String> {
    strip_wake_with(text, name, &[])
}

/// Como [`strip_wake`], aceitando também os apelidos aprendidos no treino do
/// nome (o que o modelo transcreve quando *esta* pessoa diz o nome).
pub fn strip_wake_with(text: &str, name: &str, aliases: &[String]) -> Option<String> {
    let target = letters(name);
    if target.is_empty() {
        return None;
    }
    let original: Vec<&str> = text.split_whitespace().collect();
    let norm: Vec<String> = original.iter().map(|w| letters(w)).collect();
    // Nome nas quatro primeiras palavras, só com cumprimentos antes
    // ("Ei", "Rei", "Hei", "Oi", "Fala"…).
    for i in 0..norm.len().min(4) {
        let called = i > 0
            && norm[..i]
                .iter()
                .all(|w| WAKE_PREFIXES.contains(&w.as_str()));
        for span in (1..=3usize).rev() {
            if i + span > norm.len() {
                continue;
            }
            let heard: String = norm[i..i + span].concat();
            let mut hit = sounds_like(&heard, &target)
                || alias_matches(&heard, aliases, called)
                || (called && span == 1 && sounds_like_called(&heard, &target));
            // Cumprimento colado no nome, numa palavra só: "heipulse".
            if !hit && i == 0 && span == 1 {
                if let Some(rest) = strip_greeting(&heard) {
                    hit = sounds_like_called(rest, &target) || alias_matches(rest, aliases, true);
                }
            }
            if hit {
                let rest = original[i + span..]
                    .join(" ")
                    .trim_start_matches([',', '.', '!', '?', ':', ';', ' '])
                    .to_owned();
                return Some(rest);
            }
        }
        if !WAKE_PREFIXES.contains(&norm[i].as_str()) {
            return None;
        }
    }
    None
}

/// Maior número de apelidos guardados para o nome.
pub const MAX_WAKE_ALIASES: usize = 12;

/// Palavras comuns que nunca viram apelido (disparariam à toa).
const ALIAS_STOPWORDS: &[&str] = &[
    "yeah", "yes", "hey", "okay", "hello", "hmm", "uhum", "aham", "isso", "sim", "nao", "entao",
    "agora", "aqui", "coisa", "voce", "para", "pois", "tipo", "beleza", "obrigado", "the",
];

/// Apelido aprendido de uma gravação do treino: as letras do que o modelo
/// transcreveu, sem os cumprimentos do começo ("Rei Pulso" → "pulso"), se
/// parecer com o nome configurado ("Eklipe" ensina para "Clip", "Yeah" não).
/// Só texto normalizado — o áudio nunca é guardado.
pub fn alias_from_take_for(text: &str, name: &str) -> Option<String> {
    let alias = alias_candidate(text)?;
    if ALIAS_STOPWORDS.contains(&alias.as_str()) {
        return None;
    }
    let target = letters(name);
    if target.is_empty() || alias == target {
        return Some(alias);
    }
    let (sa, st) = (skeleton(&alias), skeleton(&target));
    let near = edit_distance(&alias, &target) <= (target.chars().count() / 2).max(2) + 1;
    let shares = st.chars().count() >= 2 && (sa.contains(&st) || st.contains(&sa));
    (near || shares).then_some(alias)
}

fn alias_candidate(text: &str) -> Option<String> {
    let words: Vec<String> = text
        .split_whitespace()
        .map(letters)
        .filter(|w| !w.is_empty())
        .collect();
    let start = words
        .iter()
        .take_while(|w| WAKE_PREFIXES.contains(&w.as_str()))
        .count();
    let alias: String = words[start..].iter().take(3).cloned().collect();
    let len = alias.chars().count();
    ((4..=24).contains(&len)).then_some(alias)
}

/// Apelido válido vindo da configuração (já normalizado ou não).
pub fn clean_alias(raw: &str) -> Option<String> {
    let alias: String = raw.split_whitespace().map(letters).collect();
    let len = alias.chars().count();
    ((4..=24).contains(&len)).then_some(alias)
}

/// Primeiras palavras de uma fala que não chamou o assistente, mostradas só
/// na tela de configuração para calibrar o nome (fica em memória, nunca em log).
pub fn wake_miss_sample(text: &str) -> String {
    text.split_whitespace()
        .take(3)
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(40)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trained_aliases_wake_the_assistant() {
        assert_eq!(alias_from_take_for("Rei, Paus!", ""), Some("paus".into()));
        assert_eq!(alias_from_take_for("Ei Pul Se", ""), Some("pulse".into()));
        assert_eq!(alias_from_take_for("oi", ""), None);
        assert_eq!(alias_from_take_for("ai", ""), None);
        let aliases = vec!["paus".to_owned()];
        assert_eq!(
            strip_wake_with("Rei Paus, abre o Spotify", "Pulse", &aliases),
            Some("abre o Spotify".into())
        );
        // Sem cumprimento antes, "Paus" não chama: evita ativar em palavra
        // comum solta ("pois é…").
        assert_eq!(strip_wake("Paus, abre o Spotify", "Pulse"), None);
        assert_eq!(strip_wake("pois é, vamos lá", "Pulse"), None);
        assert_eq!(clean_alias(" Pul So "), Some("pulso".into()));
        // Palavra comum ou sem semelhança com o nome não vira apelido.
        assert_eq!(alias_from_take_for("Yeah.", "Clip"), None);
        assert_eq!(alias_from_take_for("Mesa", "Clip"), None);
        assert_eq!(
            alias_from_take_for("Eklipe.", "Clip"),
            Some("eklipe".into())
        );
        assert_eq!(
            alias_from_take_for("Rei Paus", "Pulse"),
            Some("paus".into())
        );
        assert_eq!(clean_alias("ab"), None);
    }

    #[test]
    fn screen_intent_detects_explicit_requests() {
        assert!(wants_screen("Pulse, olha a minha tela"));
        assert!(wants_screen("tira um print e me diz o que é isso"));
        assert!(wants_screen("Olha isso aqui, o que eu faço?"));
        assert!(wants_screen("me ajuda com essa missão"));
        assert!(wants_screen("o que está aparecendo no jogo?"));
        assert!(wants_screen("Vê isso"));
    }

    #[test]
    fn screen_intent_ignores_unrelated_requests() {
        assert!(!wants_screen("abre o Spotify"));
        assert!(!wants_screen(
            "quais as dicas da missão Sussurro em Destiny 2?"
        ));
        assert!(!wants_screen("crie um manual de backup e salve no vault"));
        assert!(!wants_screen("qual a previsão do tempo"));
        // "telas" dentro de outra palavra não conta
        assert!(!wants_screen("estelas antigas do Egito"));
    }

    #[test]
    fn wake_word_variants() {
        let w = |t: &str| strip_wake(t, "Pulse");
        assert_eq!(
            w("Pulse, abre o Spotify").as_deref(),
            Some("abre o Spotify")
        );
        assert_eq!(
            w("Ei Pulse olha minha tela").as_deref(),
            Some("olha minha tela")
        );
        assert_eq!(w("E aí, Pulse!").as_deref(), Some(""));
        assert_eq!(
            w("hey pulse. que horas são").as_deref(),
            Some("que horas são")
        );
        assert_eq!(w("Pulsi, toca música").as_deref(), Some("toca música"));
        assert_eq!(
            w("Rei Pulse, abre o Discord").as_deref(),
            Some("abre o Discord")
        );
        // Variações que o reconhecimento costuma escrever no lugar do nome.
        assert_eq!(
            w("Rei Paus, abre o Spotify").as_deref(),
            Some("abre o Spotify")
        );
        assert_eq!(
            w("Rei Pois, abre o Spotify").as_deref(),
            Some("abre o Spotify")
        );
        assert_eq!(w("Rei Puxe").as_deref(), Some(""));
        assert_eq!(w("Rei Puls!").as_deref(), Some(""));
        assert_eq!(
            w("Reipulse, abre o Spotify").as_deref(),
            Some("abre o Spotify")
        );
        assert_eq!(w("Hei Puls!").as_deref(), Some(""));
        assert_eq!(w("Pulso.").as_deref(), Some(""));
        assert_eq!(w("Pul se, que horas são").as_deref(), Some("que horas são"));
        assert_eq!(w("Hey, Puls!").as_deref(), Some(""));
    }

    #[test]
    fn wake_word_custom_names() {
        assert_eq!(
            strip_wake("Hey Clipper, abre o Chrome", "Clipper").as_deref(),
            Some("abre o Chrome")
        );
        assert_eq!(strip_wake("Rei Clíper", "Clipper").as_deref(), Some(""));
        assert_eq!(
            strip_wake("Rei Clip, toca música", "Rei Clip").as_deref(),
            Some("toca música")
        );
        assert_eq!(strip_wake("Clip!", "Clip").as_deref(), Some(""));
        // nome curto exige palavra exata
        assert_eq!(strip_wake("clipe do vídeo", "Clip"), None);
    }

    #[test]
    fn wake_word_rejects_mentions_mid_sentence() {
        let w = |t: &str| strip_wake(t, "Pulse");
        assert_eq!(w("eu acho que o pulse é legal"), None);
        assert_eq!(w("abre o pulse"), None);
        assert_eq!(w("pois é, vamos lá"), None);
        assert_eq!(w("pausa o vídeo"), None);
        assert_eq!(w(""), None);
        assert_eq!(strip_wake("Pulse", ""), None);
    }

    #[test]
    fn wake_miss_sample_is_short() {
        assert_eq!(
            wake_miss_sample("um dois três quatro cinco"),
            "um dois três"
        );
    }
}
