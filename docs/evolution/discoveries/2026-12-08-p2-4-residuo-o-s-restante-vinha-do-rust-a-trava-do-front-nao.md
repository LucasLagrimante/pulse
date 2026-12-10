- **2026-12-08 · P2-4 (resíduo): o `(s)` restante vinha do Rust — a trava do front não alcançava.**
  Oito arquivos do backend montavam resumo de auditoria, aviso de progresso e diagnóstico com
  `sessão(ões)`, `dia(s)`, `certificado(s)`, `pacote(s)`, `janela(s)` e `processo(s)`: 17 frases que
  a tela exibe prontas. Uma regra só no front não resolve — `crate::plural::contar(n, singular,
  plural)` escolhe a expressão inteira (substantivo e adjetivos concordando) e a varredura de
  `src/copyPlaceholders.test.ts` passou a ler os `.rs` de `src-tauri/src`. Dois filtros são
  obrigatórios no regex do Rust: exigir as aspas do literal na mesma linha (`foo(s)` é chamada de
  função) e descartar `http(s)` (esquema de URL). Sem eles a varredura acusa falso positivo e o
  impulso é consertar o detector em vez da copy.
