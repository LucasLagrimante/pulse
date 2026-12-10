- **2026-12-05 · P2-2: o teto do `requestIdleCallback` é o ritmo da fila, não uma folga.**
  Com `{ timeout: 400 }` cada tarefa de boot caía exatamente 400 ms depois da anterior no Chrome
  headless — a página nunca reporta idle, então o timeout vira piso. Com 120 ms o mesmo ciclo
  fechou em 120 ms por tarefa e a cauda do arranque caiu de 1.065 para 593 ms. Em janela visível o
  callback resolve no primeiro idle (antes que o teto), mas o teto precisa ser curto para não ser
  ele a definir a duração.
