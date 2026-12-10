- **2026-12-04 · P1-3: 85% do payload do overview são ícones.** `get_system_overview` devolve
  53.920 bytes para 25 processos, dos quais 45.658 são data URIs PNG dos ícones (1.826 bytes por
  processo, 32x32). Nenhum campo sobra para cortar: `path` alimenta o tooltip da tabela e os
  demais são lidos por alguma tela. O corte barato já foi feito (recorte por chamador). O próximo
  passo, se valer um ciclo próprio, é um canal de ícones por caminho cacheado no WebView: o
  overview ficaria perto de 8 KB por ciclo e os ícones só trafegariam quando um executável novo
  entrar no ranking. Exige hidratação assíncrona em ActivityProcessTable, TrayFlyout e
  ResourceProcessPanel, por isso não entrou junto.
