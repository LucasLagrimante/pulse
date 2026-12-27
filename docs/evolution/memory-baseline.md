# Memória e CPU do app instalado (P2-1)

Baseline de consumo do Pulse com o app instalado: repouso e cada módulo aberto.
O alvo é a **família** de processos do app — `pulse-windows`, seus ajudantes
(`pulse-assistant-host`) e o WebView2 descendente (dono de boa parte da
memória). Medir só o executável principal subestima o consumo em ~4x neste app;
medir todo descendente, por outro lado, inclui os aplicativos que o usuário abre
pelo launcher (ver 2026-12-17).

## Método

`scripts/mem-baseline.mjs` amostra a família a cada 3,5 s e resume a janela. A
família é montada pelo parent chain (`Get-CimInstance Win32_Process` →
`ParentProcessId`), a partir dos processos cujo nome é o executável: raízes +
BFS dos descendentes que são da família (`familyNames`: executável,
`pulse-assistant-host.exe`, `msedgewebview2.exe`), a mesma ideia do
`trim_working_set_tree` do backend. Só lê contadores do sistema (`Get-Process`):
não abre janela, não altera configuração e não conversa com o app. Roda no
Windows e no WSL (usa o `powershell.exe` de `/mnt/c`).

```bash
node scripts/mem-baseline.mjs --seconds 30 --label idle
node scripts/mem-baseline.mjs --seconds 15 --label desempenho --append
node scripts/mem-baseline.mjs --seconds 15 --label seguranca --json
```

Saída do resumo:

```
Memória/CPU · pulse-windows · idle · 28,9 s (9 amostras, 13 processos: 4 raiz + 9 descendentes, 24 núcleos)
WorkingSet  mín 763,5  méd 765,3  máx 767,5 MB
Privada     mín 541,9  méd 545,5  máx 550,0 MB
CPU         0,63% de todos os núcleos (15,0% de um núcleo) em 28,9 s
```

- **WorkingSet** somado da árvore: o que o Gerenciador de Tarefas mostra como
  "Memória" quando se somam todos os processos do Pulse.
- **Memória privada** somada: o que cresce com página/aba aberta (o WorkingSet
  inclui páginas compartilhadas do runtime).
- **CPU**: delta de `TotalProcessorTime` na janela, normalizado pelos núcleos
  lógicos. Reportar "% de todos os núcleos" e "% de um núcleo" evita a confusão
  clássica — 1% do total em 24 núcleos é 24% de um núcleo. Se a árvore reiniciar
  no meio da janela o delta fica negativo e o script publica CPU nula com
  `restarted: true`, em vez de um percentual falso.

`--append` grava uma linha em `docs/evolution/memory-baseline.jsonl`; `--json`
devolve o mesmo objeto para colar em planilha.

### Regras de medição

- **Uma** instância do app aberta; o script recusa sessão elevada (a elevação
  muda o custo de I/O e de acesso ao registro).
- **Intervalo mínimo de 3500 ms** (default). O §3.3 do `AGENTS.md` proíbe
  varreduras de processos abaixo do TTL do cache; a bancada externa segue a
  mesma regra para não competir com o coletor in-app nem inflar a própria
  leitura.
- Repouso: janela parada, nenhum módulo recém-aberto, 30 s de janela. Se o app
  acabou de arrancar, espere o splash e a primeira varredura terminarem.
- Módulo: abra o módulo, espere a coleta dele terminar (spinner/skeleton some) e
  meça 15 s. Compare com o repouso da mesma sessão, não com o de outro dia.
- **Estado da janela entra no `note`:** `EnumWindows` por PID (classe, `IsWindowVisible`,
  retângulo) separa "só a barra superior visível" de "janela principal aberta". Não existe piso
  único de repouso: na mesma máquina, oculto deu 64,2% de um núcleo (v1.13.8) e visível deu 11,0%
  (v1.14.0). Só compare amostras do mesmo estado.
- Sem app aberto o script sai com código 2 em vez de inventar número.

## Baseline de repouso

Medido em 2026-12-08, **13 processos** (4 `pulse-windows` + 9 `msedgewebview2`
descendentes), 24 núcleos lógicos, janela de 28,9 s (9 amostras a cada 3,5 s),
sem elevação:

