- **2026-12-11 · `workflow_run` casa branch por nome: release precisa de guarda de origem.** O filtro
  `branches: [main]` do `workflow_run` compara o NOME da branch da run que concluiu, não a origem:
  o `ci` de um pull_request de fork cuja branch se chama `main` casa o filtro. Se o job do release
  faz checkout de `workflow_run.head_sha` com `contents: write`, executa código de terceiro com o
  token do repo (pwn request que a doc `secure-use` proíbe). Guarda mínima, no `if` do próprio job:
  `workflow_run.event == 'push'` **e** `workflow_run.head_repository.full_name == github.repository`;
  `needs` vazio pula, mas o job que também faz checkout de `head_sha` (o build Windows) merece a
  condição explícita para ficar auditável. A regra virou varredura:
  `scripts/lib/release-workflow-guard.mjs` acusa todo job que cite `head_sha` sem as duas cláusulas
  (comentário não conta, senão prosa satisfaz o teste) e o teste roda sobre o `release.yml` real com
  controle negativo no arquivo anterior.
