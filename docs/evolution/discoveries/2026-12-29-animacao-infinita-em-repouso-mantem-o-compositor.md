- **2026-12-29 · O que mantém a janela visível em 60 fps é animação infinita em repouso — e o headless é cego a isso.**
  Depois do #162 o repaint do anel do FAB acabou, mas o anel continuava girando em laço
  (`assistant-fab-spin` 6 s `infinite`) no estado ocioso: animação compositável não custa thread
  principal nenhuma, e é justamente por isso que a sonda headless nunca explicou os 10–30% de um
  núcleo com a janela visível.
  - `Performance.getMetrics` com `--headless=new`: `Frames` = **0** em 8 s tanto numa página
    estática quanto na página com o anel girando (sem vsync o compositor não produz quadro), e
    `TaskDuration` = 0 ns nas duas. CPU da família Chrome: 0,5% e 0,12% de um núcleo. Ou seja, a
    sonda de 0,14–0,45% por aba parada mede só aquilo que o headless executa; o custo de
    composição só existe com janela apresentada de verdade (WSLg ou Windows).
  - Varredura das 50 regras com `infinite` em `src/**/*.css`: 49 dependem de estado
    (spinner/skeleton de carregamento, tocando mídia, `.is-launching`, ditado, disco crítico,
    overlay do assistente) e **uma só** valia em repouso — `.assistant-fab-ring`, montada na janela
    principal sempre que `pulseAssistant` está ligado. O motivo de o gasto aparecer só depois do
    `show()` e só no renderer da `main` fecha com esse único ponto.
  - Correção: o anel perdeu a animação no estado ocioso; o giro de 1 s ficou nos estados ativos
    (`is-listening`/`is-thinking`/`is-transcribing`), onde movimento significa atividade. O
    gradiente cônico continua estático no repouso — mudança visível mínima, sem borda nova.
  - Guarda estática em `src/styles/idleAnimations.test.ts`: varre os CSS de `src/`, exige seletor
    na allowlist de estados, acusa entrada obsoleta e tem controle negativo (`.painel-resumo {
    animation: girar 6s linear infinite; }` reprova). RED provado com `git stash` do CSS: o
    teste acusa `.assistant-fab-ring`.
  - Medição que falta: o ganho só se confirma com a janela visível e ociosa —
    `node scripts/mem-baseline.mjs --per-pid` nesse estado (prioridade renderer/gpu-process). O
    critério ≤2% de um núcleo em bandeja já está cumprido: 1,1% nesta rodada (29,3 s, 13
    processos, CPU toda no processo app, WS 150,7 MB, privada 394,3 MB).
