- **2026-12-09 · flyout: três máquinas de estado saíram do componente sem tocar no JSX.**
  `TrayFlyout.tsx` (2.021 linhas) tinha dispositivos de áudio, mixer de volume e portas dev no meio
  do corpo, cada um com efeito, poll e limpeza próprios. O corte é o mesmo da extração de views
  (bloco verbatim, nomes intactos): os trechos desceram por faixa de linha para `src/flyoutMedia.ts`
  virando `useAudioDevices`, `useMixerPanel` e `useDevPortsPanel`, e o componente passou a receber
  estado e handlers pelos retornos. Três detalhes custaram iteração: (1) os painéis se alternam, então
  `open`/`setOpen` e o `setPortsOpen` cruzado entram como props — a regra de exclusão continua no
  componente, onde estava; (2) efeito que dependia de `flyoutMode` virou booleano `openOnAudioMode` e
  o lint passa a exigir `setOpen` nas deps, porque setter vindo de prop não é reconhecido como
  estável; (3) helper puro usado pelo JSX (`sanitizeMixerLevel`) precisa ser exportado do módulo,
  senão sobra `TS2304` no render. 2.021 → 1.721 linhas, 7 testes novos, entry do bundle inalterado
  (352,90 kB) e chunk lazy do flyout +1,15 kB (62,09 → 63,24) pelo custo de fronteira de módulo.
  Promover a item do backlog (ou não) segue decisão do Lucas — a rodada entregou dívida residual do
  P0-1 na maior tela do app.
