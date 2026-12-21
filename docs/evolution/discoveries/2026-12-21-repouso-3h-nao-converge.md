- **2026-12-21 · CPU de repouso continua em ~64% de um núcleo 3h20 após o arranque.**
  Segunda amostra no **mesmo boot** da amostra das ~10 min (v1.13.8 iniciada às 09:40, coleta às
  13:05 BRT, sem auto-update nem relançamento no intervalo): 11 processos (4 raízes + 7
  descendentes, sem `pulse-assistant-host`), WorkingSet 340,3 MB (339,4–341,6), privada 507,2 MB,
  CPU **2,67% de 24 núcleos (64,2% de um núcleo)**. A única variável que mudou foi o tempo desde o
  arranque, e a atribuição caiu nos mesmos PIDs da amostra anterior.
  - **A queda desacelera e não converge para zero.** No mesmo boot: 181,6–190,2% de um núcleo aos
    7–8 min, 90,1% aos ~10 min, 64,2% aos 3h20 — 19x mais tempo tirou 26 pontos percentuais. O
    resíduo não é cauda de arranque: o piso de repouso com as webviews ocultas está em dois terços
    de um núcleo.
  - **Mesmos processos, taxa menor.** `gpu-process` (pid 26192) de 26,67 s para 11,52 s em 30 s;
    renderers (26420, 25816) de 14,22/12,51 s para 3,97/3,69 s; `pulse-windows` principal em
    0,36 s. WebView2 segue com ~98% da CPU.
  - **WorkingSet devolve 42 MB** (382,6 → 340,3 MB) com a privada plana (507,3 → 507,2 MB): é o
    trim do WebView2 devolvendo páginas do conjunto de trabalho sem soltar commit.
  - **Ressalva:** a sessão pode ter estado em uso pelo usuário durante a coleta (não confirmado) —
    se estava, o número é ainda mais conservador. Medir a coluna por módulo continua exigindo UI
    dirigida, fora do alcance do ciclo.
