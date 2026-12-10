- **2026-12-05 · P1-4: padronizar estado de UI sem resetar CSS é o único caminho barato.**
  Vinte classes `*-empty` espalhadas por treze módulos não pediam um redesign: pediam um
  componente com o mesmo contrato semântico (role por estado) e a mesma cascata. A solução foi
  deixar o layout no chamador (`className` com a classe do módulo) e escrever as regras do painel
  em `:where()`, especificidade zero — assim nenhuma tela perdeu `display`, `gap` ou tipografia e
  a rodada fechou sem screenshot de regressão. O `role` é parte do contrato, não detalhe: onde o
  texto já era anunciado como aviso local, `role="status"` é passado explícito em vez de herdar
  `alert` do `kind`.
