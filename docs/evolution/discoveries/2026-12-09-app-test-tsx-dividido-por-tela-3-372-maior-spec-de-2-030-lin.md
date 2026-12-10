- **2026-12-09 · `App.test.tsx` dividido por tela: 3.372 → maior spec de 2.030 linhas em seis arquivos.**
  O maior arquivo do front era o spec de shell herdado do P0-1 (76 testes em dois `describe` de topo:
  formatadores, `TrayFlyout` standalone, reconciliação e limpeza de disco, e o shell inteiro). O corte
  foi por bloco contíguo de `describe`, com cabeçalho repetido por arquivo — `vi.mock` é hoisted e não
  se compartilha por import: `appFormatters` (145), `TrayFlyout` (716), `DiskAnalyzer.scan` (238),
  `DiskCleanup.flow` (137), `App.shell` (2.030) e `uiComponents` (193). Dois detalhes custaram
  iteração: (1) o bloco "DiskAnalyzer (Tree Size View)" renderiza `<App />` e dependia do `beforeEach`
  do describe de shell (mock de `invoke` por comando); sem ele o app fica no overlay de boot e o teste
  falha por texto ausente, então esse bloco foi junto com o shell em vez de virar arquivo próprio;
  (2) `registeredEventListeners` precisa ser `let` só no arquivo que o reinicializa no `beforeEach` —
  nos outros o ESLint exige `const`. Contagem de testes preservada (76 `it`, nenhum `it.each`; 581 na
  suíte, 58 arquivos) e o entry do bundle não muda, porque spec não entra no build.
