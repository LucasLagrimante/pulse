- **2026-12-09 · P1-5 (resíduo): `role="dialog"` deixou de depender de cada componente lembrar do hook.**
  Nove diálogos já usavam `useDialogA11y`, mas quatro não tinham contenção de `Tab` e/ou perdiam o foco
  ao fechar, e cada um tratava `Esc` no lugar errado: `ExplorerDialogs` no `onKeyDown` do input (tecla
  morta com o foco em "Cancelar"), `ExplorerNetworkLogin` no `<form>` mais um efeito de foco à mão,
  `PrivilegeIndicator` e `VoiceModelSelector` em listener de documento com `setOpen` solto. O adaptador
  sem DOM que dois arquivos reimplementavam virou `DialogA11y`, exportado por `ui/dialogA11y.ts`: monta
  o hook e devolve `null`, então serve a container que já existe no JSX sem mudar o DOM. A trava é
  varredura — `src/ui/dialogA11ySweep.test.ts` exige que todo arquivo com `role="dialog"` cite
  `DialogA11y|useDialogA11y` (allowlist: overlays HUD do `AssistantOverlay`, que nunca fecham) — porque
  teste por tela cobre só o modal que o fixture monta e o próximo nasce sem teclado. Detalhe de jsdom
  que custou iteração: `userEvent.tab()` move o foco por conta própria e ignora o `preventDefault` do
  hook; a contenção de `Tab` só é mensurável no `keydown` cru. 13 testes novos (594 no total), entry
  353,89 → 353,99 kB pelo custo de fronteira de módulo. Promover a item do backlog segue decisão do Lucas.
