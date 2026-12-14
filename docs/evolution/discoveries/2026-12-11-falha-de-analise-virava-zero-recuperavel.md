- **2026-12-11 · `unwrap_or_default()` transformava pânico em "0 B recuperável".**
  `spawn_blocking(...).await.unwrap_or_default()` consome o `JoinError` de um panic e o
  payload devolvido fica indistinguível de "varredura concluída, nada a liberar": a tela de
  limpeza afirmava `RECUPERÁVEL 0 B · Analisado agora` quando o cálculo tinha morrido, e o
  usuário concluía que não havia espaço a recuperar. Comando que devolve coleção precisa
  devolver `Result`: lista vazia como fallback de erro é dado falso (AGENTS.md §1.2), mesmo
  com a varredura em `spawn_blocking`.
  A mesma armadilha aparece no front: `invoke(...).catch(() => [])` apaga o motivo e a seção
  "opcional" desaparece sem aviso. Erro precisa de estado próprio (`insightsError`) e de
  renderização como aviso — seção ausente não é o mesmo que seção indisponível.
  O fixture de QA responde sucesso, então o ramo de erro não existe em screenshot: a prova é
  teste que rejeita o `invoke` (valor "Indisponível" no lugar do número e `role="alert"` na
  seção), não `clipped: []`.
