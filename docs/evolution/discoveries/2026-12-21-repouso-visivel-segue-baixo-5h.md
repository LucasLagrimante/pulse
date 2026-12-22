- **2026-12-21 · Repouso com a janela principal visível segue em ~8–11% de um núcleo às 5h; WorkingSet cai a 196 MB.**
  Mesmo boot da amostra das 17:04 (auto-update 1.13.8 → 1.14.0 às 15:43 BRT, `--updated-relaunch`;
  1.14.1 lançada às 20:25 ainda não aplicada), amostra de 30 s às 21:00 BRT (~5h20): **12
  processos** (4 `pulse-windows` + 8 `msedgewebview2`, sem `pulse-assistant-host`), WorkingSet
  **195,8 MB** (195,0–196,7), privada 465,4 MB (464,3–466,4), CPU **0,33% de 24 núcleos (7,8% de um
  núcleo)**.
  - **Com a janela principal visível o CPU não decai como no estado oculto.** A amostra de 80 min
    do mesmo boot deu 11,0% de um núcleo; a de 5h20 deu 7,8%. O estado oculto da 1.13.8 caiu de
    90,1% para 64,2% no mesmo intervalo — o "piso de dois terços de núcleo" continua sendo do
    estado oculto, não do app em uso.
  - **O estado não foi idêntico ao das 17:04.** `EnumWindows` por PID mostrou a janela principal
    (`Tauri Window` 1851×1198) visível, como antes, mas agora `PulseTopBarClass` e `Shell_TrayWnd`
    também estavam **ocultas** (antes a barra superior estava visível). Sem `EnumWindows` no
    momento da coleta a série compararia estados diferentes achando que comparou tempos.
  - **WorkingSet caiu 37% (310,4 → 195,8 MB) com a privada plana (477,9 → 465,4 MB).** É devolução
    de páginas compartilhadas, não memória privada liberada; a barra superior oculta também tira
    uma superfície renderizada. Não ler a queda como correção de vazamento.
  - **CPU acumulado confirma taxa baixa desde o arranque:** o processo principal somou 291,4 s em
    319 min (≈1,5% de um núcleo em média na vida do processo), compatível com a janela de 30 s.
  - **Regra:** registrar no `note` o `EnumWindows` do momento (janela principal, barra superior e
    taskbar, além de dock/flyout/tray), o tempo desde o arranque e a versão — é isso que separa
    "regressão de CPU" de "estado de tela diferente".
