- **2026-12-31 · A Dock oculta por auto-hide seguia varrendo janelas a cada 1,1 s (0,51 ms por chamada).**
  Amostra de bandeja do boot de 09:51 (v1.16.22, `main` nunca exibida, ~4h de arranque): 12 processos
  (4 raiz + 8 WebView2 suspensos), WorkingSet 181,9 MB, privada 265,0 MB, CPU **0,7 / 1,9 / 1,3% de um
  núcleo** em três janelas (29 s, 29 s, 92 s — a variação é atividade do usuário/hook, a série anterior
  de bandeja ficou entre 0,9 e 1,7%). Tudo no processo `pulse-windows`; os WebView2 em 0%. Segue
  dentro da meta revisada (≤ 2% de um núcleo), mas a mostra pós-`show()` continua indisponível: o log
  de 31/12 não tem `main: retomado por`.
  - Hipótese do timer da Dock: com `dockAutoHide` ligado a Dock fica oculta quase sempre e o
    `TIMER_RECONCILE_ID` (1,1 s) chamava `rebuild_items()` + `render()` sem conferir
    `hidden_by_autohide`; `render` já retorna cedo nesse estado, então sobrava a varredura completa
    — `enumerate_top_windows` (EnumWindows + `DwmGetWindowAttribute` + `GetWindowTextW` +
    `resolve_host_exe_path` por janela) mais `refresh_widget_feed`/`poll_trash`.
  - Medição no espelho NTFS (`--nocapture`, 20 voltas com as 5 janelas abertas na hora):
    **0,51 ms por chamada** de `enumerate_top_windows` → ~0,46 ms/s, ~0,05% de um núcleo (o total de
    1,3% é dividido entre vários timers da barra/Dock e o hook de teclado global, que reage ao mouse
    do usuário; nenhum item isolado pesa mais que isso).
  - Correção: `reconcile_tick_deve_reconstruir(hidden_by_autohide)` puro guarda o braço
    `TIMER_RECONCILE_ID`; a revelação (`else if was_hidden` em `update_visibility_state`) chama
    `rebuild_items()` antes de `reposition_window`, que é quem recalcula o layout a partir dos itens.
    `status()`/`item_count()` ficam com o último valor até a próxima revelação (só lido no painel de
    status do Shell).
  - Travas em `dock_window.rs`: invariante de fonte do braço do timer (tem de citar o guard) + a
    revelação tem de reconstruir os itens, com controle negativo das duas formas antigas e a
    tabela-verdade da função pura. RED provado mutando só o espelho (`if true` no braço e
    `rebuild_items()` fora da revelação).
  - Gate: `rust-check fmt clippy test` OK — 711 testes (2 de máquina filtrados, `real_enumeration…`
    falhou como esperado) · `typecheck` 8 s · `lint` 4 s · `vitest` 11 s · `build` 9 s.
