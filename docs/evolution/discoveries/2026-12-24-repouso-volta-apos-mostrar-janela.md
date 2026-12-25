- **2026-12-24 · Repouso oculto em v1.16.2 volta a ~17% de um núcleo depois de a janela ter sido mostrada.**
  Primeira amostra de repouso da v1.16.2 e a primeira da série feita **depois de a janela ter sido
  mostrada**: o app subiu às 12:59:57 BRT (sessão de front 12:59:59), a janela foi usada até ~13:08 e
  escondida na bandeja; às ~2h06 (`node scripts/mem-baseline.mjs --seconds 30 --label idle --append`),
  com apenas `PulseTopBarClass` (3440x32) visível e `Shell_TrayWnd` oculta, a família estava com
  14 processos (4 `pulse-windows` + `pulse-assistant-host` + 9 `msedgewebview2`): WorkingSet
  325,6 MB (269,7–356,6), privada 1.684,9 MB (1.626,6–1.722,1), **CPU 16,7% de um núcleo**
  (0,70% de 24) — 9,8x os 1,7% de um núcleo da v1.16.1 aos ~10 e ~62 min. Repetição 5 min depois:
  16,1% (bancada) e 19,7% na atribuição por PID.
  - Atribuição (30 s, mesmos PIDs): `gpu-process` 11,5% de um núcleo (WS 186,8 MB, privada 221,6 MB),
    um renderer 6,6% (privada 267,9 MB), `pulse-windows` 1,5%, `pulse-assistant-host` 0%. ~98% do gasto
    segue no WebView2 — o mesmo piso de ~13–18% de um núcleo da v1.16.0.
  - O front **não** está consultando o backend: no `logs/debug-<data>.jsonl` não há nenhuma operação
    de front desde 13:09; só `peripheral_battery` a cada ~17 s e `github_activity` a cada ~5 min,
    ambos `rust-backend`. Ou seja, não é timer de tela: o `TrySuspend` da janela oculta não segurou.
  - **Três variáveis mudaram juntas** — release 1.16.2 (ganchos `Focused(true)`/`Resized` que
    retomam o WebView2, do #141), host de voz carregado (13:01:24) e o ciclo mostrar→esconder —,
    então a amostra não isola a causa. O que ela derruba é a leitura de que o critério de CPU (≤2%
    de um núcleo) da issue #136 está fechado: ele só foi medido no estado "relançado pelo update e
    nunca mostrado", que não é o estado de uso.
  - **Regra que fica:** repouso só se compara no mesmo estado **e** no mesmo ciclo de vida da janela.
    Amostra "na bandeja" logo após o update (nunca mostrada) não vale como aceite de repouso; o
    estado do usuário é abrir, usar e fechar para a bandeja.
  - **Método:** `EnumWindows` por PID (classe + `IsWindowVisible` + retângulo) antes de cada amostra,
    atribuição por PID por delta de `TotalProcessorTime` em 30 s, e o log de debug do app para saber
    se o front está falando com o backend.
