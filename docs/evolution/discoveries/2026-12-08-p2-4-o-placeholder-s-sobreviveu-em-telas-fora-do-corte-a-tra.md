- **2026-12-08 · P2-4: o placeholder `(s)` sobreviveu em telas fora do corte — a trava é varredura, não teste por tela.**
  Cinco contagens montadas no front ainda traziam `(s)`/`(ns)`/`(ões)`: rodapé do Explorador
  (`item(ns) exibido(s)`), dois contadores do Beta (`cota(s) fixada(s)`, `selecionado(s)`), o
  resumo de reindexação do vault (`alterada(s)`/`removida(s)`) e o aviso de custo desconhecido da
  IA (`requisição(ões)`). Todas passaram a usar `quantia()`. Teste por tela só cobre o estado que
  o fixture monta, então a trava virou varredura: `src/copyPlaceholders.test.ts` lê
  `src/**/*.ts(x)` do disco e exige a palavra colada no parêntese, ignorando chamada de membro
  (`Math.abs(s)`, `.then(s)`) e linha de comentário — sem isso a varredura acusa 4 falsos positivos.
