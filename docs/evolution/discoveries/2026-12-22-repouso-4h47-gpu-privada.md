- **2026-12-22 · Repouso aos 4h47 (v1.16.0 relançado às 12:16): 13,3% de um núcleo e 278 MB privados no gpu-process.**
  Quarta amostra do dia na v1.16.0, mas de um **boot novo**: entre a amostra das 12:03 BRT (156 min do
  arranque das 09:26) e 12:16:13 os processos da família foram reiniciados (4 `pulse-windows` novos,
  `shell-recovery.json` regravado às 12:16; sem auto-update — `lastUpdatedAt` do `auto-update.json` é
  09:26). A janela das 17:03 BRT (20:03Z) é, portanto, aos **~4h47** do relançamento, mesmo estado de
  tela (só `PulseTopBarClass` 3440×32 visível, `Shell_TrayWnd` do explorer oculta, main 1851×1198 em
  1101,172, flyout 420×740, Alt+Tab 560×330, Runner 680×520, dock e tray ocultos).
  - **Números:** 13 processos (4 raízes + 9 descendentes, um a mais que as amostras da manhã:
    `crashpad-handler`), WorkingSet 221,5 MB (219,4–226,8), privada **625,4 MB** (621,3–635,2), CPU
    **0,56% de 24 núcleos (13,3% de um núcleo)** em 29,5 s.
  - **A curva do dia fecha a faixa:** 89,9% aos ~8 min, 86,7% aos ~29 min, 18,1% aos 156 min (boot das
    09:26) e 13,3% aos 4h47 (boot das 12:16). A queda concentra-se entre a meia hora e as 2h30; o piso
    com as webviews ocultas na v1.16.0 fica em ~13–18% de um núcleo.
  - **Privada ≠ WorkingSet:** 625,4 MB contra 221,5 MB (2,8x). Quem segura commit sem conjunto de
    trabalho é o `gpu-process` (pid 34120): **277,8 MB privados** (44% da família) com só 34,3 MB de
    WorkingSet e 1,81 s de CPU em 30 s. O renderer grande (32388) soma 87,4 MB privados, 81,3 MB de WS
    e 2,27 s. WorkingSet baixo não é app leve.
  - **Atribuição (30 s, sonda logo após a amostra):** renderer 32388 2,27 s (48%), `gpu-process` 1,81 s
    (38%), `pulse-windows` principal 0,58 s (12%); helpers e utility <0,05 s.
  - **Regra:** `at` em UTC mais "minutos desde o arranque" no `note` não bastam quando o processo
    reinicia no meio do dia — cite **o relançamento** (hora e origem) no `note`, senão 12:03 e 17:03
    parecem 5h37 do mesmo boot quando a segunda é 4h47 de outro.
