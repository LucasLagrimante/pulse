- **2026-12-08 · cabeçalho do módulo: o nome da tela saiu da dobra.**
  O `ShellHeading` repetia o nome três vezes na mesma dobra (nav + eyebrow em caixa alta +
  prefixo do `h2`). Entregue: `ModuleCopy` deixou de ter `eyebrow` (o nome não existe mais na
  copy, então não pode voltar por descuido), o eyebrow mostra a posição (`MÓDULO 03`; `INFO` e
  `BETA` nas duas telas fora da numeração) e quatro títulos perderam o prefixo que repetia a
  aba. Medido no `density-audit` (escuro 1440×900, 10 abas): **9.393 → 9.226 chars (−167)** e
  −2 nós por tela (a eyebrow era três nós de texto: nome, barra e índice); `overflowX` 0 em
  claro/escuro e em 1180×780, `clipped: []` e `invalid: []` nas 10 abas. Promover a item do
  backlog (ou não) segue decisão do Lucas — a rodada só entregou a descoberta.
