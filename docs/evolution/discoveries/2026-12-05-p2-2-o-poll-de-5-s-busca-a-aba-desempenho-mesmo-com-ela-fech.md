- **2026-12-05 · P2-2: o poll de 5 s busca a aba Desempenho mesmo com ela fechada.** Com a janela
  em primeiro plano, o intervalo pede overview, dispositivos e térmica a cada 5 s; dispositivos e
  térmica só alimentam a aba Desempenho. Candidato a item próprio: condicionar o trio ao
  `activeArea` (o overview continua de pé, é o que o shell usa). Não entrou no P2-2 porque muda
  semântica de poll e merece teste próprio.