| métrica | valor |
| --- | --- |
| WorkingSet (soma) | 765,3 MB (763,5–767,5) |
| memória privada (soma) | 545,5 MB (541,9–550,0) |
| CPU | 0,63% de todos os núcleos · 15,0% de um núcleo |

Leitura: a árvore real é **heavy** pela régua do `self_memory.rs`
(`MEMORY_BUDGET_MODERATE_MB` = 260 MB) — o número antigo de 198,4 MB media só o
executável e classificava o app como moderado. O WorkingSet fica estável na
janela (4 MB de oscilação em 9 amostras) e a memória privada está concentrada
nos processos do WebView2: o custo é do runtime de renderização, não do backend
Rust. O 15% de um núcleo é a animação/telemetria periódica do Shell.

Caveat: a medição foi feita com a instância do usuário aberta (janela parada). É
o estado real do app, mas não um arranque limpo — para comparar entre versões,
meça sempre nas mesmas condições.

### Amostra 2026-12-12 (v1.11.6, host de voz carregado)

Mesma bancada (13 processos, 3 raízes + 10 descendentes, 29,3 s): WorkingSet
**496,5 MB** (494,1–498,1), privada **3.540,3 MB** (3.528,0–3.550,1), CPU
**1,67% de 24 núcleos** (40,0% de um núcleo). O WorkingSet caiu 269 MB e a
privada subiu 6,5x contra a amostra anterior — não é regressão do backend: é o
`pulse-assistant-host.exe`, que não estava na árvore em 2026-12-08.

Atribuição por processo (privada / WorkingSet / CPU na janela de 30 s):

| processo | pid | privada | WorkingSet | CPU |
| --- | --- | --- | --- | --- |
| `pulse-assistant-host` | 41504 | 2.828,3 MB | 24,8 MB | 0,03 s |
| `msedgewebview2` (renderer) | 30040 | 272,5 MB | 49,1 MB | 8,56 s |
| `msedgewebview2` (renderer) | 30224 | 145,9 MB | 132,2 MB | 2,67 s |
| `pulse-windows` (principal) | 29792 | 69,2 MB | 46,8 MB | 0,23 s |
| outros 9 (browser/GPU/utility + 2 filhos) | — | 224 MB | 243 MB | 0,8 s |

Leitura:

- **O commit do host é modelo, não vazamento.** `assistant/models` tem 4,4 GB
  (`parakeet-ultra-fp32` 2,4 GB, `whisper-turbo` 990 MB, `kokoro-int8` 182 MB,
  …) e o processo carrega o ASR. WorkingSet de 24,8 MB com 2.828 MB privados é
  o estado **depois** do `Command::Unload`: `trim_working_set()` devolve páginas
  do conjunto de trabalho, mas o commit continua retido pelo alocador do ONNX
  Runtime — a retenção de arena está documentada no próprio `main.rs`.
- **A CPU do repouso não vem do backend.** O processo principal gasta 0,23 s em
  30 s; 11,2 s dos 12,3 s da árvore estão em dois renderers do WebView2. É a
  mesma conclusão da amostra anterior, agora com atribuição por processo.
- **Baseline só é comparável com o mesmo conjunto de processos.** Duas amostras
  com WorkingSet/privada em direções opostas não são regressão se uma tem o host
  de voz carregado e a outra não. Registre no `note` do `--append` (host
  presente, modelo carregado, app em uso) — sem isso o número vira susto.
- O resumo agrega a árvore e esconde quem pesa; para atribuir, repita o snapshot
  por PID (`Get-Process -Id`) e tire o delta de `TotalProcessorTime` — mesma
  janela de 30 s, mesmo intervalo mínimo de 3,5 s.

### Amostra 2026-12-17 (v1.12.4, host de voz carregado) — a árvore crua media o usuário

A primeira tentativa com a mesma bancada devolveu **68 processos, 8.231 MB
privados e 3,55% de CPU** (85% de um núcleo). Não era o Pulse: o app é pai dos
aplicativos que o usuário abre pelo launcher/dock, e a subárvore deles entrou na
soma — 18 processos de VS Code (2.627 MB privados), 4 do Hermes (629 MB), mais
`wsl`/`pwsh`/`python`. `pulse-windows` (4 processos) somava 156 MB privados e
724 MB eram do WebView2.

