- **2026-12-05 · P2-4: densidade se mede no DOM, não no screenshot.** Screenshot mostra que está
  "cheio", mas não diz o que cortar. `scripts/density-audit.mjs` devolve, por aba, caracteres e nós
  de texto visíveis, botões, cabeçalhos, badges, classes de hint/meta e os textos repetidos — é o
  que aponta o rótulo duplicado e o placeholder `(s)` sem julgamento estético. A tela Segurança
  (maior densidade medida: 1.842 chars, 7 cabeçalhos) rendeu cinco cortes sem perder um controle.
