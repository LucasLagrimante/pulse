//! Controle de tamanho da resposta e fala incremental.
//!
//! O modelo responde pela tool `responder({ falado, exibido })`. Aqui os dois
//! textos são validados e cortados no fim de uma frase se passarem do limite,
//! e o `falado` é fatiado em frases à medida que chega em streaming para a voz
//! local começar antes da resposta terminar.

/// Limite do texto falado (cerca de 15 a 20 segundos de fala).
pub const SPOKEN_MAX: usize = 280;
/// Limite do texto exibido no cartão.
pub const DISPLAY_MAX: usize = 700;
/// Parágrafos no cartão.
pub const DISPLAY_PARAGRAPHS: usize = 2;
/// Teto da resposta completa guardada para "Ver completa" (cabe no IPC).
pub const FULL_MAX: usize = 12_000;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    pub spoken: String,
    pub display: String,
    /// Resposta inteira (sem o corte de parágrafos), para "Ver completa".
    pub full: String,
    /// Algum dos textos foi cortado pelo Pulse.
    pub truncated: bool,
}

fn char_len(s: &str) -> usize {
    s.chars().count()
}

/// Índice em bytes do fim da última frase completa dentro de `max` caracteres.
fn sentence_cut(text: &str, max: usize) -> Option<usize> {
    let mut best = None;
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    for (i, &(byte, ch)) in chars.iter().enumerate() {
        if i >= max {
            break;
        }
        if matches!(ch, '.' | '!' | '?' | '…') {
            let next = chars.get(i + 1).map(|(_, c)| *c);
            if next.is_none() || next.is_some_and(char::is_whitespace) {
                best = Some(byte + ch.len_utf8());
            }
        }
    }
    best
}

/// Corta em `max` caracteres preferindo fim de frase; senão fim de palavra + "…".
pub fn clamp_text(text: &str, max: usize) -> (String, bool) {
    let text = text.trim();
    if char_len(text) <= max {
        return (text.to_owned(), false);
    }
    if let Some(end) = sentence_cut(text, max) {
        // Só aceita se não jogar fora mais de dois terços do limite.
        if char_len(&text[..end]) >= max / 3 {
            return (text[..end].trim_end().to_owned(), true);
        }
    }
    let limit_byte = text
        .char_indices()
        .nth(max.saturating_sub(1))
        .map(|(b, _)| b)
        .unwrap_or(text.len());
    let head = &text[..limit_byte];
    let cut = head.rfind(char::is_whitespace).unwrap_or(head.len());
    (format!("{}…", head[..cut].trim_end()), true)
}

/// Remove marcação Markdown e quebras para a voz não ler símbolos.
pub fn plain_for_speech(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '*' | '_' | '#' | '`' | '>' | '|' => {}
            // [rótulo](url) → rótulo
            '[' => {
                let mut label = String::new();
                let mut closed = false;
                for n in chars.by_ref() {
                    if n == ']' {
                        closed = true;
                        break;
                    }
                    label.push(n);
                }
                out.push_str(&label);
                if closed && chars.peek() == Some(&'(') {
                    for n in chars.by_ref() {
                        if n == ')' {
                            break;
                        }
                    }
                }
            }
            '\n' | '\r' | '\t' => out.push(' '),
            _ => out.push(c),
        }
    }
    // Marcadores de lista "- " no início de linha viram pausa.
    let collapsed = out.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed
        .replace(" - ", ", ")
        .trim_start_matches("- ")
        .to_owned()
}

/// Até `DISPLAY_PARAGRAPHS` parágrafos e `DISPLAY_MAX` caracteres.
pub fn clamp_display(text: &str) -> (String, bool) {
    let normalized = text.replace("\r\n", "\n");
    let paragraphs: Vec<&str> = normalized
        .split("\n\n")
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    let mut truncated = paragraphs.len() > DISPLAY_PARAGRAPHS;
    let kept = paragraphs
        .into_iter()
        .take(DISPLAY_PARAGRAPHS)
        .collect::<Vec<_>>()
        .join("\n\n");
    let (clamped, cut) = clamp_text(&kept, DISPLAY_MAX);
    truncated |= cut;
    (clamped, truncated)
}

pub fn clamp_spoken(text: &str) -> (String, bool) {
    clamp_text(&plain_for_speech(text), SPOKEN_MAX)
}