A sondagem por PID mostrou parentesco real (não reciclagem de PID): `Code.exe`
tem `ParentProcessId` do `pulse-windows` principal e `CreationDate` 8 min depois
do arranque do app. Ou seja, "toda a árvore" transformava "quais apps o usuário
abriu hoje" em baseline de memória.

**Correção:** a caminhada (BFS do parent chain) só desce por processos da
família — executável, `pulse-assistant-host.exe` e `msedgewebview2.exe`
(`familyNames` em `scripts/lib/mem-baseline-summary.mjs`, com teste que recusa
`code.exe`/`hermes.exe`/`pwsh`). Nó fora da família não é enfileirado, então a
subárvore dele nunca é visitada.

Amostra corrigida (15 processos: 4 raiz + 11 descendentes, 29,9 s):

| métrica | valor |
| --- | --- |
| WorkingSet (soma) | 511,6 MB (508,0–518,0) |
| memória privada (soma) | 4.827,1 MB (4.822,9–4.835,6) |
| CPU | 1,70% de 24 núcleos · 40,8% de um núcleo |

| processo | pid | privada | WorkingSet | CPU na janela |
| --- | --- | --- | --- | --- |
| `pulse-assistant-host` | 24972 | 3.944,1 MB | 35,8 MB | 0,00 s |
| `msedgewebview2` (renderer) | 9052 | 255,4 MB | 35,5 MB | 2,61 s |
| `msedgewebview2` (renderer) | 19556 | 185,1 MB | 107,2 MB | 3,42 s |
| `pulse-windows` (principal) | 26084 | 149,3 MB | 117,9 MB | 8,36 s |
| demais 11 (WebView2 browser/GPU + 3 filhos) | — | 293 MB | 214 MB | 0,05 s |

Leitura:

- **WorkingSet estável entre versões.** 496,5 MB (v1.11.6) → 511,6 MB (v1.12.4)
  com o mesmo conjunto de processos (host de voz carregado), variação de 3%.
- **A privada subiu 1,29 GB pelo host de voz**, não pelo backend: 3.944 MB do
  `pulse-assistant-host` (2.828 MB na amostra anterior — modelo diferente
  carregado) contra 156 MB do executável principal e 724 MB do WebView2.
- **A CPU veio do processo principal, não dos renderers** (8,36 s de 14,44 s),
  ao contrário de 2026-12-12 (0,23 s do principal, renderers dominando). A
  coleta foi com o app **em uso** durante a janela; não vale como repouso puro,
  só como estado real — o `note` da linha registra isso.
- **Comparar exige o mesmo conjunto de processos**: a família agora é fixa
  (executável + host + WebView2), então o que muda entre amostras é o estado do
  app, não os aplicativos abertos pelo usuário.

### Amostra 2026-12-20 (v1.13.7, minimizado para a bandeja após auto-update)

A versão 1.13.7 subiu por auto-update (1.13.6 → 1.13.7) e deixou o app
**minimizado para a bandeja** (`--updated-relaunch --minimized-to-tray`): é o
estado em que a maioria das instalações fica depois de uma atualização. Mesma
bancada (14 processos: 4 raízes + 10 descendentes, 29,2 s):

| métrica | valor |
| --- | --- |
| WorkingSet (soma) | 400,1 MB (350,6–450,4) |
| memória privada (soma) | 1.815,4 MB (1.765,7–1.862,5) |
| CPU | 1,82% de 24 núcleos · 43,7% de um núcleo |

Atribuição por processo (privada / WorkingSet / CPU na janela de 30 s):

| processo | pid | privada | WorkingSet | CPU na janela |
| --- | --- | --- | --- | --- |
| `pulse-assistant-host` | 33120 | 1.237,5 MB | 6,4 MB | 0,03 s |
| `msedgewebview2` (renderer) | 17008 | 168,5 MB | 170,2 MB | 4,06 s |
| `msedgewebview2` (gpu-process) | 24280 | 159,3 MB | 38,0 MB | 6,76 s |
| `pulse-windows` (principal) | 24344 | 66,2 MB | 52,9 MB | 0,82 s |
| `msedgewebview2` (3 renderers + browser + 2 utility + crashpad) | — | 134,3 MB | 92,3 MB | 0,00 s |
| `pulse-windows` (3 filhos: hooks + watchdog) | — | 7,5 MB | 51,6 MB | 0,00 s |

