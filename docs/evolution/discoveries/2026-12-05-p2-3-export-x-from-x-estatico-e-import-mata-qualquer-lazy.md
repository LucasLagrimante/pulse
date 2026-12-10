- **2026-12-05 · P2-3: `export { X } from "./X"` estático é import — mata qualquer lazy.**
  O `TrayFlyout` já era candidato a chunk próprio, mas o `App.tsx` o reexportava para os
  testes; a reexportação é um import estático e mantinha os 39,3 kB no entry de **todas** as
  janelas. Para tirar um módulo do chunk de entrada é preciso remover a reexportação e apontar
  os consumidores (inclusive `.test.tsx`) para o módulo.
