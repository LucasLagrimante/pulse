- **2026-12-28 · O custo pós-`show()` que sobra é CPU de renderer com a janela visível, não o `TrySuspend`.**
  Amostra de 28/12 (1.16.9, boot às 09:11 em `--minimized-to-tray`, `main` ocultada às 09:11:29
  com `WebView suspenso`, reexibida às 12:41 e ainda visível no meio da tarde): a soma da família
  deu 20,7% → 30,7% de um núcleo em duas janelas de 15–30 s, sem front conversando com o backend
  (o log de debug só tinha `peripheral_battery` e `github_activity` no intervalo).
  - Atribuição por processo (CPU acumulada desde o arranque, 4,99 h de vida): renderer criado
    às 09:11:24 (janela `main`, antes do primeiro frame da Barra Superior às 09:11:31) 619,8 s;
    `gpu-process` 451,5 s; `pulse-windows` 335,1 s; os outros dois renderers da família (flyout e
    shell, criados 09:11:29 e 09:11:31) ficaram em 3,3 s e 0,7 s. Ou seja, o gasto não é do shell.
  - Conta que fecha: 10,7% medidos × 6050 s desde o `show()` = 647 s ≈ os 619,8 s acumulados. O
    período oculto (3,5 h antes de 12:41) rendeu ~0: com a janela oculta o `TrySuspend` **está**
    segurando — o resíduo de 22% de 24/12 era o caminho de recusa corrigido no #150.
  - O que sobra é repintura contínua com a janela visível e ociosa. Candidatos no código: laço
    `requestAnimationFrame` do `DiskFlowCanvas` e animações CSS `infinite` do painel aberto — não
    é o `setInterval` de poll (o invariante de `pollsForegroundInvariant` cobre todos). Confirmar
    exige saber qual tela está aberta; o log não diz.
  - Ferramenta: `node scripts/mem-baseline.mjs --per-pid` atribui o delta da janela por processo
    (`renderer`/`gpu-process`/`app`, limiar de 0,5% de um núcleo, processo nascido na janela fora).
    Antes cada rodada reescrevia uma sonda ad hoc para responder "quem gasta".
  - Próximo passo do #136 continua sendo a amostra de repouso pós-`show()` (1 h+ oculta): rodar
    `--per-pid --append` quando o log de debug tiver `main` ocultada depois de exibida.