Leitura:

- **O gpu-process do WebView2 lidera a CPU de repouso** (6,76 s de 11,67 s; o
  renderer da janela soma 4,06 s) — 93% da CPU da árvore em dois processos do
  WebView2, com o processo principal em 0,82 s. Confirma a atribuição da
  amostra de 2026-12-12, agora com o compositor separado do renderer.
- **O host encolheu 2,7 GB** em relação a 2026-12-17 (1.237 MB privados contra
  3.944 MB), mantendo o padrão WorkingSet baixo (6,4 MB) + arena do ONNX
  retida: é outro modelo ASR carregado, não um vazamento a menos (não
  confirmado qual).
- **O WorkingSet oscila ~100 MB dentro da mesma janela** (350,6–450,4), ao
  contrário das amostras anteriores (faixa de 4–10 MB). É o trim do conjunto de
  trabalho do WebView2 com a janela minimizada; a média continua comparável,
  o mínimo não.
- **CPU de repouso segue em 40% de um núcleo** com o app minimizado, como nas
  amostras 12-12 (40,0%) e 12-17 (40,8%): a animação do Shell continua rodando
  escondida.

### Amostra 2026-12-21 (v1.13.8, ~10 min após o relançamento do auto-update)

A v1.13.8 subiu por auto-update (1.13.7 → 1.13.8) e relançou o app com
`--minimized-to-tray` ~10 min antes da coleta, numa máquina recém-ligada
(uptime 39 min). Mesma bancada (11 processos: 4 raízes + 7 descendentes, 29,3 s,
sem `pulse-assistant-host`):

| métrica | valor |
| --- | --- |
| WorkingSet (soma) | 382,6 MB (378,5–387,4) |
| memória privada (soma) | 507,3 MB (505,9–508,3) |
| CPU | 3,75% de 24 núcleos · 90,1% de um núcleo |

Atribuição por processo na janela de pico (30 s, aos 7–8 min após o arranque):

| processo | pid | privada | WorkingSet | CPU na janela |
| --- | --- | --- | --- | --- |
| `msedgewebview2` (gpu-process) | 26192 | 141,6 MB | 41,1 MB | 26,67 s |
| `msedgewebview2` (renderer) | 26420 | 136,3 MB | 90,8 MB | 14,22 s |
| `msedgewebview2` (renderer) | 25816 | 112,9 MB | 59,8 MB | 12,51 s |
| `pulse-windows` (principal) | 25940 | 50,4 MB | 90,6 MB | 1,05 s |
| outros 7 (browser, 2 utility, crashpad + 3 filhos) | — | 65 MB | 63 MB | 0,00 s |

Leitura:

- **A CPU de repouso cai com o tempo desde o arranque.** Aos 7–8 min o total da
  árvore era 181,6–190,2% de um núcleo; aos ~10 min, 90,1%, e uma sonda de 15 s
  logo depois 93,4%. O `gpu-process` foi 26,67 s de 30 s no pico contra 8,1 s de
  15 s depois — mesmo processo, taxa diferente. Registre no `note` quantos
  minutos o app tem desde o arranque: sem isso a série compara arranque com
  repouso.
- **O consumo é do render do WebView2, não do backend**: no pico, `gpu-process` e
  dois renderers somam ~98% dos 54,5 s da árvore, contra 1,05 s do `pulse-windows`
  principal; o log de depuração só traz `peripheral_battery` (~15 s).
- **O que está visível não é o que pesa**: só a `PulseTopBarClass` (3440×32,
  nativa em Direct2D) está visível; `Pulse` (1216×819), a Dock
  (`PulseMacDockLayeredClass`) e o flyout (420×740) estão ocultos — os renderers
  que gastam CPU são das webviews escondidas.
- **WorkingSet e privada voltaram à faixa da v1.13.7** (382,6 contra 400,1 MB;
  507,3 contra 1.815,4 MB) porque o host de voz ainda não tinha subido 10 min
  depois do relançamento.
- **Confundidor**: máquina com 39 min de uptime e app relançado 10 min antes. Uma
  amostra não separa custo da v1.13.8 de custo dos primeiros minutos pós-arranque
  (a v1.13.7 de 2026-12-20, também pós-auto-update, deu 43,7%).

