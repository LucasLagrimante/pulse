# Release do Pulse

O release deixou de ser só manual em 2026-12-11: **merge na `main` publica versão quando o conteúdo
pede**. A tag anotada `vX.Y.Z` continua funcionando como antes e o `workflow_dispatch` continua só
compilando (não publica). Regras de versão, notas e landing seguem em
`.agents/skills/lancar-versao/SKILL.md`.

## Quando sai versão

`scripts/lib/release-version.mjs` (`decideRelease`) olha os commits desde a última tag:

| Intervalo desde a última tag | Resultado |
|---|---|
| só `docs:`, `test:`, `chore:`, `ci:`, `build:`, `style:` e merges | **nada** é publicado |
| `feat:` pontual, `fix:`, `perf:`, `refactor:`, `revert:` | release **patch** |
| módulo `.rs` novo com `#[tauri::command]` ou `feat` em 3+ áreas | release **minor** |
| `!` ou `BREAKING CHANGE` em qualquer commit | release **major** |

Commit fora do padrão convencional conta como mudança (conservador); merge de PR
(`Merge pull request …`) não conta. O commit do próprio release (`chore(release): …`) nunca entra.

## Fluxo automático (`release.yml`)

1. O `ci.yml` do push na `main` termina. O `release.yml` é disparado por **`workflow_run`
   (completed)** — `needs` não cruza workflows, então "CI verde no mesmo SHA" só é exigível assim.
   CI vermelho ou `cancelled` = nenhuma release.
   O gatilho **não** exige `push`: `workflow_run` também conclui para o `ci` de um pull_request, e o
   filtro `branches` casa pelo nome da branch (um fork pode chamar a branch de `main`). Por isso
   `decidir` (e `build-sign-publish`, que faz o mesmo checkout) exigem
   `workflow_run.event == 'push'` **e** `head_repository.full_name == github.repository` antes de
   qualquer passo — sem isso o job rodaria código de terceiro com `contents: write` e secrets.
2. Job `decidir` (Ubuntu, ~1 min): roda `node scripts/release.mjs plan --event main` e publica
   `release`, `version` e `tag` como outputs. Sem release, o build Windows nem começa.
3. Job `build-sign-publish` (Windows): `plan --apply` grava a versão nos 6 arquivos e as notas;
   o instalador é compilado (voz + NSIS + assinatura opcional) e testado; **só depois do asset
   pronto** o workflow commita `chore(release): versão X`, cria a tag anotada (notas = mensagem da
   tag), dá push na `main` + tag e cria a Release com o instalador. Build vermelho não deixa tag
   órfã apontando para uma versão que nunca saiu.
4. Job `build-linux` anexa `.deb`, `.AppImage` e `SHA256SUMS-linux.txt` à mesma Release.
5. `concurrency: release-pulse` (`cancel-in-progress: false`) serializa tag manual e merge: as duas
   nunca publicam ao mesmo tempo.
6. `landing-sync.yml` dispara quando o `release` conclui com sucesso (`workflow_run`) e também por
   `workflow_dispatch`: roda `npm run lp:sync:release` e commita/push no `pulse-lp`, que é quem
   publica o site. Depende do secret `LP_SYNC_TOKEN` (PAT fine-grained com `Contents: read/write`
   **só** no `pulse-lp` — o `GITHUB_TOKEN` não escreve em outro repositório). Sem o secret o job
   **falha**: antes ele saía verde em ~8 s e a landing ficava na versão anterior sem nenhum sinal —
   foi assim que o site parou em 1.11.3 com a Release já em 1.11.5.
   O espelho usa `PULSE_LP_DIR`: o padrão do script (`../pulse-lp`) é o irmão da raiz do repo, mas no
   runner o checkout do `pulse-lp` fica em `$GITHUB_WORKSPACE/pulse-lp` (um nível abaixo) — sem a
   env o script escrevia numa pasta inexistente, o commit não via diff e o job anunciava "Landing já
   estava sincronizada" (1.11.4 → 1.11.9 verdes com o site em 1.11.3). No CI, espelho ausente agora
   derruba o job.

Tag e commit criados com o `GITHUB_TOKEN` **não disparam** outros workflows — é isso que evita
loop entre `ci`, `release` e a release do próprio release.

## Decisão de versão é código testado

`plan` não tem lógica própria de classificação: usa `decideRelease`/`classifyRelease`, cobertos em
`scripts/lib/release-version.test.mjs`. Dá para ver a decisão de qualquer estado local:

```bash
node scripts/release.mjs plan                  # JSON: release, tipo, versão, tag e razões
node scripts/release.mjs plan --apply          # grava versão + notas (não commita, não tagueia)
node scripts/release.mjs check                 # pré-condições do fluxo manual
node scripts/release.mjs verify X.Y.Z          # Release, assets, hashes e release.json no ar
```

O `plan` recusa agir quando `HEAD` não é o topo de `origin/main` (a rodada mais nova decide) e quando
a tag calculada já existe — as duas guardas são o que impede release duplicado com dois merges
próximos.

## O que continua manual

- **Landing/auto-update**: a sincronização do site é automática (`landing-sync.yml`, passo 6), mas
  depende do secret `LP_SYNC_TOKEN`. Sem ele o job falha e o site continua na versão anterior;
  configure o secret e rode o workflow à mão (`workflow_dispatch`, que roda na default branch) para
  recuperar a versão — lançar um release novo não é o caminho. O aceite está em
  `https://pulse.lagrimante.com.br/release.json`, não no run verde: o run prova o push no `pulse-lp`,
  e é o deploy de lá que publica.
- **Major**: sai sozinho se o commit declarar a quebra (`!` / `BREAKING CHANGE`). Sem essa marcação,
  quem decide é o fluxo manual — o classificador não adivinha.

## Se algo falhar

- **Build vermelho**: nada foi commitado nem tagueado; corrija o código e o próximo merge decide de
  novo (o intervalo continua aberto desde a última tag).
- **Falha entre a tag e a Release** (raro, só depois do build): apague a tag
  (`git push origin :refs/tags/vX.Y.Z`), refaça no commit novo com as mesmas notas. A versão não muda.
- **`main` andou durante o build**: o passo *Conferir corrida na main antes de publicar* compara o
  commit compilado com `origin/main` antes de commitar/taguear. Se andou, o run termina **verde** com
  `::notice::` e nada é tagueado — o run do merge mais novo é quem publica (issue #81). Push recusado
  sem a `main` ter andado continua vermelho: é falha de permissão, ruleset ou rede, não corrida.
  Regra em `scripts/lib/release-race.mjs`, coberta por `release-race.test.mjs`.
- **Release publicada com asset**: nunca reaproveite a versão nem mova a tag — lance um patch.
