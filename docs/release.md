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

- **Landing/auto-update**: o workflow publica a GitHub Release, mas **não** roda
  `npm run lp:sync:release` nem empurra o `../pulse-lp`. O `release.json` que o auto-update lê é
  atualizado por esse passo. Depois de uma release automática, o passo 5 de
  `.agents/skills/lancar-versao` continua obrigatório para o app instalado enxergar a versão.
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
