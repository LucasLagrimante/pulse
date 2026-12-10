- **2026-12-08 · P0-5: `impl` enorme se divide por bloco contíguo, mas o glob do pai acusa import morto.**
  `topbar.rs` (2.667) foi cortado em sete arquivos por faixa de método, com `use super::*;` em cada
  filho. O que custou iteração: (1) o `use self::<filho>::*;` no **pai** para um filho que só tem
  métodos gera `unused_imports` e derruba o clippy `-D warnings` — importe só os filhos com funções
  livres; (2) doc comment acima da `fn` fazia o prefixo de visibilidade cair na linha errada, então
  o corte precisa inserir `pub(super) ` na linha da `fn`, não na primeira do bloco; (3) depois da
  divisão, `git diff --name-only HEAD` ainda lista o arquivo apagado e o passo `fmt` do
  `rust-check.sh` falha com "fora do rustfmt" — passe `--files` com a lista nova.
