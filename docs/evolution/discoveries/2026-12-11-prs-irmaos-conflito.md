- **2026-12-11 · Dois PRs irmãos no mesmo arquivo: cada um "MERGEABLE", o par conflita.**
  A mesma issue (#72) rendeu duas fatias em PRs separados — #77 (tray/dock/dev_ports/
  network_security/security_audit) e #78 (launcher/áudio/reunião) — justamente para não tocar
  arquivo do outro. Só que os dois declaram o wrapper em `src-tauri/src/process_identity.rs`:
  o GitHub avalia cada PR **contra a main**, então ambos apareceram `MERGEABLE`, e o conflito só
  existe no par. A prova barata antes de anunciar merge é
  `git merge-tree --write-tree origin/<branch-a> origin/<branch-b>` (exit 1 = conflita), não o
  badge `mergeable` do PR — mesma lição do `CONFLICTING` stale, na direção oposta.
  Resolução aplicada: merge do primeiro PR na branch do segundo (`git merge
  origin/auto/pulse-evolution-image-path`), mantendo o wrapper único com `image_path_lower` e o
  teste de PID inválido do segundo; chamadores intactos. Gate de Rust no merge (538 testes) e
  `npm run verify` (613) verdes antes do push.
  Regra que fica: duas fatias da mesma issue que compartilham a base (aqui, o módulo comum) não
  se entregam como PRs independentes — nasça a segunda **da branch da primeira**
  (`git worktree add … -b <b2> <sha-da-b1>`) e declare a ordem de merge no corpo; reempilhar
  depois custa um merge commit e invalida o veredito do QA por OID.
  Invariante ainda não travado: depois de #77+#78, `rg -n "QueryFullProcessImageNameW"
  src-tauri/src` deve listar só `process_identity.rs` — vale um teste de varredura de fonte
  (candidato a item próprio) para as cópias não voltarem.
