- **2026-12-12 · 3,5 GB "privados" no repouso são modelo de voz, não vazamento.**
  A série de memória do app saltou de 545 MB para 3.540 MB de memória privada entre duas amostras
  do mesmo script (`scripts/mem-baseline.mjs`), com WorkingSet **caindo** 269 MB. A diferença não é
  regressão: a amostra de 2026-12-08 não tinha o `pulse-assistant-host.exe` na árvore de processos.
  Atribuição por PID na mesma janela de 30 s: o host segura 2.828 MB privados com 24,8 MB de
  WorkingSet e 0,03 s de CPU; `assistant/models` no disco tem 4,4 GB (`parakeet-ultra-fp32` 2,4 GB,
  `whisper-turbo` 990 MB) e o processo carrega o ASR.
  - **WorkingSet baixo + privada alta é o estado pós-`Unload`.** O `Command::Unload` do host solta
    ASR/embeddings, chama `trim_working_set()` (`SetProcessWorkingSetSize`) e zera buffers — mas o
    alocador do ONNX Runtime mantém as arenas **commitadas**; o trim só devolve páginas do conjunto de
    trabalho. Quem lê a coluna "memória privada" do Gerenciador de Tarefas vê 2,8 GB de um app que
    deveria estar descarregado.
  - **A CPU do repouso é renderer, não backend.** Dos 12,3 s gastos pela árvore em 30 s, 11,2 s estão
    em dois processos `msedgewebview2`; o `pulse-windows` principal gastou 0,23 s. Atribuir CPU ao
    backend a partir do total agregado erra por ~20x.
  - **Regra que fica para a série:** baseline com e sem host de voz carregado não é comparável, e o
    resumo agregado esconde qual processo pesa. O `note` do `--append` tem de registrar host
    presente/modelo carregado/app em uso; a atribuição sai de um segundo snapshot por `Get-Process
    -Id` com delta de `TotalProcessorTime` na mesma janela.
  - **Consequência de produto (decisão do Lucas, não do ciclo):** com voz habilitada, o repouso
    custa ~2,8 GB de commit. Reduzir exige ou desligar a arena da sessão ONNX por modelo, ou mover
    a inferência para um processo curto que morre ao terminar — as duas mudam latência de abertura
    do microfone, então não se aplica sem o dono decidir.
