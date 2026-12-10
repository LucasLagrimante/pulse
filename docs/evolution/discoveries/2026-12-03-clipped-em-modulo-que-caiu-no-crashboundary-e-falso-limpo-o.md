- **2026-12-03 · `clipped: []` em módulo que caiu no `CrashBoundary` é falso limpo — o fixture era a causa.**
  Serviços, Segurança e Rede e segurança recebiam `[]` do `mockIPC` e liam campos de um array
  (`.services`, `.sessions`, `.processes`), caíam no error boundary e a tela ficava sem sombras — o
  detector devolvia zero. Com os shapes reais no fixture (abda075) os três módulos renderizam e o audit
  mede a tela de verdade. Ao fechar fatia de UI, conferir `chars`/screenshot por aba além de
  `clipped: []`.
