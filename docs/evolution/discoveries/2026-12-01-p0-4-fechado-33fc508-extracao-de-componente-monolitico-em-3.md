- **2026-12-01 · P0-4 fechado (33fc508) — extração de componente monolítico em 3 camadas.**
  Ordem que fez o split ser barato: (1) tipos + helpers puros + ícones (sem React/IPC), (2) views
  com o JSX **verbatim** e props nomeadas como as variáveis do shell, (3) hooks por assunto
  (abas/navegação, ações de entrada, pré-visualização, diálogos). O shell ficou com a composição
  e o wiring; `export *` de `types`/`model` preservou a superfície pública usada por testes e
  `lazyModules`. Duas armadilhas: um `return ( {cond && ...} )` com **irmãos JSX** não compila
  (o bloco precisa virar fragmento — vale para banners, menu de contexto, diálogos e preview);
  e passar setters direto para a view mantém o JSX intacto, mas handlers com
  efeito colateral extra (fechar edição de caminho/menu ao navegar) precisam ficar no shell, senão
  a view vira depósito de regra de navegação. Ganho medido: 1.883 → 354 linhas no shell, com os
  mesmos 5 testes de comportamento do explorador passando antes e depois.
