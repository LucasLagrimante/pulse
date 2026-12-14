- **2026-12-11 · Varredura de guarda por token, não por `head_sha`: a `landing-sync` ficou de fora.**
  O guard do pipeline de release (`scripts/lib/release-workflow-guard.mjs`) só olhava job que cita
  `workflow_run.head_sha`. A `landing-sync.yml`, que nasceu depois do PR #74, dispara no fim do
  `release`, roda `npm ci` no ref do run e recebe `LP_SYNC_TOKEN` — um PAT que escreve em outro
  repositório. Ou seja: o job de maior risco do pipeline era justamente o que a varredura não
  enxergava, porque ele nunca escreve `head_sha` (usa `head_branch` para o checkout). Regra nova:
  workflow disparado por `workflow_run` em que o job carrega `secrets.*`/`token:` ou faz checkout de
  `head_branch` exige a cláusula de origem (`head_repository.full_name == github.repository`).
  Ela é separada da regra de `head_sha` porque `event == 'push'` não vale atrás do `release`: o run
  automático chega com evento `workflow_run`. Corrigir com a cláusula errada passaria no teste e
  bloquearia o caminho normal.
  Armadilha do primeiro desenho: acusar todo job que roda `npm ci` deu falso positivo em
  `build-linux`/`build-macos`, que compilam a ref do **próprio** repositório (`release_tag` ou
  `github.ref`) — compilar a própria `main` não é pwn request. Sinal de risco é credencial de
  escrita alheia ou ref de run em checkout, não instalar dependência.
  Prova no repo real: remover a cláusula do `landing-sync.yml` derruba o teste (`sync: falta
  "…head_repository.full_name == github.repository"`), devolver volta ao verde; `npm test` 620.
  **Pendência que a rodada encontrou, fora do alcance do cron:** o secret `LP_SYNC_TOKEN` não está
  configurado — os runs de `landing-sync` terminam em 6 s pelo caminho de `::warning::` e o
  `release.json` no repo da landing segue em 1.10.1 com as Releases em 1.11.3. Criar o PAT
  fine-grained (`Contents: read/write` só no `pulse-lp`) e salvar como secret; depois rodar
  `landing-sync` por `workflow_dispatch` para recuperar a versão.
