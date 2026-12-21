- **2026-12-21 · CPU de repouso depende do estado da janela: 11% de um núcleo na v1.14.0 com a janela principal visível.**
  O auto-update 1.13.8 → 1.14.0 relançou o app às 15:43 BRT (`--updated-relaunch`) e a amostra de
  30 s às 17:04 BRT (~80 min depois) mediu **12 processos** (4 `pulse-windows`: principal +
  `--win-key-hook`, `--hotkey-hook`, `--dock-watchdog`; 8 `msedgewebview2`, 3 renderers; sem
  `pulse-assistant-host`), WorkingSet 310,4 MB (309,2–311,5), privada 477,9 MB (456,0–495,3),
  CPU **0,46% de 24 núcleos (11,0% de um núcleo)** — 6x abaixo dos 64,2% de um núcleo medidos na
  v1.13.8 três horas antes.
  - **A variável que mudou não foi o tempo: foi o que está visível.** `EnumWindows` por PID no
    momento da coleta mostrou a janela principal (`Tauri Window` 1851×1198) **visível**, com
    `PulseTopBarClass` visível e dock, flyout, tray e launcher ocultos. As três amostras de
    1.13.8 (90,1% aos ~10 min e 64,2% aos 3h20) tinham só a barra superior nativa visível. Logo,
    o "piso de dois terços de um núcleo" da descoberta das 3h20 **não é piso universal**: é o
    repouso do estado oculto.
  - **Não foi queda lenta: a taxa foi baixa desde o arranque.** O CPU acumulado da família desde
    15:43 (443 s em 80 min ≈ 9,2% de um núcleo) é compatível com os 11,0% da janela de 30 s, ou
    seja, a v1.14.0 nunca passou pelos 180% de um núcleo vistos aos 7–8 min da 1.13.8.
  - **Versão ou estado — não dá para separar com uma amostra.** A 1.14.0 só **acrescentou** o
    alt-tab (`window_switcher`) e o arrasto de ícones da Dock (6,3 mil linhas novas, nenhuma
    remoção que explique economia de CPU); o candidato mais provável é a visibilidade das
    webviews, não o código novo. Medir a v1.14.0 no estado oculto (app relançado com
    `--minimized-to-tray` sem auto-update) fecha a questão.
  - **Duas árvores WebView2 de outros aplicativos** estavam abertas na máquina (raízes fora de
    `pulse-windows`); o filtro de família por parent chain as deixou de fora corretamente — sem
    ele o WorkingSet somaria centenas de MB de outro app.
  - **Regra para a série:** o `note` precisa registrar o estado da janela, não só a versão e o
    tempo desde o arranque; sem isso a série mistura estados e uma regressão de CPU com a janela
    aberta passa despercebida.
