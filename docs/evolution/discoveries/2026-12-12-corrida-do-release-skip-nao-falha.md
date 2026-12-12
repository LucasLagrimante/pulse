- **2026-12-12 · Corrida do release termina verde: "main andou" não é falha.**
  Com release automática no merge, dois merges próximos geram dois builds de ~20 min e o run mais
  antigo chega ao `git push origin HEAD:main` com a `main` já andada — non-fast-forward, run
  vermelho, nada publicado. A decisão (`scripts/release.mjs plan`) já recusa release quando `HEAD`
  não é o topo da `main`, mas isso só vale **no instante da decisão**; a janela real é o build.
  O que fecha o #81: comparar o commit compilado (`workflow_run.head_sha || github.sha`) com
  `origin/main` imediatamente antes de commitar/taguear. Igual → segue; diferente → `::notice::`,
  `exit 0`, nenhum commit e nenhuma tag (o run do merge mais novo publica).
  Três detalhes que uma leitura apressada perde:
  - **A distinção é "andou" × "recusado".** Push recusado com `origin/main` ainda na base do build é
    falha de verdade (permissão, ruleset, rede) e tem de continuar vermelha; por isso o `catch` do
    push refaz o `fetch` e só encerra verde quando a checagem de corrida confirma o movimento.
  - **Cancelar a tag exige gate em dois lugares.** `Publicar na GitHub Release` rodava com
    `steps.plan.outputs.release == 'true'`, e o `build-linux` fazia checkout de
    `release_tag` (a tag planejada) — sem a tag criada, o Linux sairia vermelho por checkout de ref
    inexistente. Passo de versão emite `tagged=true`; publicação e `build-linux` passam a exigi-lo,
    e `release_tag` fica vazio quando não há tag para o checkout cair no `github.ref`.
  - **Skip não pode virar falso verde em código.** A regra é função pura (`decideMainPush`) com
    controle negativo, e a varredura `workflowRaceProblems` lê o `release.yml` real: exige a
    checagem antes do push e da tag e as duas guardas acima. Sem SHA confiável, a função **não**
    inventa skip — devolve `push` e deixa o git decidir.
