- **2026-12-06 · P2-4: o cabeçalho do shell repete o nome da tela em todas as abas.**
  `ShellHeading.tsx` renderiza `eyebrow` ("DESEMPENHO / 03") e logo abaixo o `h2`
  ("Desempenho — recursos em uso"): em toda tela o nome aparece três vezes na mesma dobra
  (nav + eyebrow + título). Vale ~11 caracteres e 1 nó por tela, mas é chrome compartilhado —
  cortar no `ShellHeading` muda as dez abas de uma vez, então é item próprio, não fatia de tela.
