- **2026-12-12 · Run verde de 8 s: a landing ficou duas versões atrás.**
  O #73 nasceu para o site acompanhar a Release e o mecanismo chegou: `landing-sync.yml` roda atrás do
  `workflow_run` do `release`. Mesmo assim o `release.json` no ar dizia **1.11.3** com as Releases
  1.11.4 e 1.11.5 publicadas — o último commit no `pulse-lp` era o de 1.11.3.
  Causa: o secret `LP_SYNC_TOKEN` nunca foi criado. O passo que trata o token ausente emitia
  `::warning::` e o job terminava **verde em 8 s** (14:57:56 → 14:58:04); a lista de runs mostrava
  sucesso e nada sinalizava o atraso — o motivo só aparecia abrindo o log.
  Regra que fecha: credencial ausente é **falha**, não aviso — `::error::` + `exit 1`. A trava segue o
  padrão do #82/#83: `landingSyncTokenProblems` lê a **condição** do passo (`env.LP_TOKEN == ''`),
  exige `exit 1` naquele passo (um `exit 1` em outro passo não conta) e é chamada pelo
  `guardProblems`, então qualquer varredura de workflow já cobre o caso. Mutação no workflow real:
  `[]` intacto, remoção do `exit 1` acusa `sync/sem-token`; trocar o `exit 1` por `true` acusa igual.
  Diagnóstico rápido: run de **segundos** + `release.json` atrasado = caminho de falha. O aceite da
  sincronização é `https://pulse.lagrimante.com.br/release.json`, nunca o verde do run — o run prova
  o push no `pulse-lp`, e é o deploy de lá que publica.
  Consequência operacional: recuperar versão perdida é configurar o secret e rodar o workflow à mão
  (`workflow_dispatch`, que roda na default branch), não lançar release novo.
