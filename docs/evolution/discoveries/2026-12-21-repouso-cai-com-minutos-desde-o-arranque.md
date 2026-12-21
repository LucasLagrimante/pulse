- **2026-12-21 · CPU de repouso cai à metade entre 8 e 10 min após o relançamento do auto-update.**
  A amostra da v1.13.8 (auto-update 1.13.7 → 1.13.8, relançada com `--minimized-to-tray` ~10 min
  antes, máquina recém-ligada) mediu **11 processos** (4 raízes + 7 descendentes, sem
  `pulse-assistant-host`), WorkingSet 382,6 MB (378,5–387,4), privada 507,3 MB, CPU **3,75% de 24
  núcleos (90,1% de um núcleo)** — 2,1x a amostra da v1.13.7 (43,7%) no mesmo estado de tela.
  - **O CPU de repouso depende de quantos minutos o app tem desde o arranque.** Duas sondas de
    atribuição aos 7–8 min deram **181,6%** (30 s) e **190,2%** (10 s) de um núcleo; a janela oficial
    de 30 s, aos ~10 min, deu 90,1%, e uma sonda de 15 s logo depois 93,4%. O `gpu-process` foi
    26,67 s em 30 s no pico (89% de um núcleo) e 8,1 s em 15 s depois (54% de um núcleo) — mesmo
    processo, taxa diferente. Sem "minutos desde o arranque" no `note`, a série compara arranque com
    repouso.
  - **O consumo é do render do WebView2, não do backend.** No pico, `gpu-process` (26,67 s) e dois
    renderers (14,22 s e 12,51 s) somam ~98% dos 54,5 s da árvore; `pulse-windows` principal gastou
    1,05 s em 30 s, e o log de depuração só traz `peripheral_battery` (~15 s) — nenhum poll de IPC
    em laço.
  - **O que está visível não é o que pesa.** `EnumWindows` por PID: só a `PulseTopBarClass`
    (3440×32, nativa em Direct2D) está visível; `Pulse` (1216×819), a Dock
    (`PulseMacDockLayeredClass`) e o flyout (420×740) estão ocultos — os renderers que gastam CPU
    são das duas webviews escondidas. Amostra de `Get-Process` em 5 s confirma a fila do topo da
    máquina: `msedgewebview2` (gpu) 67,6% de um núcleo, dois renderers 27,8% cada, `pulse-windows`
    4,6%.
  - **Confundidor declarado:** máquina com 39 min de uptime e app relançado pelo auto-update 10 min
    antes da coleta; uma amostra não separa custo da v1.13.8 de custo dos primeiros minutos
    pós-arranque (a v1.13.7 de 2026-12-20, também pós-auto-update, deu 43,7%). Antes de chamar de
    regressão, registre minutos desde o arranque e uptime no `note` e repita com o app em repouso de
    verdade (sessão parada há mais de 15 min).