### Amostra 2026-12-21 (v1.13.8, 3h20 após o arranque — mesmo boot da amostra anterior)

Repetição **no mesmo boot** da amostra das ~10 min: 3h20 depois do arranque (app
iniciado às 09:40, coleta às 13:05 BRT), sem auto-update nem relançamento no
intervalo — a única variável que mudou foi o tempo desde o arranque. Mesma
bancada (11 processos: 4 raízes + 7 descendentes, 29,0 s, sem host de voz):

| métrica | valor |
| --- | --- |
| WorkingSet (soma) | 340,3 MB (339,4–341,6) |
| memória privada (soma) | 507,2 MB (506,1–508,9) |
| CPU | 2,67% de 24 núcleos · 64,2% de um núcleo |

Atribuição por processo (30 s, 3h20 após o arranque, **os mesmos PIDs** da
amostra das ~10 min):

| processo | pid | privada | WorkingSet | CPU na janela |
| --- | --- | --- | --- | --- |
| `msedgewebview2` (gpu-process) | 26192 | 140,7 MB | 37,6 MB | 11,52 s |
| `msedgewebview2` (renderer) | 26420 | 136,9 MB | 83,1 MB | 3,97 s |
| `msedgewebview2` (renderer) | 25816 | 113,2 MB | 50,2 MB | 3,69 s |
| `pulse-windows` (principal) | 25940 | 50,7 MB | 44,3 MB | 0,36 s |
| outros 7 (browser, 2 utility, crashpad + 3 filhos) | — | 62 MB | 60 MB | 0,00 s |

Leitura:

- **A queda desacelera e não converge para zero.** No mesmo boot: 181,6–190,2% de
  um núcleo aos 7–8 min, 90,1% aos ~10 min e **64,2%** aos 3h20. De 10 min para
  3h20 (19x mais tempo) caíram 26 pontos percentuais; o resíduo é persistente,
  não cauda de arranque. O piso de repouso desta build com as webviews ocultas
  fica nesta ordem de grandeza — dois terços de um núcleo.
- **Mesmos processos, taxa menor:** o `gpu-process` (pid 26192) caiu de 26,67 s
  para 11,52 s em 30 s, e os renderers (26420, 25816) de 14,22/12,51 s para
  3,97/3,69 s. A atribuição segue em ~98% WebView2 contra 1,2% do executável.
- **WorkingSet devolveu ~42 MB** (382,6 → 340,3 MB) com a privada plana
  (507,3 → 507,2 MB): o trim do WebView2 devolve páginas do conjunto de trabalho
  sem devolver commit.
- **Sem confundidor de relançamento**: mesma instância, mesmo boot, nenhum
  auto-update no intervalo. A sessão pode ter estado em uso pelo usuário (não
  confirmado), e mesmo assim a taxa caiu — o número é do app, não do boot.

### Amostra 2026-12-22 (v1.16.0 — boot das 09:26 e relançamento das 12:16)

Quatro amostras no mesmo dia, com um relançamento no meio: o app subiu com o
boot da máquina às 09:26:30, foi relançado às 12:16:13 (processos novos,
`shell-recovery.json` regravado; sem auto-update — `lastUpdatedAt` do
`auto-update.json` é 09:26) e a última amostra é aos ~4h47 do boot novo. Mesmo
estado de tela nas quatro (só `PulseTopBarClass` 3440×32 visível, `Shell_TrayWnd`
do explorer oculta, main/flyout/dock/tray ocultos).

| coleta (BRT) | desde o arranque | processos | WorkingSet méd | privada méd | CPU (% 1 núcleo) |
| --- | --- | --- | --- | --- | --- |
| 09:35 | ~8 min | 12 | 252,4 MB | 532,7 MB | 89,9% |
| 09:56 | ~29 min | 12 | 305,3 MB | 540,9 MB | 86,7% |
| 12:03 | ~156 min | 12 | 416,5 MB | 531,7 MB | 18,1% |
| 17:03 | 4h47 (boot 12:16) | 13 | 221,5 MB | 625,4 MB | 13,3% |

Atribuição da amostra das 17:03 (30 s, 13 processos: 4 `pulse-windows` + 9
`msedgewebview2`):

