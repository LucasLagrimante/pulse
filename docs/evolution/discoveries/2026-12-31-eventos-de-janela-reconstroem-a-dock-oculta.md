- **2026-12-31 · Eventos de janela do sistema reconstruíam a Dock oculta ~12,6 vezes por segundo.**
  Depois do #174 (timer de reconciliação), o resíduo de repouso com a barra visível estava em
  **1,2% de um núcleo** (boot de 09:51, v1.16.22, 12 processos, WebViews suspensas em 0%). Sonda por
  thread (`Get-Process.Threads.TotalProcessorTime`, duas leituras de 20 s) mostrou que tudo está no
  processo `pulse-windows` e concentrado em **4 threads** (0,39 + 0,31 + 0,23 + 0,16% de um núcleo);
  a maior soma 132,6 s em ~7 h de vida = **0,53% de um núcleo**.
  - Sonda de `SetWinEventHook` (contagem de 20 s, `id_object == 0`): **`EVENT_OBJECT_NAMECHANGE`
    10,45/s**, `EVENT_OBJECT_SHOW` 2,65/s, `EVENT_OBJECT_CREATE` 2,00/s, `EVENT_OBJECT_DESTROY`
    0,15/s, `EVENT_SYSTEM_FOREGROUND` 0,05/s.
  - Os hooks da Dock (`dock_window::install_win_event_hooks`) cobrem FOREGROUND, CREATE, DESTROY e
    NAMECHANGE → **~12,6 posts/s** de `WM_APP_REFRESH_ITEMS`; cada um chamava `rebuild_items()` +
    `render()`, e `render` já sai cedo com `hidden_by_autohide` (auto-hide ou tela cheia). Com
    `dockAutoHide` ligado a Dock está oculta quase o tempo todo.
  - Custo por reconstrução: `enumerate_top_windows` medida em **0,562 ms** (sonda no espelho NTFS,
    50 voltas, 5 janelas) → 12,6 × 0,42–0,56 ms ≈ 5,3–7 ms/s, ou seja **0,5–0,7% de um núcleo** — bate
    com o acumulado da thread mais quente (0,53%).
  - Correção: `refresh_items_deve_reconstruir(hidden_by_autohide)` puro guarda o braço
    `WM_APP_REFRESH_ITEMS`; oculta, o evento não reconstrói nem desenha. A revelação já reconstrói
    (`else if was_hidden` em `update_visibility_state`, guardado por `revelacao_reconstroi_itens`),
    então o primeiro quadro depois do hover continua atual.
  - Travas em `dock_window.rs`: invariante de fonte do braço (`bloco_do_refresh_items` +
    `refresh_items_reconstroi_com_a_dock_oculta`), controle negativo da forma antiga e tabela-verdade
    da função pura. RED provado mutando só o espelho (`cargo test --lib refresh_items_nao_reconstroi`).
  - Sobra para a próxima fatia: o hook da barra superior (FOREGROUND/NAMECHANGE/SHOW) ainda recebe
    ~13 posts/s e chama `refresh_foreground_app` + `refresh_keyboard`; filtrar NAMECHANGE por
    `hwnd == GetForegroundWindow()` deve cortar ~10/s (candidato, não medido).
  - Sonda de thread no espelho: precisa de `PULSE_TEST_MANIFEST=1` e do `CARGO_TARGET_DIR` do
    `rust-check.sh` (`%LOCALAPPDATA%\pulse-build\target`); sem os dois o binário de teste morre com
    `0xc0000139` (STATUS_ENTRYPOINT_NOT_FOUND).
  - Gate: `rust-check fmt clippy test` OK — 716 testes (2 de máquina filtrados, `real_enumeration…`
    falhou como esperado) · `typecheck` 8 s · `lint` 4 s · `vitest` 11 s (790) · `build` 9 s.
  - Segue pendente o critério da issue: amostra de repouso pós-`show()` (1 h+ oculta) — o log de
    31/12 não tem `main: retomado por`.
