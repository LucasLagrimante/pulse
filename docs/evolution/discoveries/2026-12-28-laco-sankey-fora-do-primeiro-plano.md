- **2026-12-28 · O último laço contínuo do front era o canvas do Sankey (`DiskFlowCanvas`).**
  Depois do gate de polls (#153) e de timers (#154), sobrou um único laço de `requestAnimationFrame`
  que vivia enquanto a janela existisse: o `tick` do `DiskFlowCanvas` (aba Armazenamento) pedia
  frame novo a cada ~16 ms mesmo com `document.hidden` (só pulava o desenho) e não olhava o primeiro
  plano. Com a janela visível atrás de outra ou na bandeja, renderer e `gpu-process` seguiam
  repintando — a assinatura de ~10% + ~8% de um núcleo medida em 28/12 com o front sem falar com o
  backend.
  - Correção: `shouldAnimateFlow` (função pura em `src/diskFlowLoop.ts`) decide o laço por
    `document.hidden`, `prefers-reduced-motion` e `isForeground !== false`; `syncLoop` liga/desliga
    o laço em `visibilitychange` e na troca de `isForeground`; `DiskFlow` e `StorageView` repassam
    o sinal que a view já recebia para o `DiskAnalyzer`. `isForeground` ausente/`null` preserva o
    comportamento antigo, como no `AiProviderCycleButton`.
  - Prova: 3 casos de componente (`src/DiskFlowCanvas.loop.test.tsx`, com stub de contexto 2D —
    jsdom não implementa canvas) e 6 casos puros; sem a correção o componente reprova 2 de 3.
  - Lição: um laço de `requestAnimationFrame` não aparece em varredura de `setInterval`/`setTimeout`;
    o invariante de polls não o cobre. `document.hidden` dentro do `tick` só evita o desenho, não o
    agendamento — para parar de gastar é preciso cancelar o frame e religar por evento.
  - Ainda em aberto no #136: a amostra de aceite (≤2% de um núcleo após abrir → usar → ocultar, 1 h+)
    depende de um ciclo na sessão do Lucas; o resíduo com a janela **focada** e visível (animação do
    próprio Sankey) continua por definição.
