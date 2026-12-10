- **2026-12-09 · BetaHub: a aba Dock (766 linhas de JSX) saiu do componente sem mudar um byte de markup.**
  Depois dos cortes anteriores, o maior arquivo do front era `BetaHub.tsx` (1.796 linhas) e a aba
  "Pulse Shell" era um bloco contíguo de 766 linhas. Ela desceu verbatim para
  `src/BetaHubDockTab.tsx` (`BetaHubDockTab`) e o shell ficou com o guard de aba + 33 props
  explícitas. Dois ganhos de mecanismo: (1) o estado de arraste (8 `useState`) morava no shell mas só
  era usado nesse bloco — foi para dentro da aba, o que tira 16 props da interface; (2) as props
  saíram de análise (declarações do escopo × identificadores do bloco), e `DockPatch`,
  `BetaFeatureKey` e `DockWidget` (`typeof TOP_BAR_WIDGET_CATALOG[number]`) ficaram exportados do
  módulo novo para o shell reusar os tipos. 1.796 → 1.051 linhas no shell, 762 linhas de JSX
  byte-idênticas (prova por `diff` do bloco original contra o extraído), 581 testes e gate verde;
  chunk lazy do BetaHub +1,25 kB (38,73 → 39,98) pelo custo de fronteira, entry inalterado
  (353,90 kB). Promover a item do backlog segue decisão do Lucas — é dívida residual do P0-1.
