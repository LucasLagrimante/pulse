- **2026-12-14 · Espelho da landing no diretório errado: verde sem publicar.**
  O `landing-sync` rodava com `success` em ~15 s e o site continuava na versão anterior. O log do
  passo de commit dizia "Landing já estava sincronizada" — e era verdade no diretório errado:
  `sync-landing.mjs` espelha em `resolve(rootDir, "..", "pulse-lp")`, que no checkout local é
  `~/projects/pulse-lp`, mas no runner `rootDir` é `$GITHUB_WORKSPACE` e `../` é o diretório PAI do
  workspace, enquanto o `actions/checkout` do `pulse-lp` (com `path: pulse-lp`) cria
  `$GITHUB_WORKSPACE/pulse-lp`, um nível abaixo. `existsSync` falso → bloco de espelho pulado em
  silêncio (`if (existsSync(sibling))` sem `else`) → `git add -A` no checkout real sem diff → o passo
  encerra com "já estava sincronizada". Resultado: Releases 1.11.4 → 1.11.9 publicadas, site parado
  em 1.11.3, seis runs verdes.
  Correção: `PULSE_LP_DIR` (env) fixa o caminho real do espelho
  (`resolveSiblingLpDir` em `scripts/lib/landing-sync-path.mjs`), o workflow passa
  `${{ github.workspace }}/pulse-lp`, e `siblingLpMirrorProblem` derruba o job quando o diretório não
  existe **no CI** (fora dele o espelho segue opcional).
  Regra que fica: verde em pipeline que publica em outro repositório só vale com prova no destino —
  `release.json` no ar e último commit do repositório da landing, nunca o `conclusion` do run. E todo
  comentário do tipo "no runner isso é o mesmo caminho" é hipótese: conferir no log o
  `Working directory is '…'` do checkout, que foi o que denunciou a diferença de um nível.
