- **2026-12-09 · P2-4 (resíduo): o mesmo processo aparecia em duas seções da tela Segurança.**
  `processes` e `connections` da auditoria de acesso remoto são fontes independentes: o backend
  classifica o processo uma vez e devolve uma linha por conexão. Renderizar as duas listas mostra
  `svchost.exe PID 1234` duas vezes (uma com contagem de conexões, outra por endpoint). Fundir não
  é só juntar JSX: a conexão pode vir de PID que a classificação não devolveu, e descartá-la
  esconderia justamente o listener desconhecido. `mergeProcessEvidence` agrupa por PID, cria linha
  sem selo para o PID não classificado e deixa a porta de escuta que não tem endpoint (`escuta: …`)
  na linha de metadados. Medido no `density-audit` (escuro 1440×900): **1.761 → 1.661 caracteres,
  93 → 84 nós, 7 → 6 cabeçalhos**, mesmos 23 controles, `duplicateTexts` sem `svchost.exe/PID/1234`,
  `overflowX` 0 e `clipped: []`/`errors: []` nos dois temas. O `reason` de cada endpoint, que
  descreve a direção, foi para `title` + `aria-label`: some da dobra, não some do leitor de tela.
