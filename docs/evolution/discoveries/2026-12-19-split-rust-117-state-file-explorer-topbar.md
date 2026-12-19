- **2026-12-19 · Split de módulo Rust em diretório: visibilidade, unsafe e layout puro testável (issue #117).**
  `state.rs` 2.821 → `state/{mod,preview,geometry}.rs` (2.415) e `file_explorer.rs` 2.532 →
  `file_explorer/{mod,pins}.rs` (2.388); `topbar/render.rs` 798 → `bar_layout.rs` puro + helpers de
  pintura (nenhuma função > 125 linhas). O que vale reusar:
  - **Filho não expõe `fn` privada para o pai.** `use self::pins::*` no `mod.rs` só traz itens
    `pub(super)`; helpers do bloco movido (`pins_file_path`, `build_pinned_folder`) precisam de
    `pub(super)` também, senão E0425 no pai.
  - **Visibilidade em módulo neto:** `pub(super)` dentro de `state/preview.rs` vale só em `state`;
    método chamado por `dock_window.rs` (avô) precisa de `pub(in crate::custom_dock::dock_window)`.
    Reexportar `pub(super) use self::geometry::*;` no pai exige que os itens do filho tenham pelo
    menos a mesma visibilidade.
  - **Helpers de pintura Direct2D viram `unsafe fn` (edition 2021).** `ID2D1RenderTarget::*` exige
    unsafe; marcar cada helper como `unsafe fn` e deixar só o bloco que os chama dentro de
    `unsafe { }` evita ~20 blocos internos e passa no clippy `-D warnings` (sem `unused_unsafe`).
    `create_bar_brushes` usa `?` sobre `Option` para manter o "tudo ou nada" das 10 brushes.
  - **Layout puro por injeção de medida:** `compute_bar_layout(&BarLayoutInput, &dyn Fn(&str, BarFont, f32) -> f32)`
    devolve `BarLayout { items, right_draw_items, tray_screen_rects, app_text }`. O teste âncora
    usa medida sintética (10 px/char) e trava `Clock.left=924/right=990` em 1000 px; o controle
    negativo (largura 500) prova que o widget que não cabe é descartado em vez de sobrepor a
    esquerda. `HitAction` não deriva `Debug`: asserte com `matches!(&item.action, HitAction::Clock)`.
  - **Fronteira de `return` preservada:** `paint_bar` devolve `bool` (false só quando `BindDC`
    falha) para o chamador só gravar `self.items` se a janela foi ligada — comportamento idêntico
    ao `return` antecipado do original.
