# Arranque do Pulse: o que medimos e o que cortamos (P2-2)

Medição local, sem telemetria. O app registra os próprios marcos em memória
(`src/bootTimeline.ts`: `performance.mark` + o getter `window.__pulseBoot`) e o
QA lê essa linha do tempo no browser headless com `scripts/boot-benchmark.mjs`.
Nada sai da máquina: nenhum evento é enviado para fora e nada é gravado em disco.

## Como medir

```bash
# vite no ar (dev ou preview) e o IPC mockado do scripts/browser-fixture.js
PLAYWRIGHT_MODULES=<node_modules com playwright> \
  node scripts/boot-benchmark.mjs --url http://127.0.0.1:5199/
```

O relatório traz `shellMs` (primeiro `.app-shell` no DOM), `bootCompleteMs`
(quando o front pede ao Rust para fechar a splash), a linha do tempo de cada
`invoke` e os marcos de `window.__pulseBoot`.

Duas leituras diferentes, e elas não se confundem:

- **`dist` servido por `vite preview` com IPC mockado por script:** é o número
  de produção (sem o duplo-mount do StrictMode). `performance.getEntriesByType("paint")`
  não devolve nada no Chrome headless — o proxy de primeira pintura é o
  `shellMs` do `.app-shell`.
- **`vite` de desenvolvimento:** serve só para ver os marcos do app
  (`boot:start`, `overview:ready`, `task:<nome>`, `boot:complete`), porque o
  StrictMode duplica os efeitos e infla a contagem de invokes.

## Antes e depois (dist + IPC mockado, 1440x900, headless)

| medida | antes (b60fe25^) | depois (b60fe25) |
| --- | --- | --- |
| shell montado | 66 ms | 66 ms |
| `boot_complete` | 1.316 ms | 1.313 ms |
| invokes do arranque | 26 | 23 |
| última tarefa de boot | 1.065 ms (`get_hardware_telemetry`) | 593 ms (`list_recent_files`) |
| invokes duplicados | 0 | 0 |

`boot_complete` não muda porque ele é dominado pelo piso de splash
(`INITIAL_BOOT_MINIMUM_MS` = 1.200 ms), não pelas tarefas de boot: a coleta
inicial resolve em ~5 ms e o `boot_complete` espera o piso de propósito. O que
a rodada corrigiu é o que disputava CPU e IPC nativo durante esse piso e depois
dele.

No `vite` de desenvolvimento os marcos ficam visíveis: `boot:start` 384 ms,
`overview:ready` 384 ms, tarefas em 504 / 625 / 745 / 865 ms, `boot:complete`
1.592 ms.

## O que mudou

1. **Fila em série em vez de cauda fixa.** Eram cinco `setTimeout`
   (150/300/550/800/950 ms) que disparavam juntos com a pintura do shell.
   Agora `scheduleBootTasks` pede uma janela ociosa por tarefa
   (`requestIdleCallback` com teto de 120 ms; `setTimeout(0)` no jsdom/WebView
   antigo) e só agenda a próxima depois que a anterior assenta. Sem piso de
   tempo artificial, a cauda encurtou ~44%.
2. **GPU, dispositivos e térmica saíram da largada.** Os três alimentam só a
   aba Desempenho, que já os buscava ao abrir — na largada eram pedido nativo
   pesado (DXGI/VRAM, adaptadores de rede, sensores) para uma tela que não
   estava aberta. A telemetria expandida entrou no ramo da aba para não esperar
   o poll de 5 s no primeiro acesso.
3. **`get_debug_mode` uma vez.** O efeito dependia de `activeArea` e repetia o
   IPC a cada navegação (duas vezes ao abrir Debug, junto com `loadDebugAudit`).
   A releitura ao abrir a aba continua no `loadDebugAudit`, e um efeito de
   guarda mantém a aba fechada quando o modo está desligado.
4. **Cronômetro local.** `src/bootTimeline.ts` guarda até 64 marcos e 128
   invokes em memória; `window.__pulseBoot` devolve uma cópia. Serve para medir
   regressão de arranque em qualquer rodada de QA sem instrumentação ad hoc.

## Limites conhecidos

- O piso de splash (1.200 ms) domina o `boot_complete`; encurtá-lo muda o que o
  Lucas vê na abertura e é decisão de produto, não de performance isolada.
- O poll de 5 s (janela em primeiro plano) continua pedindo overview,
  dispositivos e térmica mesmo com a aba Desempenho fechada — próximo corte
  óbvio para uma fatia própria, mas fora do escopo do P2-2.
- `performance.getEntriesByType("paint")` volta vazio no Chrome headless; o
  `shellMs` do `.app-shell` é o substituto e mede montagem do React, não a
  pintura do compositor.
