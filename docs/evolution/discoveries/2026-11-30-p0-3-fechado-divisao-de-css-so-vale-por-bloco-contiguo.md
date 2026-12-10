- **2026-11-30 · P0-3 fechado — divisão de CSS só vale por bloco contíguo.** Os dois arquivos
  gigantes já estavam agrupados por domínio em blocos, mas intercalados: um analisador por
  seletor contou 115 trocas de domínio em `App.css` e 74 em `identity.css`. Reagrupar por seletor
  exigiria reordenar a cascata; dividir em fronteiras contíguas mantém o resultado idêntico. O
  aceite barato é comparar o SHA do CSS empacotado, não screenshot: o `vite` inlina os `@import`
  na ordem declarada, então qualquer inversão aparece no hash.
