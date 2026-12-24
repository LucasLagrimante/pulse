- **2026-12-24 · Repouso oculto 4h depois: CPU sobe para 26–30% de um núcleo e só o renderer da janela mostrada gasta.**
  Segunda amostra da v1.16.2 depois de mostrar→esconder (`node scripts/mem-baseline.mjs --seconds 30 --label idle
  --append`, 20:06:38Z), mesmo boot (processos `pulse-windows` de 12:59:57 BRT) e mesmo estado de tela da amostra
  das 2h06 (só `PulseTopBarClass` 3440x32 visível, `Shell_TrayWnd` oculta): 13 processos (3 `pulse-windows` +
  `pulse-assistant-host` + 9 `msedgewebview2`), WorkingSet 340,8 MB (244,6–371,4), privada 2.009,3 MB
  (1.912,1–2.039,7), **CPU 29,8% de um núcleo** (1,24% de 24); a bancada anterior, dois minutos antes, deu 26,2%
  de um núcleo e WorkingSet 302,9 MB. Contra os 16,7% aos ~2h06: o gasto **não** é cauda de arranque nem de
  pós-show — ele sobrevive (e sobe) depois de horas na bandeja.
  - **O log de 16:17 a 16:33 mostra um ciclo novo de uso:** a janela foi mostrada às 16:17:10 e escondida às
    16:33:00 (58 `system_overview` no `logs/debug-<data>.jsonl`, um a cada ~10 s, 4–6 s de duração cada); depois
    disso só `peripheral_battery` (~17 s) e `github_activity` (~5 min), ambos `rust-backend` — o front parou. A
    amostra cobre, portanto, dois ciclos de esconder no mesmo boot (13:08 e 16:33) e os dois terminam com o
    WebView2 pintando.
  - **Só um renderer gasta.** Atribuição por PID (30 s, 17:05 BRT): renderer `16992` (da sessão de 12:59:59)
    14,9% de um núcleo (4,48 s), `gpu-process` `19200` 7,2% (2,16 s), `pulse-windows` `38952` 4,8% (1,44 s),
    `pulse-assistant-host` 0,1%; os outros 7 `msedgewebview2` da família ficam em 0,0% — os WebViews das janelas
    que nunca foram mostradas (flyout, launcher, Alt+Tab) seguem suspensos. O defeito é da janela `main` que já
    foi exibida, não um piso global do WebView2.
  - **O front não é a causa:** sem nenhuma operação de front desde 16:33 e ainda assim renderer + `gpu-process`
    somam ~22% de um núcleo. Não é timer de tela nem JS: é o compositor do WebView2 pintando sem pausa, ou seja,
    o `TrySuspend` de `on_window_hidden` não segurou nesse ciclo (nem no de 13:08).
  - **Instrumentar antes de hipótese:** o #141 retoma em `Focused(true)` e em `Resized` com `is_visible()`, e o
    #137 suspende em toda janela oculta; os dois lados descartam o retorno (`let _ = core3.TrySuspend(&handler)`
    com handler `|_, _| Ok(())`). Sem registrar no log de debug o resultado do `TrySuspend` e cada chamada de
    `on_window_shown`, uma amostra não separa "suspend recusado" de "resume fora de hora" — e as duas pedem
    correções diferentes.
  - **Regra que fica:** o critério de CPU (≤2% de um núcleo) da issue #136 só vale para o estado "relançado pelo
    update e nunca mostrado". Depois de qualquer `show()`, um WebView2 oculto volta a pagar o piso da v1.16.0
    (~13–18% de um núcleo) e agora o dobro disso: 26–30%. Aceite de repouso no estado de uso segue aberto.
