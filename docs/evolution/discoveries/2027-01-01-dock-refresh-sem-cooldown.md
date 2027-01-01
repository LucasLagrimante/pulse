- **2027-01-01 · A thread da Dock reconstruía e redesenhava a cada evento de janela: ~12,6 por segundo sem cooldown (~2,9 % de um núcleo sob o cursor).**
  Com a Dock visível (o cursor sobre a pílula, medido por screenshot da faixa inferior) a thread
  `pulse-custom-dock` consumia **27,9 ms/s = 2,9 % de um núcleo** numa amostra de 30 s; na sessão
  inteira (boot 31/12 09:51, ~22 h) acumulou **800 s** de CPU (≈1,0 % de um núcleo em média), o
  maior item nativo do app. Os PRs #174/#175 cortaram o caminho com a Dock **oculta**
  (`reconcile_tick_deve_reconstruir`, `refresh_items_deve_reconstruir`); visível, cada
  `WM_APP_REFRESH_ITEMS` ainda virava `rebuild_items()` + `render()`.
  - **Taxa × custo:** a sonda de `SetWinEventHook` já medida na máquina dá **12,6 posts/s**
    (`NAMECHANGE` 10,45/s, `CREATE` 2,0/s, `DESTROY` 0,15/s). Dividindo os 27,9 ms/s pela taxa
    sai **~2,2 ms por evento** (0,56 ms de `enumerate_top_windows` + o resto no `render` D2D
    completo) — bate com o medido dentro de 1 %.
  - **Correção:** `REFRESH_MIN_INTERVAL_MS` = 250 ms (`refresh_items_pode_reconstruir` em função
    pura); o braço do `WM_APP_REFRESH_ITEMS` chama `state.refresh_items_agora()` dentro do
    cooldown, ou só marca `refresh_pending = true`. O tick do auto-hide (120 ms) chama
    `flush_pending_refresh()`. Teto: **4 reconstruções por segundo** em vez de 12,6 (≈3x menos
    CPU da thread sob hover); a revelação zera o pendente (já reconstrói e desenha).
  - **Travas:** `refresh_items_espera_o_cooldown_entre_eventos` (valor puro, controle negativo em
    249 ms), `refresh_items_por_evento_respeita_o_cooldown` + `invariante_do_cooldown_pega_a_forma_antiga`
    (varredura do fonte) e `tick_do_auto_hide_consome_o_pedido_pendente` (o pendente precisa de
    consumidor, senão o evento que caía no cooldown desaparecia).
  - **Medição contaminada por uso:** o mesmo thread deu 1,8 % e 2,9 % em duas janelas seguidas
    conforme o cursor passeava pela Dock — amostra de CPU de thread só vale com o estado de tela
    registrado, como já vale para WorkingSet.
  - **Aceite pós-`show()` do #136 segue pendente:** o log mostra `main: retomado por show` em
    01/01 03:00:13 (v1.16.22, `wasSuspended=true`) e **nenhum** `webview_memory::hidden` da `main`
    depois; a janela segue **visível** 5 h depois (sonda `EnumWindows` por PID), então não há
    repouso oculto para amostrar. `tray-flyout` e `window-switcher` seguem suspendo normalmente.
  - Gate: `rust-check fmt clippy test` OK (720 testes; `real_enumeration_reads_start_name_and_classifies`
    falhou como teste de máquina) · typecheck 8 s · lint 5 s · vitest 10 s · build 8 s.
