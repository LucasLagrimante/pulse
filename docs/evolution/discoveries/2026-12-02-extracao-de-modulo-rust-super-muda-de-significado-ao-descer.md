- **2026-12-02 · Extração de módulo Rust: `super::` muda de significado ao descer um nível.**
  Trecho recortado de `dock_window.rs` (filho de `custom_dock`) chamava `super::open_main_module()` —
  em `dock_window/state.rs` esse `super::` é `dock_window`, não `custom_dock`, e as cinco funções
  deixam de resolver. Importe-as explicitamente (`use crate::custom_dock::{...}`) e reescreva as
  chamadas; o compilador acusa cada uma como `E0425`. Campos de struct movida usados pelo pai
  exigem `pub(super)` no campo, não só na struct (`E0616`).
