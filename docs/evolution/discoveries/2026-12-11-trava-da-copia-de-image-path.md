- **2026-12-11 · Trava da cópia de image_path: varredura de fonte, não teste por chamador.**
  A issue #72 mediu quatro cópias do wrapper `OpenProcess` +
  `QueryFullProcessImageNameW` e a dedupe deixou uma só em `src-tauri/src/process_identity.rs`
  (`image_path`/`image_path_lower`, buffer de 32 KiB no lugar dos 512 do tray). O que faltava era
  a **volta**: cópia nova compila e funciona no caminho feliz, então o defeito chega na tela (nome
  de processo ausente) e não no gate. `src/processIdentityInvariant.test.ts` fecha isso como
  varredura textual de `src-tauri/src/**/*.rs`: o nome da API aparece em um arquivo só. Teste de
  comportamento por chamador só cobre os chamadores de hoje — a lição é a mesma da copy de
  `(s)`/`(ões)` (`src/copyPlaceholders.test.ts`) e da acessibilidade (`dialogA11ySweep`): invariante
  de projeto é varredura, não caso por caso.
  O desenho que ficou: texto lido do disco com `node:fs` importado dinamicamente e raiz por
  `process.cwd()` (não há `@types/node` no `tsconfig`; mesmo caminho de `src/styles/cssBudget.test.ts`),
  regra extraída em **função pura** e **controle negativo** — nome da API em `tray.rs` acusa, no dono
  não acusa, e caminho com separador do Windows casa o dono. A prova é no repo real: injetar
  `QueryFullProcessImageNameW` em `tray.rs` derruba o teste (`expected [ 'src-tauri/src/tray.rs' ] to
  deeply equal []`) e reverter volta ao verde.
  Duas guardas contra falso limpo, porque varredura vazia passa sem medir nada: o arquivo dono tem de
  existir e conter a API (renomear `process_identity.rs` reprova em vez de esvaziar a regra) e a
  caminhada tem de achar mais de 50 módulos. Custo no gate: 15 ms, zero dependência nova, e o
  `npm test` foi de 613 para 616 testes.
  Fecha o resto do critério do #72 no lado do gate. Promover a item de backlog (P0/P1) segue decisão
  do Lucas — a fila é dele.
