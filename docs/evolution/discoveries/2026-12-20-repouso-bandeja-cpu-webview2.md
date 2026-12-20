- **2026-12-20 · Com o app minimizado na bandeja, a CPU de repouso é do WebView2 e o WorkingSet oscila 100 MB.**
  A amostra de 2026-12-20 pegou a v1.13.7 no estado que o auto-update deixa: relançada com
  `--minimized-to-tray`, sem módulo aberto. Atribuindo a árvore por PID na mesma janela de 30 s,
  11,67 s de CPU (1,82% de 24 núcleos, 43,7% de um núcleo) saíram quase inteiros de dois processos
  do WebView2 — `gpu-process` 6,76 s e o renderer da janela 4,06 s, 93% do total; o `pulse-windows`
  principal gastou 0,82 s e o host de voz 0,03 s.
  - **Mesmo minimizado o Shell consome ~40% de um núcleo:** as três amostras de repouso fecham em
    40,0% (v1.11.6), 40,8% (v1.12.4) e 43,7% (v1.13.7) de um núcleo. Não é backend Rust: o agregado
    por árvore esconde que o peso está no compositor/renderer do WebView2.
  - **WorkingSet com faixa de 100 MB:** 350,6–450,4 MB na mesma janela, contra 4–10 MB de faixa nas
    amostras anteriores. Com a janela minimizada o WebView2 devolve páginas do conjunto de trabalho
    no meio da coleta, então a média segue comparável entre versões mas o mínimo (e qualquer
    "pico") não é número de baseline.
  - **Privada do host depende do modelo carregado, não da versão:** 1.237,5 MB (v1.13.7) contra
    2.828 MB (v1.11.6) e 3.944 MB (v1.12.4), sempre com WorkingSet de 6–36 MB depois do `Unload` —
    arena do ONNX retida. Série só é comparável com o modelo anotado no `note`.
  - **Regra que fica:** baseline de repouso sempre com atribuição por PID antes de chamar de
    regressão — e `--minimized-to-tray` vai no `note`, porque muda a faixa do WorkingSet.
