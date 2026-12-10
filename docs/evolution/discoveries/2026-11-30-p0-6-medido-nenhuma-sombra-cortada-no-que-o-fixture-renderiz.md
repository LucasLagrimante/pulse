- **2026-11-30 · P0-6 medido: nenhuma sombra cortada no que o fixture renderiza.** O detector
  (`--theme dark|light`, `--mount launcher|flyout`, `--shell audio|peripherals|quotas|clock`)
  devolve `clipped: []` em todas as configurações; o único `overflowing` é o botão
  `flyout-process-close` passando do fim da lista de processos — conteúdo maior que a área de
  rolagem, que o script classifica fora do total e é esperado.
  Armadilha registrada: `clipped: []` de Serviços é **falso limpo** — a tela cai no
  `CrashBoundary` (`Cannot read properties of undefined (reading 'length')` em
  `ServicesHub.tsx`) porque o fixture não mocka aquele IPC. Antes de declarar um módulo auditado,
  confira o screenshot: um módulo que não renderiza também não reporta sombra cortada.
