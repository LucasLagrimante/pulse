//! Plural das contagens que o backend entrega prontas na interface.
//!
//! Resumos de auditoria (`checks[].summary`), avisos de progresso e diagnósticos
//! saem do Rust já montados, então o front não consegue corrigi-los com
//! `quantia()`. Um placeholder `(s)` publicado na tela é ruído de debug: aqui a
//! contagem escolhe a forma inteira da expressão.

/// `n` seguido da expressão na forma certa: "1 sessão", "3 sessões".
///
/// `singular`/`plural` recebem tudo o que vem **depois** do número — inclua
/// adjetivos e particípios ("sessão remota ativa" / "sessões remotas ativas")
/// para a concordância não sobrar em outro ponto da frase.
pub(crate) fn contar(n: usize, singular: &str, plural: &str) -> String {
    match n {
        1 => format!("1 {singular}"),
        _ => format!("{n} {plural}"),
    }
}

#[cfg(test)]
mod tests {
    use super::contar;

    #[test]
    fn usa_singular_no_um_e_plural_no_resto() {
        assert_eq!(contar(0, "janela", "janelas"), "0 janelas");
        assert_eq!(contar(1, "janela", "janelas"), "1 janela");
        assert_eq!(contar(2, "janela", "janelas"), "2 janelas");
    }

    #[test]
    fn concorda_adjetivos_da_expressao_inteira() {
        assert_eq!(
            contar(1, "sessão remota ativa", "sessões remotas ativas"),
            "1 sessão remota ativa"
        );
        assert_eq!(
            contar(3, "sessão remota ativa", "sessões remotas ativas"),
            "3 sessões remotas ativas"
        );
    }
}
