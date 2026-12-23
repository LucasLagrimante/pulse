- **2026-12-23 · Repouso na bandeja em v1.16.1: 1,7% de um núcleo aos 62 min (era 89,9% aos 9 min); WorkingSet fica em ~197 MB.**
  Três amostras de repouso na série (`docs/evolution/memory-baseline.jsonl`) logo após o auto-update
  1.16.0 → 1.16.1 (09:19 BRT), app só na bandeja em todas (apenas `PulseTopBarClass` visível,
  `Shell_TrayWnd` oculta, mesmos PIDs 3492/11648/26332/26852):
  - ~7 min: 11,3% de um núcleo, WS 285,0 MB, privada 351,6 MB (13 processos). A mesma janela de
    uptime na v1.16.0 dava 89,9% aos ~8 min e 86,7% aos ~29 min.
  - ~10 min: 1,7% de um núcleo, WS 286,3 MB.
  - ~62 min (aceite da issue #136): 1,7% de um núcleo, WS 196,8 MB, privada 383,6 MB, 13 processos.
  - **Leitura:** o critério de CPU (≤ 2% de um núcleo) fecha; o de WorkingSet (< 80 MB) não fecha e
    não é sobra de timer — são 13 processos, 9 deles WebView2, que não cabem em 80 MB. O piso de WS
    é estrutural; a meta é decisão do Lucas (issue #136 com `blocked:decision`).
  - **Método:** `node scripts/mem-baseline.mjs --seconds 30 --label idle --note "…" --append`, com o
    estado das janelas por `EnumWindows` por PID antes de cada amostra. O CPU de repouso depende dos
    minutos desde o arranque, então a amostra de 7 min não é comparável com a de 62 min.
