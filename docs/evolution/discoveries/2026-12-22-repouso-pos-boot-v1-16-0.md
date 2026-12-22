- **2026-12-22 · Repouso pós-boot na v1.16.0: ~90% de um núcleo aos 8 min e 86,7% aos 29 min.**
  O app v1.16.0 (release recém-instalada, aberto pelo arranque automático 64 s depois do boot da
  máquina: boot 09:25:26, app 09:26:30 BRT) foi amostrado duas vezes no mesmo boot, mesma janela
  de 30 s e mesmo estado de tela — só `PulseTopBarClass` (3440×32) visível, `Shell_TrayWnd` oculta
  (`dockHideNativeTaskbar`), `Tauri Window` principal 1216×819, flyout 420×740, dock e tray
  ocultos; 12 processos (4 `pulse-windows` + 8 `msedgewebview2`, sem `pulse-assistant-host`).
  - **Aos ~8 min (12:35Z):** WorkingSet 252,4 MB (248,2–260,2), privada 532,7 MB (530,7–535,5),
    CPU **3,74% de 24 núcleos (89,9% de um núcleo)** em 29,3 s.
  - **Aos ~29 min (12:56Z):** WorkingSet 305,3 MB (303,8–306,2), privada 540,9 MB (539,3–542,2),
    CPU **3,61% (86,7% de um núcleo)** em 29,4 s.
  - **O ~90% de um núcleo no estado oculto não é da versão nem do auto-update.** A v1.13.8, ~10 min
    depois de um `--updated-relaunch`, deu 90,1% nesse mesmo estado; a v1.16.0, ~8 min depois de um
    boot frio, deu 89,9%. É comportamento de arranque com as webviews ocultas, reproduzível em
    release instalada do zero.
  - **A queda é lenta:** −3,2 pontos em 21 min (89,9 → 86,7%), não uma cauda curta — coerente com
    os 64,2% da v1.13.8 às 3h20. WorkingSet subiu 53 MB (252,4 → 305,3) com a privada +8 MB
    (532,7 → 540,9): páginas compartilhadas crescendo, não vazamento.
  - **Atribuição aos 29 min (30 s, total 24,38 s ≈ 81% de um núcleo):** `gpu-process` (pid 12604)
    13,69 s (56%), renderers 25212 e 24596 5,22 s e 5,06 s (21% cada), `pulse-windows` principal
    0,41 s (1,7%) — 98% do gasto é WebView2. O `gpu-process` já somava 1.014 s em ~30 min de vida
    (~56% de um núcleo em média desde o arranque).
  - **A comparação com a v1.13.8 aos ~10 min no estado oculto não é de conjunto igual:** 11
    processos lá contra 12 agora, privada 507,3 MB contra 532,7 MB (+5%) e WorkingSet 382,6 contra
    252,4 MB — WorkingSet é compartilhado e não fecha a conta entre boots; a privada é a métrica
    comparável.
  - **Regra:** no estado oculto a taxa do primeiro minuto pós-arranque sobrevive à meia hora;
    compare sempre com o mesmo estado de janela e minutos desde o arranque, e repita no mesmo boot.