/// Monta a resposta final a partir dos argumentos da tool (ou do texto livre,
/// quando o modelo não usou a tool).
pub fn finalize(spoken: Option<&str>, display: Option<&str>) -> Answer {
    let display_src = display
        .filter(|d| !d.trim().is_empty())
        .or(spoken)
        .unwrap_or("");
    let spoken_src = spoken
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(display_src);
    let (display, d_cut) = clamp_display(display_src);
    let (spoken, s_cut) = clamp_spoken(spoken_src);
    let (full, _) = clamp_text(display_src, FULL_MAX);
    Answer {
        spoken,
        display,
        full,
        truncated: d_cut || s_cut,
    }
}

/// Lê o valor (possivelmente incompleto) de uma chave string num JSON que
/// ainda está chegando. Para antes de um escape incompleto.
pub fn partial_json_string(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let start = json.find(&needle)? + needle.len();
    let rest = json[start..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let body = rest.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = body.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => {
                let Some(e) = chars.next() else {
                    return Some(out);
                };
                match e {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'r' => {}
                    'b' | 'f' => {}
                    'u' => {
                        let hex: String = chars.by_ref().take(4).collect();
                        if hex.len() < 4 {
                            return Some(out);
                        }
                        // Par substituto (emoji) não vira char: ignora na fala.
                        if let Some(ch) =
                            u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32)
                        {
                            out.push(ch);
                        }
                    }
                    other => out.push(other),
                }
            }
            _ => out.push(c),
        }
    }
    Some(out)
}

/// Fatia o texto falado em frases completas conforme ele cresce.
#[derive(Debug, Default)]
pub struct SentenceStream {
    emitted_bytes: usize,
    emitted_chars: usize,
}

impl SentenceStream {
    /// Recebe o texto acumulado e devolve as frases novas completas.
    pub fn push(&mut self, full: &str) -> Vec<String> {
        let mut out = Vec::new();
        if full.len() < self.emitted_bytes || !full.is_char_boundary(self.emitted_bytes) {
            return out;
        }
        loop {
            let pending = &full[self.emitted_bytes..];
            let budget = SPOKEN_MAX.saturating_sub(self.emitted_chars);
            if budget == 0 {
                break;
            }
            // Fim de frase seguido de espaço (a frase seguinte já começou).
            let mut cut = None;
            let chars: Vec<(usize, char)> = pending.char_indices().collect();
            for (i, &(b, ch)) in chars.iter().enumerate() {
                if matches!(ch, '.' | '!' | '?' | '…')
                    && chars.get(i + 1).is_some_and(|(_, c)| c.is_whitespace())
                {
                    cut = Some(b + ch.len_utf8());
                    break;
                }
            }
            let Some(end) = cut else { break };
            let sentence = plain_for_speech(&pending[..end]);
            let len = char_len(&sentence);
            if len > budget {
                break;
            }
            self.emitted_bytes += end;
            self.emitted_chars += len;
            if !sentence.trim().is_empty() {
                out.push(sentence.trim().to_owned());
            }
        }
        out
    }

    /// Texto final: devolve o que faltou falar, respeitando o limite total.
    pub fn finish(&mut self, full: &str) -> Option<String> {
        if full.len() < self.emitted_bytes || !full.is_char_boundary(self.emitted_bytes) {
            return None;
        }
        let rest = plain_for_speech(&full[self.emitted_bytes..]);
        self.emitted_bytes = full.len();
        let budget = SPOKEN_MAX.saturating_sub(self.emitted_chars);
        if rest.trim().is_empty() || budget < 8 {
            return None;
        }
        let (clamped, _) = clamp_text(&rest, budget);
        self.emitted_chars += char_len(&clamped);
        Some(clamped)
    }

