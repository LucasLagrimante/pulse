- **2026-12-06 · P2-4: o detector mede o estado vazio, e isso decide o corte.** O fixture de IPC
  não devolve sensores, adaptadores nem discos, então o que ele mede são os *fallbacks* de cada
  card ("Adaptadores de rede do sistema", "Nenhum disco físico reportado"). Daí o corte mais
  rendoso do Desempenho ter sido justamente os rótulos que só existem para preencher slot vazio
  — com dado real eles dão lugar a temperatura/modelo/motivo. Números de densidade de uma tela
  com estado vazio não são comparáveis com os de uma tela que carrega lista de verdade.
