- **2026-12-29 · Anel do FAB e equalizador animavam custom property/altura e repintavam a cada quadro.**
  Com a janela principal visível e ociosa o renderer dela é quem gasta (ver descoberta de 28/12);
  o que sobrou de contínuo no código é animação infinita que não é compositável.
  - Sonda em Chrome headless (Playwright + CDP `Performance.getMetrics`), anel de 46 px com
    `conic-gradient` animando a custom property registrada `--fab-angle`: 83,3 e 98,8 ms de
    `TaskDuration` por 5 s (`RecalcStyle` 30–37 ms), contra 3,0–4,7 ms do mesmo anel girando por
    `transform: rotate`. São ~1,7–2% de um núcleo para repintar um botão parado, o tempo todo — o
    FAB fica visível na janela principal sempre que o beta `pulseAssistant` está ligado.
  - Varredura dos `@keyframes` de `src/` (51 arquivos CSS): só dois animavam geometria
    (`shell-topbar-eq` e `shell-media-eq-bar`, `height` das barras do equalizador do tocador) e
    duas custom properties registradas (`--fab-angle`, `--orb-angle`). Nada mais anima layout.
  - Correção: `transform: rotate` no anel do FAB e no orbe do overlay; `transform: scaleY` com
    `transform-origin: bottom` nas barras (altura fixa na máxima, estado parado em escala 0.3 /
    0.36, igual ao de antes). Invariante `src/styles/keyframesRepaint.test.ts` varre os CSS de
    `src/` e reprova `@keyframes` com geometria ou custom property, com controle negativo
    (`transform`/`opacity`/`border-*`/`var()` passam) e guarda de contagem. RED provado revertendo
    os quatro arquivos: acusa os quatro keyframes.
  - Repouso de bandeja medido hoje (v1.16.15, sessão de 08:36 BRT, 13 processos com WebViews
    suspensas): 1,3% de um núcleo, WS 116,2 MB, privada 411,2 MB, CPU toda no processo app. Segue
    faltando a amostra pós-`show()` (1 h+ oculta): o log de debug de 29/12 não tem
    `main: retomado por`, ou seja a janela principal nunca foi exibida nessa sessão.
  - O custo de 10–30% de um núcleo com a janela visível não fecha só com isso: a sonda headless
    com o fixture mede 0,14–0,45% de um núcleo por aba parada (Armazenamento 2,9% só no primeiro
    ciclo depois do clique; perfil de 6 s dá 5 ms em `DiskFlowCanvas.tick`). Falta amostra com a
    janela visível e o log dizendo qual tela está aberta.