    pub fn spoken_any(&self) -> bool {
        self.emitted_chars > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_answer_keeps_what_the_card_cuts() {
        let long = "Parágrafo um.\n\nParágrafo dois.\n\nParágrafo três, só na versão completa.";
        let a = finalize(None, Some(long));
        assert!(a.truncated);
        assert!(!a.display.contains("três"));
        assert!(a.full.contains("três"));
    }

    #[test]
    fn clamp_keeps_short_text() {
        assert_eq!(clamp_text("Oi.", 10), ("Oi.".to_owned(), false));
    }

    #[test]
    fn clamp_cuts_at_sentence_end() {
        let text = "Primeira frase curta. Segunda frase um pouco maior que a primeira. Terceira.";
        let (out, cut) = clamp_text(text, 60);
        assert!(cut);
        assert_eq!(out, "Primeira frase curta.");
        let (out, _) = clamp_text(text, 70);
        assert_eq!(
            out,
            "Primeira frase curta. Segunda frase um pouco maior que a primeira."
        );
    }

    #[test]
    fn clamp_falls_back_to_word_boundary() {
        let text = "uma frase sem pontuação nenhuma que continua por muito tempo sem parar";
        let (out, cut) = clamp_text(text, 30);
        assert!(cut);
        assert!(out.ends_with('…'));
        assert!(char_len(&out) <= 30);
        assert!(!out.contains("nenhuma que"));
    }

    #[test]
    fn decimal_point_is_not_sentence_end() {
        let text = "O valor é 2.5 vezes maior. Fim da frase seguinte aqui.";
        let (out, _) = clamp_text(text, 40);
        assert_eq!(out, "O valor é 2.5 vezes maior.");
    }

    #[test]
    fn display_keeps_two_paragraphs() {
        let text = "Parágrafo um.\n\nParágrafo dois.\n\nParágrafo três.";
        let (out, cut) = clamp_display(text);
        assert!(cut);
        assert_eq!(out, "Parágrafo um.\n\nParágrafo dois.");
    }

    #[test]
    fn speech_strips_markdown() {
        assert_eq!(
            plain_for_speech("**Dica:** use o [escudo](https://x.y) e\n- pule\n- atire"),
            "Dica: use o escudo e, pule, atire"
        );
    }

    #[test]
    fn finalize_uses_display_when_spoken_missing() {
        let a = finalize(None, Some("**Olá!** Tudo certo."));
        assert_eq!(a.display, "**Olá!** Tudo certo.");
        assert_eq!(a.spoken, "Olá! Tudo certo.");
        assert!(!a.truncated);
        let long = "a ".repeat(400);
        let b = finalize(Some(&long), Some(&long));
        assert!(b.truncated);
        assert!(char_len(&b.spoken) <= SPOKEN_MAX);
        assert!(char_len(&b.display) <= DISPLAY_MAX);
    }

    #[test]
    fn partial_json_reads_incomplete_values() {
        assert_eq!(
            partial_json_string(r#"{"falado":"Olá, tud"#, "falado").as_deref(),
            Some("Olá, tud")
        );
        assert_eq!(
            partial_json_string(r#"{"exibido":"x","falado" : "Fim.\nok"}"#, "falado").as_deref(),
            Some("Fim.\nok")
        );
        // Escape incompleto no fim não vaza barra
        assert_eq!(
            partial_json_string(r#"{"falado":"a\"#, "falado").as_deref(),
            Some("a")
        );
        assert_eq!(
            partial_json_string(r#"{"falado":"é \u00e"#, "falado").as_deref(),
            Some("é ")
        );
        assert_eq!(partial_json_string(r#"{"falado""#, "falado"), None);
        assert_eq!(partial_json_string(r#"{"outro":"x"}"#, "falado"), None);
    }

    #[test]
    fn sentence_stream_emits_only_complete_sentences() {
        let mut s = SentenceStream::default();
        assert!(s.push("Olá! Hoje vamos").len() == 1);
        assert_eq!(
            s.push("Olá! Hoje vamos ver a missão. Ela tem"),
            vec!["Hoje vamos ver a missão.".to_owned()]
        );
        assert!(s.push("Olá! Hoje vamos ver a missão. Ela tem").is_empty());
        assert_eq!(
            s.finish("Olá! Hoje vamos ver a missão. Ela tem três etapas")
                .as_deref(),
            Some("Ela tem três etapas")
        );
        assert!(s.spoken_any());
        assert_eq!(
            s.finish("Olá! Hoje vamos ver a missão. Ela tem três etapas"),
            None
        );
    }

    #[test]
    fn sentence_stream_respects_total_budget() {
        let mut s = SentenceStream::default();
        let sentence = "Esta é uma frase de tamanho médio para teste. ";
        let text = sentence.repeat(20);
        let out = s.push(&text);
        let total: usize = out.iter().map(|x| char_len(x)).sum();
        assert!(total <= SPOKEN_MAX);
        assert!(!out.is_empty());
    }
}
