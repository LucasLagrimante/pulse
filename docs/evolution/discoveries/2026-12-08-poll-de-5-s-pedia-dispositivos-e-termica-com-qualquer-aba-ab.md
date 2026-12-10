- **2026-12-08 · Poll de 5 s pedia dispositivos e térmica com qualquer aba aberta.**
  `get_performance_devices` e `get_hardware_telemetry` só alimentam a aba Desempenho (que já os
  busca ao abrir, junto de `get_performance_details`), mas o intervalo de 5 s os pedia em todas as
  abas: dois IPC nativos por amostra sem consumidor — 24 chamadas por minuto em repouso fora da
  aba. O poll passou a ler a aba ativa por ref (`activeAreaRef`, para não reiniciar o timer a cada
  navegação); o overview continua no intervalo, porque o shell e o flyout o consomem. Trava em
  `App.test.tsx` (`keeps devices and thermal telemetry out of the poll…`), com fake timers
  contando chamadas: zero fora da aba, mais de uma com ela aberta — e o teste reprova se o gate
  voltar.
