- **2026-12-11 · Falha de telemetria precisa de limiar e de horário, não só de catch.**
  O flyout polla `get_system_overview` a cada 5 s e o `catch` era vazio: backend travado virava
  "CONECTANDO" perpétuo, indistinguível de "abrindo". Três decisões fecharam o estado sem
  regressão de layout. (1) **Limiar em ciclos, não em tempo absoluto**: `OVERVIEW_FAILURE_THRESHOLD`
  = 3 falhas consecutivas (15 s) fica em `appShared.ts` junto do `TELEMETRY_POLL_INTERVAL_MS`,
  então o número muda em um lugar só e uma leitura lenta não pisca erro. (2) **Falha não apaga
  valor**: o `setOverview` só roda no sucesso, e o horário da última leitura boa é guardado em
  estado próprio — é ele que transforma "—" em "valor de 10:04", que é a informação que o usuário
  precisa para decidir entre esperar e reiniciar. (3) **Retry zera o contador**: o botão repete a
  coleta na hora e, se falhar, volta a "conectando" até fechar outro ciclo de 3 — sem isso o
  primeiro clique deixaria a faixa presa na tela mesmo com a telemetria de volta.
  O estado vive só em `flyoutMode === "full"`: as janelas modulares (áudio, rede, relógio) não
  usam o overview e uma faixa vermelha ali seria ruído novo.
  Testar isso não é possível com clock real: o teste é `vi.useFakeTimers` + `Promise.reject` no
  mock de `invoke`, avançando 5 s por ciclo e afirmando que a primeira e a segunda falha continuam
  em "CONECTANDO" — o caminho de sucesso existente continua sendo o controle negativo.
  **QA headless de estado de erro exige sonda própria**: o `browser-fixture.js` responde sucesso em
  `get_system_overview`, então a faixa nunca aparece no `shadow-clipping-audit`. Copiar o script e
  trocar o `mockIPC` por `throw` (mais 17 s de espera para os 3 ciclos) custou um minuto e deu
  `clipped: []` nos dois temas, `chars` 502 → 518 e o print mostrando texto e botão na mesma linha.
  Vale lembrar que `page.screenshot()` estoura timeout nesse Chrome: a captura sai por
  `Page.captureScreenshot` do CDP.
