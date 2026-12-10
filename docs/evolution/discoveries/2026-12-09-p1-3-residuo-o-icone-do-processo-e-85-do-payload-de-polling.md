- **2026-12-09 · P1-3 (resíduo): o ícone do processo é 85% do payload de polling — cache por caminho corta 88,6%.**
  `get_system_overview` mandava o PNG em base64 de cada processo em toda coleta (1,8 kB por executável). O comando
  passou a aceitar `includeIcons` (default `true`): o shell e o flyout mandam `false` e o backend zera o ícone dos
  processos com caminho **antes** de serializar; pseudo-processo sem caminho mantém o PNG, porque não há chave para
  reidratar e trocar por glifo genérico seria regressão visual. O front guarda `caminho → data URI` num módulo
  próprio e pede um único `get_process_icons` em lote para os executáveis novos; caminho inexistente devolve `null`
  (nunca ícone fictício) e o lote é limitado a 64 caminhos. Medido no crate (5 processos, ícone de 1,8 kB):
  **10.420 → 1.190 bytes por ciclo**. Gate: typecheck/lint/vitest 561/build + rust fmt/clippy/528 testes. Promover a
  item do backlog (ou não) segue decisão do Lucas — a rodada entregou o resíduo que o P1-3 deixou aberto.
