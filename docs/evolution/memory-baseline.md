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
