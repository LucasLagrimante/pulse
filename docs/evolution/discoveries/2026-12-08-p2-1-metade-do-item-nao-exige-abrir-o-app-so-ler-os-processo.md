- **2026-12-08 · P2-1: metade do item não exige abrir o app — só ler os processos dele.** O bloqueio
  valia para *subir* o app no ciclo; amostrar o app que **já está aberto** é leitura pura de
  `Get-Process` (WorkingSet, privada, `TotalProcessorTime`) e não toca em janela, config ou IPC.
  `scripts/mem-baseline.mjs` faz isso em 30 s e já entregou o repouso: 198,4 MB de WorkingSet e
  0,05% de 24 núcleos. Lição geral: antes de aceitar "precisa do app rodando" como bloqueio,
  separe *executar* o app de *observar* o app.
