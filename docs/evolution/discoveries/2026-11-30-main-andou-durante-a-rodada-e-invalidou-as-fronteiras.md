- **2026-11-30 · `main` andou durante a rodada e invalidou as fronteiras.** O PR #17 mexeu em
  `identity.css` (+109 linhas), então os números de linha do split ficaram obsoletos e o rebase
  conflitou. Regenerar a divisão a partir de **âncoras de seção** (comentário de banner), em vez
  de números fixos, refaz o split em um comando e elimina o conflito estrutural: só o arquivo
  novo precisa ser reescrito, nunca mesclado à mão.
