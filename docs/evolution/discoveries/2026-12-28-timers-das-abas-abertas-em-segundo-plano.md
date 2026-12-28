- **2026-12-28 · Timers das abas abertas continuam rodando com a janela na bandeja.**
  A varredura anterior olhou só o shell (`App.tsx`) e a aba Rede; a janela `main` não
  desmonta a view ao ir para a bandeja (só navegar desmonta), então timer que vive
  dentro da tela segue disparando em segundo plano — é o cenário exato de
  "abrir -> usar -> ocultar" do #136. Encontrados: `AiProviderCycleButton` (2,4 s, em
  Serviços e Armazenamento — animação contínua, o WebView nunca fica ocioso),
  `PeripheralBattery` (30 s, `get_peripheral_batteries` enumera HID no backend),
  relógio de 1 s do `ServicesHub` durante instalação, relógio de 60 s do
  `DiskAnalyzer` e o poll de 4 s dos modais de IA com o modal aberto.
  - Correção: prop `isForeground?: boolean | null` (ausente/null = comportamento
    antigo) nos cinco pontos, repassado por `App`, `StorageView`, `BetaHub` e
    `TrayFlyout`; `ServicesHub`, `DiskAnalyzer` e `BetaHub` ganharam o prop só para
    chegar aos filhos (`AiProviderCycleButton`, `PeripheralBattery`, modais).
  - Invariante: `src/pollsForegroundInvariant.test.ts` varre `src/**/*.ts(x)` e
    reprova `setInterval(` sem `isForeground`/`visibilityState` fora dos isentos
    (janelas do Shell e overlay do assistente). Controle negativo rodado no repo:
    timer injetado em `src/Identity.tsx` → `expected [ 'src/Identity.tsx' ] to
    deeply equal []`; isentos conferidos por existência e varredura com piso de
    50 arquivos e 14 timers (renomear isento reprova em vez de esvaziar a regra).
  - Sem amostra nova de CPU: o log de 2026-12-28 mostra que o `TrySuspend` não foi
    recusado nenhuma vez em 1.16.9 (2 ocultações de `main` na sessão, 7 no total) —
    o critério do Lucas (≤2% de 1 núcleo após abrir→usar→ocultar, 1h+ de repouso)
    ainda depende de um ciclo na sessão dele.
