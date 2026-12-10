- **2026-12-04 · P1-2: "módulo sem teste" não é "lógica sem teste".** Os cinco módulos da fila já
  tinham testes de comportamento; faltava cobrir as funções puras que decidem classificação e
  compactação — limite de 0–100 de cota, fronteira de segmento de caminho, orçamento de nós do
  snapshot parcial. Auditoria barata: cruzar cada `fn` de produção com o texto do bloco
  `#[cfg(test)]`; nome ausente ali é o mapa das lacunas. Funções de IO/registro do Windows aparecem
  como falso positivo (não são testáveis sem a máquina) e devem ser descartadas por inspeção, não
  por `cfg`.
