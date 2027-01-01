- **2027-01-01 · `NAMECHANGE` de janela de fundo custava ~0,5 ms por post no hook da Barra Superior.**
  O hook da Barra (`topbar::events::fg_event_proc`) escuta FOREGROUND, NAMECHANGE e SHOW, e todo
  evento que não é SHOW virava `WM_APP_FOREGROUND_CHANGED` — cada post roda
  `refresh_foreground_app` + `refresh_keyboard` no UI thread da Barra.
  - Sonda no espelho NTFS (2.000 voltas, janela em foco real): `GetForegroundWindow` 0,023 µs +
    `GetWindowThreadProcessId` 0,051 µs + `GetKeyboardLayoutList` 0,760 µs + `GetKeyboardLayout`
    1,392 µs — o custo não está nas chamadas Win32, e sim em **`resolve_active_app_name`: 493,7 µs**
    (caminho do exe + nome oficial do PE a cada post). Total **≈ 0,50 ms por post**.
  - Taxa medida antes (sonda de `SetWinEventHook`, 20 s): NAMECHANGE 10,45/s, SHOW 2,65/s,
    FOREGROUND 0,05/s → **~13 posts/s**, dos quais ~10,45 são NAMECHANGE de janela em segundo plano
    (aba de navegador, terminal, título de qualquer janela), que não mudam o app ativo. Custo
    **5,18 ms/s ≈ 0,52% de um núcleo** (18,7 s por hora).
  - Correção: `evento_muda_estado_da_barra(event, hwnd, foreground)` puro — NAMECHANGE só passa
    quando `hwnd == GetForegroundWindow()` (e foreground != 0); FOREGROUND e SHOW seguem
    incondicionais. Sobra ~2,7 posts/s ≈ **1,3 ms/s ≈ 0,13% de um núcleo**.
  - Travas em `topbar/events.rs`: tabela-verdade da função pura (`namechange_de_janela_de_fundo_nao_posta_foreground_changed`,
    `foreground_e_show_continuam_postando`), invariante de fonte (`hook_filtra_namechange_antes_de_postar`
    + `bloco_do_hook`) e controle negativo da forma antiga. RED provado mutando só o espelho.
  - Armadilha do invariante: o bloco de `fg_event_proc` tem que terminar no item seguinte
    (`\nfn `), não em `topbar_wndproc` — a definição da regra mora no meio e `fn nome(` casava a
    chamada, deixando o teste verde mesmo com o filtro removido.
  - Gate: `rust-check fmt clippy test` OK — 722 testes (4 novos; 2 de máquina filtrados) ·
    `typecheck` 7 s · `lint` 5 s · `vitest` 10 s · `build` 9 s.
  - Segue pendente o critério da issue: amostra de repouso pós-`show()` (1 h+ oculta).
