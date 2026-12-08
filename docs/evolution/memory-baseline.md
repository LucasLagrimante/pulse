# Memória e CPU do app instalado (P2-1)

Baseline de consumo do Pulse com o app instalado: repouso e cada módulo aberto.
O alvo é o processo do app (`pulse-windows`) somado aos processos que ele cria —
o WebView2 é dono de boa parte da memória, então medir só o executável principal
subestima o consumo.

## Método

`scripts/mem-baseline.mjs` amostra os processos a cada segundo e resume a janela.
Só lê contadores do sistema (`Get-Process`): não abre janela, não altera
configuração e não conversa com o app. Roda no Windows e no WSL (usa o
`powershell.exe` de `/mnt/c`).

```bash
node scripts/mem-baseline.mjs --seconds 30 --label idle
node scripts/mem-baseline.mjs --seconds 15 --label desempenho --append
node scripts/mem-baseline.mjs --seconds 15 --label seguranca --json
```

Saída do resumo:

```
Memória/CPU · pulse-windows · idle · 30,5 s (31 amostras, 4 processos, 24 núcleos)
WorkingSet  mín 198,4  méd 198,4  máx 198,4 MB
Privada     mín 67,8  méd 67,8  máx 67,8 MB
CPU         0,05% de todos os núcleos (1,1% de um núcleo) em 30,5 s
```

- **WorkingSet** somado: o que o Gerenciador de Tarefas mostra como "Memória".
- **Memória privada** somada: o que cresce com página/aba aberta (o WorkingSet
  inclui páginas compartilhadas do runtime).
- **CPU**: delta de `TotalProcessorTime` na janela, normalizado pelos núcleos
  lógicos. Reportar "% de todos os núcleos" e "% de um núcleo" evita a confusão
  clássica — 1% do total em 24 núcleos é 24% de um núcleo.

`--append` grava uma linha em `docs/evolution/memory-baseline.jsonl`; `--json`
devolve o mesmo objeto para colar em planilha.

### Regras de medição

- **Uma** instância do app aberta; o script recusa sessão elevada (a elevação
  muda o custo de I/O e de acesso ao registro).
- Repouso: janela parada, nenhum módulo recém-aberto, 30 s de janela. Se o app
  acabou de arrancar, espere o splash e a primeira varredura terminarem.
- Módulo: abra o módulo, espere a coleta dele terminar (spinner/skeleton some) e
  meça 15 s. Compare com o repouso da mesma sessão, não com o de outro dia.
- Sem app aberto o script sai com código 2 em vez de inventar número.

## Baseline de repouso

Medido em 2026-12-08, 4 processos (`pulse-windows` + WebView2), 24 núcleos
lógicos, janela de 30,5 s, sem elevação:

| métrica | valor |
| --- | --- |
| WorkingSet (soma) | 198,4 MB |
| memória privada (soma) | 67,8 MB |
| CPU | 0,05% de todos os núcleos · 1,1% de um núcleo |

Leitura: o repouso é barato e estável — o WorkingSet não oscilou 0,1 MB em 31
amostras, e o 1,1% de um núcleo é a animação/telemetria periódica do Shell. A
memória privada concentrada no processo principal indica que o WebView2 ainda não
pagou o custo de páginas pesadas (o que só acontece ao abrir módulo com lista,
gráfico ou ícone base64).

Caveat: a medição foi feita com a instância do usuário aberta (janela parada). É
o estado real do app, mas não um arranque limpo — para comparar entre versões,
meça sempre nas mesmas condições.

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
- **Picos de varredura** (disco, processos, registro): a amostra de 1 s pega
  tendência, não o pico. Para pico, use `--interval 250`.
