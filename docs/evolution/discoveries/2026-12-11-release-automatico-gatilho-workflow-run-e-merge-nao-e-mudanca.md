- **2026-12-11 · Release automático: o gatilho é a conclusão do `ci`, e merge de PR não é mudança.**
  Três armadilhas custaram desenho antes de a automação fechar. (1) **`needs` não cruza
  workflows**: para exigir "CI verde no mesmo SHA" o gatilho tem de ser `workflow_run` de
  `ci.yml` com `types: [completed]` e `if: conclusion == 'success'`; disparar em `push: main` e
  checar depois deixaria release sair de commit vermelho. (2) **Todo intervalo carrega merges**:
  um PR só de `docs:` chega na `main` como `Merge pull request #N …` (sem tipo) e, se o PR resolveu
  conflito, mais um `merge: origin/main …` (tipo `merge`). Sem excluir os dois, `classifyRelease`
  responde `patch` sempre e o "quando necessário" pedido pelo Lucas nunca acontece — por isso
  `decideRelease`/`NON_RELEASE_TYPES` vivem na lib testada, e não no YAML. (3) **A versão tem de
  ser commitada depois do build**: bump + tag antes do instalador transforma build vermelho em tag
  órfã que nenhum intervalo futuro vai republicar; commitar no fim (mesmo conteúdo já compilado)
  mantém a tag e a Release juntas. No caminho, o job Linux precisa dar `checkout` **na tag** —
  `github.sha` de um `workflow_run` é o SHA pré-bump, e o `.deb`/`.AppImage` sairia com a versão
  velha anexada à Release nova. Fechar com tag/commit via `GITHUB_TOKEN` é o que impede loop
  (`ci` não roda de novo, `release` não re-dispara), e o bot pode empurrar na `main` porque o
  ruleset dela só bloqueia non-fast-forward e deleção.