| processo | pid | privada | WorkingSet | CPU na janela |
| --- | --- | --- | --- | --- |
| `msedgewebview2` (gpu-process) | 34120 | 277,8 MB | 34,3 MB | 1,81 s |
| `msedgewebview2` (renderer) | 32388 | 87,4 MB | 81,3 MB | 2,27 s |
| `msedgewebview2` (browser/embedded) | 12608 | 43,1 MB | 31,0 MB | 0,02 s |
| `pulse-windows` (principal) | 14572 | 68,4 MB | 44,1 MB | 0,58 s |
| `msedgewebview2` (renderers pequenos) | 23028 / 27532 / 31544 | 48,7 / 41,9 / 29,1 MB | 5,7 / 5,6 / 5,2 MB | 0,00 s |
| outros 5 (utility storage/network, crashpad, 3 auxiliares) | — | ~35 MB | ~15 MB | ≤0,03 s |

Leitura:

- **O piso das webviews ocultas na v1.16.0 é ~13–18% de um núcleo**: 89,9% aos
  8 min, 86,7% aos 29 min, 18,1% aos 156 min e 13,3% aos 4h47. A queda concentra
  entre a meia hora e as 2h30 e depois desacelera.
- **Privada ≠ WorkingSet**: 625,4 MB contra 221,5 MB (2,8x). O commit está no
  `gpu-process` (277,8 MB privados, 34,3 MB de WS); WorkingSet baixo não é app
  leve.
- **Relançamento no meio da série**: os processos das 12:16 têm PIDs novos; a
  última amostra pertence a outro boot. Sem citar o relançamento no `note`, as
  duas parecem 5h37 do mesmo boot quando a segunda é 4h47 de outro.

### Amostra 2026-12-27 (v1.16.7 — bandeja pós-arranque, janela nunca exibida)

Boot em bandeja depois do auto-update 1.16.5 → 1.16.7 (07:39 BRT), com
`webview_memory::hidden` + `suspend` ok em `main` e `tray-flyout`. A janela
principal não foi exibida nenhuma vez desde o arranque, então o número é o piso
do estado oculto, não o repouso pós-uso.

| coleta (BRT) | desde o arranque | processos | WorkingSet méd | privada méd | CPU (% 1 núcleo) |
| --- | --- | --- | --- | --- | --- |
| 08:05 | ~26 min | 12 | 160,7 MB | 267,4 MB | 0,9% |

Leitura:

- **Dentro da meta revisada da issue #136** (WS ≤ 250 MB, privada ≤ 450–500 MB):
  160,7 MB e 267,4 MB, os menores valores da série na bandeja (196,8 / 383,6 MB
  na v1.16.1, 325,6 / 1.684,9 MB na v1.16.2 pós-`show()`).
- **Não responde o critério pós-`show()`**: o log de debug de hoje não tem
  `main_window_show` nem `system_overview`, ou seja, a janela não foi aberta
  desde o boot. O aceite (≤ 2% de um núcleo após abrir → usar → ocultar, 1h+ de
  repouso) segue aguardando esse ciclo numa versão com rotação de log (1.16.6+).

## Por módulo

Pendente. O ciclo de cron não dirige a UI do app instalado (abrir a janela
substitui a barra de tarefas do Windows, por causa do `customDock`), então esta
tabela é preenchida em sessão manual: uma linha por módulo, mesmo `--process`,
mesmo dia.

| label | WorkingSet méd | privada méd | CPU % 1 núcleo | Δ vs repouso |
| --- | --- | --- | --- | --- |
| _a preencher_ | | | | |

## O que este método não cobre

- **Janelas `launcher` e `tray-flyout`**: medir exige abrir a janela, o que no
  ciclo de cron colide com o Shell do usuário. O custo delas aparece de forma
  indireta no WorkingSet do repouso (o flyout é criado sob demanda e fica
  suspenso).
- **Memória de GPU / compositor**: `Get-Process` não separa o processo de GPU do
  WebView2; para isso seria preciso `Get-Counter` dos contadores de memória de
  vídeo, que variam com o driver.
- **Picos de varredura** (disco, processos, registro): com o piso de 3,5 s a série
  mede tendência e repouso, não o pico. Pico pede contador de performance
  (`Get-Counter`), não amostragem de processos.
