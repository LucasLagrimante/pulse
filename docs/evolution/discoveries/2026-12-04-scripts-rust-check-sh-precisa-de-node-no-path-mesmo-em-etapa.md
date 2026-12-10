- **2026-12-04 · `scripts/rust-check.sh` precisa de `node` no PATH mesmo em etapa só de Rust.** O
  script chama `node` (hook do build) antes de invocar o cargo; sem o export do nvm ele morre em
  `node: command not found` e não chega ao espelho. Sempre
  `export PATH="$HOME/.nvm/versions/node/v24.18.0/bin:..."` antes do gate.
