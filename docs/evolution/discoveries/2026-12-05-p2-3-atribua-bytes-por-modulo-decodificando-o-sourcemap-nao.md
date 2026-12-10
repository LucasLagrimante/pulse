- **2026-12-05 · P2-3: atribua bytes por módulo decodificando o sourcemap, não pelo tamanho da
  fonte.** `vite build --sourcemap` + decodificar `mappings` (VLQ) dá os bytes minificados de
  cada arquivo; `sourcesContent` só mede a fonte e erra o alvo (react-dom: 625 kB de fonte →
  203 kB gerados). O vite **não** emite sourcemap de CSS: o CSS do entry (222 kB) só se mede
  por arquivo importado.
