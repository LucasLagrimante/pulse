//! Orçamento de contexto da conversa: teto de tokens, estimativa, quando
//! compactar e quando começar uma conversa nova. Funções puras (testadas);
//! a sessão decide e chama o modelo.

/// Teto de contexto de uma conversa (tokens enviados ao modelo). Cada
/// pergunta reenvia a conversa inteira; acima disso o custo por pergunta
/// cresce sem ganho — o que dura mais vai para a memória de longo prazo.
pub const CONTEXT_LIMIT: u64 = 32_000;
/// Acima disto, a próxima pergunta só entra depois de abrir espaço.
pub const COMPACT_AT: u64 = 27_000;
/// Trocas mais recentes que sobrevivem à compactação, na íntegra.
pub const KEEP_AFTER_COMPACT: usize = 2;
/// Folga para a resposta, as tools e os resultados de busca da rodada.
pub const ROUND_HEADROOM: u64 = 6_000;

/// Tokens aproximados de um texto. Português fica perto de 3,5 caracteres
/// por token nos tokenizadores atuais; arredondar para cima evita estourar.
pub fn estimate_tokens(text: &str) -> u64 {
    let chars = text.chars().count() as u64;
    (chars * 2).div_ceil(7)
}

/// Contexto já ocupado pela conversa (sem a próxima pergunta).
///
/// `measured` é o `prompt_tokens` real da 1ª rodada da última pergunta
/// (sistema + tools + histórico + pergunta), mais a resposta que entrou no
/// histórico. Sem medição, tudo é estimado.
pub fn used_tokens(
    measured: Option<u64>,
    base_tokens: u64,
    summary: Option<&str>,
    turns: &[(String, String)],
) -> (u64, bool) {
    if let Some(m) = measured {
        return (m, false);
    }
    let mut total = base_tokens;
    if let Some(s) = summary {
        total += estimate_tokens(s);
    }
    for (q, a) in turns {
        total += estimate_tokens(q) + estimate_tokens(a) + 8;
    }
    (total, true)
}

/// O que fazer antes de mandar a próxima pergunta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Room {
    /// Cabe: segue na mesma conversa.
    Fits,
    /// Não cabe: compactar as trocas antigas num resumo.
    Compact,
    /// Não cabe e a preferência é não gastar com resumo: conversa nova.
    StartNew,
}

/// Decide se a próxima pergunta cabe no teto. A compactação só acontece
/// aqui, quando o usuário volta a falar: conversa abandonada não gasta nada.
pub fn room_for(used: u64, next_question: &str, compact: bool, turns: usize) -> Room {
    let next = used + estimate_tokens(next_question) + ROUND_HEADROOM;
    if next <= COMPACT_AT {
        Room::Fits
    } else if compact && turns > KEEP_AFTER_COMPACT {
        Room::Compact
    } else {
        Room::StartNew
    }
}

/// Uma troca da conversa: (pergunta, resposta).
pub type Turn = (String, String);

/// Separa (antigas para resumir, recentes que ficam na íntegra).
pub fn split_for_compaction(turns: &[Turn]) -> (&[Turn], &[Turn]) {
    let cut = turns.len().saturating_sub(KEEP_AFTER_COMPACT);
    turns.split_at(cut)
}

/// Texto que o modelo recebe para resumir (resumo anterior + trocas).
pub fn compaction_input(previous: Option<&str>, old: &[(String, String)]) -> String {
    let mut out = String::new();
    if let Some(p) = previous.filter(|p| !p.trim().is_empty()) {
        out.push_str("Resumo anterior:\n");
        out.push_str(p.trim());
        out.push_str("\n\n");
    }
    for (q, a) in old {
        out.push_str("Usuário: ");
        out.push_str(q.trim());
        out.push_str("\nAssistente: ");
        out.push_str(a.trim());
        out.push_str("\n\n");
    }
    out
}

/// Pedido de "conversa nova" falado ou digitado. Devolve o que sobrou da
/// frase (pode ser uma pergunta logo em seguida) ou `None` se não é pedido.
pub fn new_chat_request(text: &str) -> Option<String> {
    let lower = text.trim().to_lowercase();
    const TRIGGERS: [&str; 8] = [
        "nova conversa",
        "novo chat",
        "nova sessão",
        "começar de novo",
        "comece de novo",
        "começa de novo",
        "esquece tudo",
        "esqueça tudo",
    ];
    for t in TRIGGERS {
        if let Some(rest) = lower.strip_prefix(t) {
            let rest = rest.trim_start_matches(|c: char| !c.is_alphanumeric());
            // Mantém a caixa original do restante.
            let cut = text.trim().chars().count() - rest.chars().count();
            let original: String = text.trim().chars().skip(cut).collect();
            return Some(original.trim().to_owned());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(n: usize) -> (String, String) {
        (format!("pergunta {n}"), "resposta ".repeat(10))
    }

    #[test]
    fn estimate_is_conservative_for_portuguese() {
        assert_eq!(estimate_tokens(""), 0);
        // 35 caracteres ≈ 10 tokens.
        assert_eq!(estimate_tokens(&"a".repeat(35)), 10);
        assert_eq!(estimate_tokens("é"), 1);
    }

    #[test]
    fn measured_usage_wins_over_estimate() {
        let turns = vec![turn(1)];
        assert_eq!(used_tokens(Some(1234), 100, None, &turns), (1234, false));
        let (est, estimated) = used_tokens(None, 100, Some("resumo"), &turns);
        assert!(estimated);
        assert!(est > 100);
    }

    #[test]
    fn room_decision_follows_limit_and_preference() {
        assert_eq!(room_for(10_000, "oi", true, 5), Room::Fits);
        assert_eq!(room_for(COMPACT_AT, "oi", true, 5), Room::Compact);
        assert_eq!(room_for(COMPACT_AT, "oi", false, 5), Room::StartNew);
        // Sem trocas antigas para resumir, compactar não abre espaço.
        assert_eq!(
            room_for(COMPACT_AT, "oi", true, KEEP_AFTER_COMPACT),
            Room::StartNew
        );
    }

    #[test]
    fn compaction_keeps_recent_turns() {
        let turns: Vec<_> = (0..5).map(turn).collect();
        let (old, recent) = split_for_compaction(&turns);
        assert_eq!(old.len(), 3);
        assert_eq!(recent.len(), KEEP_AFTER_COMPACT);
        let input = compaction_input(Some("antes"), old);
        assert!(input.starts_with("Resumo anterior:\nantes"));
        assert!(input.contains("Usuário: pergunta 0"));
        assert!(!input.contains("pergunta 4"));
    }

    #[test]
    fn new_chat_requests_are_detected() {
        assert_eq!(new_chat_request("Nova conversa"), Some(String::new()));
        assert_eq!(
            new_chat_request("nova conversa, qual a previsão do tempo?"),
            Some("qual a previsão do tempo?".into())
        );
        assert_eq!(
            new_chat_request("Esquece tudo. Abre o Spotify"),
            Some("Abre o Spotify".into())
        );
        assert_eq!(new_chat_request("me fala de uma nova conversa"), None);
    }
}
