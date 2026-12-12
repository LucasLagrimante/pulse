- **2026-12-12 · Log apendado sem gate: `memory-baseline.jsonl` entrava sem validação.**
  O QA do #85 apontou o buraco e ele é estrutural: `scripts/check-evolution-logs.mjs` validava
  `metrics/`, `discoveries/` e a fila do `backlog.md`, mas não o único arquivo que ainda é apendado
  linha por linha. Na prática, uma linha truncada (processo morto no meio de um `--append`), um `at`
  repetido por reexecução da bancada ou um `min > avg` entravam na série sem nada ficar vermelho — e
  a próxima medição de repouso passaria a comparar com um número inválido. O gate proíbe
  `metrics.jsonl` justamente porque arquivo único volta a conflitar entre PRs, mas proibir não é
  validar o que substituiu.
  Regra que fecha: **todo caminho versionado que o ciclo escreve precisa de uma regra no gate, com
  invariante de domínio, não só "é JSON"**. Aqui: `at` presente e único, `ws_mb`/`private_mb` com
  `min ≤ avg ≤ max`, contagens inteiras > 0 e CPU ≥ 0, tolerando campo ausente para a amostra antiga
  continuar válida.
  Prova por mutação no arquivo real, não só em fixture: injetada uma linha com `min 500 > avg 496.5`,
  o gate sai 1 apontando `memory-baseline.jsonl:2`; restaurado o arquivo, volta a verde. Também se
  validou o conteúdo do #85 (2 amostras, `problemas: []`) antes do merge, para o gate não virar
  vermelho no dia seguinte por falso positivo.
  Fica pendente da decisão do Lucas: o texto do P2-1 no backlog ainda manda registrar em
  `docs/evolution/metrics.jsonl`, caminho que o gate proíbe — corrigir é editar a especificação de um
  item aberto da fila, o que não é papel da rodada.
