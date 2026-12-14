- **2026-12-12 · Guarda de release: presença de texto não é trailer de condição.**
  O QA do #82 derrubou a varredura anterior sem esforço: apagado `&& steps.race.outputs.moved !=
  'true'` do `if` do passo de versão, os 9 testes continuavam verdes — a string sobrevivia em outro
  ponto do job e a varredura lia o corpo inteiro, não a condição. Mesmo buraco em `outputs.tagged ==
  'true'`, que aparece na linha de `outputs.release_tag` do job e mascarava a remoção do `if` do
  `build-linux`.
  Regra que fecha: para cada trava, ler o `if` do **passo/job certo** (`stepBlocks` +
  `conditionAt`), nunca `body.includes(...)`. Três exigências quando existe `id: race`: a decisão no
  `if` do passo que roda `git tag -a`, `outputs.tagged == 'true'` no passo que roda `gh release
  create`, e `needs.<job>.outputs.tagged == 'true'` no `if` de quem depende do job que publica. Job
  desligado (`if: false`) não é cobrado, e workflow sem a decisão de corrida passa vazio — a regra
  liga sozinha quando a trava entra na main.
  Prova por mutação no release.yml do #82: `[]` intacto, remoção do `moved` acusa
  `build-sign-publish/version`, remoção do `tagged` acusa `build-linux`. Lição geral: teste de
  guarda que procura string no corpo do job aprova a própria regressão que deveria impedir.
