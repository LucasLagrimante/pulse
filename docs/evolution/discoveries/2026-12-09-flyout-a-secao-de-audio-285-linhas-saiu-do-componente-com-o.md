- **2026-12-09 · flyout: a seção de áudio (285 linhas) saiu do componente com o markup intacto.**
  Depois dos hooks, o que restava grande em `TrayFlyout.tsx` era o JSX: dispositivos padrão, mixer
  de volume e portas dev ocupavam um único `<section className="flyout-audio">` contíguo. Ele desceu
  verbatim para `src/FlyoutAudioSection.tsx` e o shell ficou com 33 props explícitas (estado, setters
  e handlers) mais o guard de aba. Dois detalhes de mecanismo: (1) `MixerSpeakerIcon` vivia no
  `TrayFlyout` e era exportado sem consumidor externo — foi junto para a view, evitando ciclo de
  import; (2) para não duplicar literais de tipo, `flyoutMedia.ts` passou a exportar
  `AudioDevicesApi`, `MixerPanelApi` e `DevPortsApi` como `ReturnType<typeof use…>`, e a view usa
  `Api["campo"]` em cada prop. 1.725 → 1.465 linhas, 285 linhas de JSX byte-idênticas (prova por
  `diff` contra `git show HEAD:src/TrayFlyout.tsx`), 581 testes e gate verde; entry do bundle
  inalterado (353,89 kB) e chunk lazy do flyout 63,28 → 64,40 kB (+1,12 kB de fronteira de módulo).
  A auditoria de sombra no mount flyout devolve o mesmo `chars` (502) e o mesmo overflow
  pré-existente do baseline — refactor sem mudança de DOM. Promover a item do backlog segue decisão
  do Lucas: é dívida residual do P0-1.
