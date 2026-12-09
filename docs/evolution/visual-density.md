# Densidade visual por tela (P2-4)

A fila do P2-4 pede **uma tela por rodada**. Este arquivo é o registro de onde a
rodada parou, o critério usado e o que ainda é ruído conhecido.

## Método

`scripts/density-audit.mjs` mede o DOM de cada aba (não o screenshot), com o
fixture de IPC do repo — nenhuma coleta real acontece:

```bash
./node_modules/.bin/vite --port 5199 &
node scripts/density-audit.mjs --theme dark --w 1440 --h 900
node scripts/density-audit.mjs --area "Segurança" --theme light --w 1180 --h 780
```

Uma linha por aba com `textChars`, `textNodes`, `buttons`, `headings`, `sections`,
`badges`, `noiseClasses` (classes de hint/nota/meta/descrição), `duplicateTexts`
(texto repetido na mesma tela), `overflowX` e `crash`.

**Aceite de uma fatia de densidade:** os números caem sem perder estado nem ação
(nenhum controle some, nenhum dado deixa de ser mostrado), `overflowX` = 0 nos dois
temas e nas duas larguras. Screenshot é evidência, não critério.

## Panorama antes da primeira fatia (escuro, 1440×900)

| tela | chars | nós | botões | cabeçalhos | badges |
| :-- | --: | --: | --: | --: | --: |
| Segurança | 1.842 | 97 | 23 | 7 | 3 |
| Desempenho | 1.342 | 102 | 28 | 2 | 6 |
| Armazenamento | 1.146 | 77 | 33 | 3 | 1 |
| Rede e segurança | 1.013 | 62 | 21 | 4 | 0 |
| Desinstalar programas | 963 | 63 | 23 | 2 | 0 |
| Visão geral | 939 | 72 | 24 | 6 | 5 |
| Cotas de IA | 867 | 47 | 20 | 3 | 0 |
| Serviços e atualizações | 757 | 62 | 22 | 2 | 2 |
| Atividade | 757 | 64 | 21 | 3 | 0 |
| Inicialização e segurança | 734 | 51 | 20 | 2 | 0 |

## Tela 1 — Segurança (2026-12-05)

1.842 → **1.766** caracteres, 97 → **95** nós de texto, com os mesmos 23 controles.

Cortes (todos no DOM; nenhum estado, ação ou dado removido):

1. **Rótulo duplicado.** O cartão de veredito repetia o título do módulo em
   `DIAGNÓSTICO DETERMINÍSTICO · ACESSO REMOTO`, terceira cópia das mesmas palavras na
   mesma dobra. O `h3` com o veredito continua — a frase é que sobrava.
2. **Pílula que não era ação.** "sem elevação (…)" usava a forma de pílula (ação/estado)
   para uma nota de contexto, e a frase longa quebrava a linha do cabeçalho de seção.
   Virou texto secundário inline (`.sec-elevation-note`), sem moldura.
3. **Plural real.** `1 sessão(ões) listada(s)`, `1 porta(s) remota(s) em escuta` e
   `0 externa(s)` viraram `1 sessão listada`, `1 porta remota em escuta` e
   `nenhuma conexão externa`, por um helper `quantia(n, um, muitos, zero)`.
4. **Título de seção sem repetir o nome da tela.** "Processos de acesso remoto e WSLg" →
   "Processos detectados" e "Conexões e portas de acesso remoto" → "Conexões e portas";
   o `aria-label` das listas mantém o contexto completo.
5. **Buraco na grade.** A grade de verificações é de duas colunas; com 1 ou 3
   verificações o último card ficava com metade da linha vazia. `:last-child:nth-child(odd)`
   passou a fechar a linha.

Teste: `SecurityHub.test.tsx` trava as contagens no plural e a ausência de `(s)` nas
dicas e metadados. Não cobre o texto que vem do backend (ver resíduo abaixo).

## Tela 2 — Desempenho (2026-12-06)

1.400 → **1.163** caracteres, 104 → **93** nós de texto, com os mesmos 28 botões,
2 cabeçalhos e 6 badges. `overflowX` = 0 e `crash: false` nos dois temas (1440×900 e 1180×780),
`clipped: []` no detector de sombra.

Cortes:

1. **Dica da grade virava parágrafo.** "Clique em qualquer card para expandir detalhes,
   arraste para reordenar · Tray (4/8)" explicava no texto o que o card já anuncia
   (`role="button"` + `aria-label="Expandir detalhes de …"` + chevron). Ficou
   "Arraste para reordenar · 4 de 8 no tray": o que não é óbvio permanece, a instrução de
   clique foi para `title` (tooltip), e o contador virou uma única interpolação.
2. **Rodapé de card repetindo o título do card.** `GPU` → "CONTROLADORA GRÁFICA DO SISTEMA",
   `REDE` → "ADAPTADORES DE REDE DO SISTEMA", `ARMAZENAMENTO FÍSICO` → "VOLUMES E DISCOS
   FÍSICOS DO SISTEMA", `CPU AGORA` → "CARGA MÉDIA DE PROCESSAMENTO". Eram fallbacks (sem
   sensor, sem dado) que só diziam em maiúsculas o que o `p` do card já diz. Agora o `<small>`
   só existe quando há informação (temperatura, modelo, motivo real de indisponibilidade).
3. **Mesmo número três vezes no card de RAM.** O `<strong>` mostrava `20,8 GB / 31,9 GB`, o
   `subValue` do gráfico repetia "20,8 GB em uso de 31,9 GB" e o rodapé "65% em utilização",
   com o `ATUAL: 65%` logo abaixo. Saíram `subValue` e rodapé; o `ATUAL/PICO/MÉDIA` do gráfico
   continua sendo a fonte do percentual.
4. **`(s)` de debug na contagem.** `2 volume(s) · 5 disco(s) físico(s)` virou plural real por
   `quantia()`, agora exportada de `appShared.ts` (o helper era local em `SecurityHub.tsx`;
   foi promovido para as duas telas usarem o mesmo contrato). Rede: "1 adaptador ativo" /
   "2 de 3 adaptadores ativos".
5. **Rótulo dentro do medidor.** `statusText="Memória dedicada"` repetia o `label="VRAM
   DEDICADA"` do mesmo medidor (o ramo moderno mostra a fonte real, `DXGI`).

Teste: `PerformanceModule.test.tsx` ("mantém a densidade da tela") trava ausência de `(s)`,
plural real, os quatro rótulos redundantes e o formato da dica.

## Tela 3 — Armazenamento (2026-12-06)

1.146 → **945** caracteres, 77 → **69** nós de texto, com os mesmos 33 botões,
3 cabeçalhos e 1 badge. `overflowX` = 0 e `crash: false` nos dois temas (1440×900 e 1180×780);
detector de sombra com `clipped: []` e 0 overflow.

Cortes:

1. **"Não escaneado" em cada uma das cinco origens.** O estado do disco agora aparece uma vez,
   no cabeçalho do fluxo ("Disco não escaneado"), e o `<small>` de cada origem só existe quando
   há medida (`bytes > 0` ou varredura feita). O estado não se perde para leitor de tela: cada
   nó sem medida leva `aria-label="<origem> — disco não escaneado"`.
2. **Dica de rodapé que repetia o botão.** "O fluxo mostra agora as categorias de limpeza
   detectadas. Clique em **Escanear disco** para…" saiu junto com a regra `.disk-flow-hint`; o
   que não é óbvio (a varredura mapeia pastas, jogos e mídia além das categorias) virou `title`
   do próprio botão "Escanear disco".
3. **"Aguardando varredura" não é estado, é espera.** O metadado do cabeçalho dizia o que estava
   por vir; passou a dizer o que é — "Disco não escaneado" — e só mostra a última varredura
   quando ela existe.

Teste: `DiskFlow.test.tsx` trava as três coisas (uma única ocorrência do estado, zero
`Não escaneado` visível, `aria-label` por origem e `title` no botão).

## Tela 4 — Rede e segurança (2026-12-06)

1.013 → **979** caracteres, 62 → **56** nós de texto, com os mesmos 21 botões, 4 cabeçalhos e
`overflowX` = 0. A queda é pequena porque o fixture não traz processos: o grosso desta tela é
contagem, não parágrafo.

Cortes:

1. **Dica de métrica que repetia o zero.** "de 0 estabelecidas" e "de 0 em escuta" só aparecem
   quando existe base (`establishedTotal`/`listeningTotal` > 0); antes da coleta a dica mostrava
   o placeholder "de — estabelecidas".
2. **"0 não medidos" → `quantia()`.** Zero vira "todos medidos" e 1 vira "não medido" (o plural
   agora é real, não um `(s)`).
3. **Placeholder `(s)` no nome acessível das linhas.** `3 conexão(ões) de saída`, `N porta(s) em
   escuta`, `N socket(s) UDP` passaram por `quantia()` com as formas zero ("nenhuma conexão de
   saída", "nenhum socket UDP"). É o resíduo que a tela 2 tinha anotado.

Teste: `NetworkSecurity.test.tsx` trava o nome acessível completo das duas linhas do fixture e a
ausência das dicas zeradas com "todos medidos" no lugar.

## Tela 5 — Desinstalar programas (2026-12-06)

963 → **751** caracteres, 63 → **60** nós de texto, com os mesmos 23 botões, 2 cabeçalhos e 2
seções. `overflowX` = 0 e `crash: false` nos dois temas (1440×900 e 1180×780); `noiseClasses`
passou de `["dt-note"]` para vazio e o detector de sombra segue `total: 0`, `errors: []`.

Cortes:

1. **Parágrafo de metodologia fixo na tela (187 chars).** "Tamanho medido pelo Pulse no disco:
   pasta do programa… Sem pasta, vale a estimativa do instalador." saiu do corpo e virou `title`
   da estatística "Medidos no disco". O `dt-note` só aparece agora quando existe leitura parcial
   (estado real, não aula).
2. **Estatística de zero.** "Medidos no disco 0 de 2" só aparece com base: enquanto nada foi
   medido, a origem do número já está na badge de cada linha ("estimado", "medido").
3. **"Fabricante indisponível" em cada linha.** O `<small>` do nome só existe quando há dado
   (fabricante, versão ou Windows Installer); ausência de dado não vira rótulo.

Teste: `UninstallHub.test.tsx` ganhou três casos (estatística ausente sem medição e sem o
parágrafo de método, estatística "2 de 2" quando há medição, linha sem fabricante sem `<small>`
nem "Fabricante indisponível"). O teste de cache vencido usava "de 2" como sinal de leitura nova
e passou a verificar a chamada `list_installed_apps`.

## Tela 6 — Visão geral (2026-12-07)

939 → **819** caracteres, 72 → **66** nós de texto, com os mesmos 24 botões, 6 cabeçalhos e 5
seções (badges 5 → 4). `overflowX` = 0 e `crash: false` nos dois temas (1440×900 e 1180×780);
detector de sombra `total: 0`, `clipped: []` em todas as abas, `errors: []`.

Cortes:

1. **Eyebrows de seção que só repetiam o título do painel.** "ESCOPO DE VARREDURA" sobre
   "Pastas monitoradas" e "ESCOPO LOCAL" sobre "Arquivos recentes" saíram; o `h3` já nomeia o
   painel e os dois componentes só existem nesta tela.
2. **Selo "AO VIVO" do painel de processos.** O selo já está nos cartões de CPU e RAM, que são a
   fonte dos mesmos dados; o painel repete o estado pela terceira vez na mesma dobra.
3. **Chip de pasta padrão com a lista inteira no rótulo.** "Padrão do Usuário (Downloads,
   Documentos, Desktop, Imagens, Vídeos, Músicas)" virou "Padrão do Usuário", com a enumeração no
   `title` (junto de `pc.defaultFoldersTitle`); o badge "PADRÃO" saiu porque o próprio rótulo já
   diz "Padrão".
4. **"USADO" duplicando o número do cartão de disco.** O cartão mostra o GB usado no `strong` e o
   `MiniCapacityBar` repetia "USADO 860 GB" abaixo; o medidor ganhou `showUsedLabel` (padrão
   `true`, desligado só no painel) e segue mostrando o livre.

Testes: `App.test.tsx` ganhou "mantém a densidade da Visão geral sem perder estado" (selo ausente,
eyebrows ausentes, chip curto com lista no `title`, sem badge "PADRÃO") e `Charts.test.tsx` cobre
`showUsedLabel={false}`.

Resíduos desta tela (não são ruído de rótulo):

- **Cabeçalho do módulo** (`eyebrow` "VISÃO GERAL / 01" + `h2` "Estado da máquina." + `intro`)
  é chrome compartilhado do `ShellHeading` — item próprio, não fatia de uma tela. A `intro` da
  Visão geral (79 chars) é a maior frase da tela, mas carrega a afirmação de produto ("telemetria
  local") e sai em todas as abas se mexer nela.
- **"Pastas monitoradas (6)" + um chip "Padrão do Usuário":** são o mesmo dado (as seis pastas
  padrão são um grupo só); a contagem e o agrupamento continuam visíveis e a enumeração está no
  `title`.
- **Rodapé de plataforma do cartão de inicialização** ("Itens detectados no Linux") diz a origem
  do número e é coberto por teste; o cartão mantém `strong` + badge de ativos.

## Tela 7 — Cotas de IA (2026-12-07)

867 → **685** caracteres, 47 → **43** nós de texto, com os mesmos 20 botões, 3 cabeçalhos e 3
seções. `overflowX` = 0 e `crash: false` em escuro e claro (1440×900) e em 1180×780; detector de
sombra `total: 0`, `clipped: []` nas 10 abas nos dois temas, `errors: []`.

Cortes:

1. **Eyebrow "ASSINATURAS DE IA" + h3 "Limites e Cotas".** O `h2` do módulo ("Assinatura —
   limites disponíveis") e o `eyebrow` "COTAS DE IA / 011" já diziam o mesmo duas vezes; o painel
   ficou com um título só, **"Provedores monitorados"**, que descreve o que está dentro dele
   (os cartões são provedores).
2. **Descrição do painel** ("Leitura local e oficial de cotas, tokens e créditos sem abrir
   terminais nem expor credenciais.", 94 chars) — era a terceira cópia da mesma afirmação, junto
   da intro do módulo e da nota de privacidade. A regra `.quota-toolbar p:not(.eyebrow)` ficou
   morta e saiu junto.
3. **Rótulo "Leitura privada e segura."** da nota de privacidade: o texto que importa é o que vem
   do backend (`report.privacyNote`), e ele continua na tela uma vez só. A regra
   `.quota-privacy-note strong` saiu com o `<strong>`.
4. **Frase do estado de carregamento** ("Consultando fontes oficiais e credenciais locais…", 49
   chars): o `aria-label` "Consultando cotas locais" e a headline "CARREGANDO COTAS LOCAIS" já
   anunciavam o mesmo estado pela segunda e terceira vez.

Testes: `SubscriptionUsage.test.tsx` ganhou "mantém a densidade da tela de Cotas sem repetir a
afirmação de privacidade" (h3 novo, eyebrow/título/descrição antigos ausentes, `privacyNote` do
backend presente uma vez) e "anuncia o carregamento uma vez no painel".

Resíduos desta tela (não são ruído de rótulo):

- **Intro do módulo** ("Cotas registradas localmente pelas ferramentas de IA, sem expor
  credenciais.", 76 chars) é chrome do `ShellHeading`, como a das outras abas — sai em item
  próprio, não numa fatia de tela.
- **Estado de carregamento sem esqueleto de linhas:** `QuotaLoading` usa o `disk-panel-loading`
  (ícone + headline + linha animada). Com a frase redundante fora, a área fica só com headline e
  a linha; um esqueleto de cartões seria feature, não despoluição.

## Resíduo conhecido (não é desta tela)

- **O mesmo processo aparece em duas seções.** "Processos detectados" mostra
  `svchost.exe PID 1234` com conexões externas e portas; "Conexões e portas" mostra o
  mesmo PID com o endpoint. Fundir as duas listas é mudança estrutural, com teste
  próprio — vale como item.
  **Fechado em 2026-12-09:** uma seção só ("Processos e conexões"), com `mergeProcessEvidence`
  agrupando as conexões por PID — conexão de PID não classificado vira linha própria sem selo,
  então nada desaparece. Segurança 1.761 → 1.661 caracteres e 93 → 84 nós de texto, com os
  mesmos 23 controles; `svchost.exe`, `PID` e `1234` deixam de aparecer duas vezes.
- **Copy do backend com `(s)`.** As frases de `checks[].summary` e algumas
  `explanation` chegam prontas do Rust (`1 componente(s) interno(s) do WSLg`) e o front
  só renderiza; cortar exige tocar `src-tauri`.
- **`(s)` em outras telas.** Corrigido em Rede e segurança (2026-12-06) no nome acessível das
  linhas; o que sobra é copy do backend (`checks[].summary`, `explanation`) e frases montadas no
  Rust.
- **Barra de comando do shell.** A segunda linha do topo tem dois controles alinhados à
  direita e o resto vazio; é chrome do shell (vale para todas as telas), não da aba.

## Tela 8 — Serviços e atualizações (2026-12-07)

Duas abas na mesma tela. Aba Atualizações: 757 → **738** caracteres, 62 → **60** nós de texto.
Aba Serviços: 1.029 → **975** caracteres, 88 → **81** nós. Controles intactos (22 e 32 botões),
2 cabeçalhos, 2 seções, 2 badges; `overflowX` = 0 e `crash: false` em escuro 1440×900 e claro
1180×780. Detector de sombra: `total: 0`, `clipped: []` e `overflowing: 0` nas 10 abas nos dois
temas, `errors: []`.

Cortes:

1. **`Total` no resumo dos serviços.** O mesmo número já aparecia no badge da aba (`SERVIÇOS 2`)
   e no chip `Todos 2` — terceira cópia na mesma dobra. O teste do resumo passou a travar a
   ausência.
2. **`Processo inativo` em toda linha parada.** O estado ao lado (`stopped`) já diz que o processo
   não está rodando; o `<small>` só existia para preencher slot vazio. `formatPid` devolve só o
   PID (ou `PID indisponível`) e o render só mostra a linha quando o serviço está em execução.
3. **`Executável indisponível` como fallback do caminho.** Mesma regra: caminho ausente não vira
   frase — o nome interno do serviço continua na linha. Teste novo cobre o caso.
4. **`Em segundo plano` no resumo das atualizações.** Com lote em andamento, o bloco de progresso
   (`role="status"`) e a nota "N atualizações em segundo plano" já anunciam o mesmo; parado, era
   um zero de enfeite.
5. **`NO TERMINAL` no gatilho de IA.** Ficou "REVISAR SEGURANÇA COM <provedor>", na mesma forma do
   "ANALISAR COM <provedor>" do Armazenamento; `aria-label` composto e `purpose` do modal seguem
   completos.

Testes: `ServicesHub.test.tsx` atualizado em três pontos (resumo sem `Total`, PID ausente não
anunciado, `formatPid` sem frase de estado) e um teste novo para serviço sem caminho.

Resíduos desta tela (não são ruído de rótulo):

- **Badge da aba ativa repete a contagem do corpo** (`ATUALIZAÇÕES 1` × `Pendentes 1`,
  `SERVIÇOS 2` × `Todos 2`). Esconder só o badge da aba ativa faz o contador piscar a cada troca
  de aba; o par é affordance de navegação, não rótulo — item próprio.
- **`Repositório winget` no resumo × `Origem: winget` na linha.** Mesmo dado em escalas
  diferentes: o resumo diz quais repositórios são consultados (e sobrevive quando não há linha
  nenhuma) e a linha diz de onde veio aquele pacote (importa quando as fontes se misturam).
- **Intro do módulo** (126 chars nesta plataforma) é chrome do `ShellHeading`, como nas outras
  abas.
- **Estados crus do backend** (`running`, `auto`) vêm do fixture de IPC; o Rust entrega rótulo
  localizado (`security_audit.rs` mapeia `SERVICE_RUNNING` → `Em execução`), então não é copy do
  front.

## Tela 9 — Atividade (2026-12-07)

757 → **685** caracteres, 64 → **63** nós de texto, mesmos 21 controles, 3 cabeçalhos e 3 seções.
`overflowX` = 0 e `crash: false` em escuro 1440×900, claro 1440×900 e escuro 1180×780.

Cortes:

1. **`Grupos de aplicativos em execução` repetia o título do módulo** (`Atividade — processos em
   execução`): terceira cópia das mesmas palavras na mesma dobra. Virou `Grupos monitorados`.
2. **Instrução de hover saiu da linha visível.** "passe o mouse sobre uma linha para ver a ação
   dela" é affordance do próprio componente (`.row-hl`/`.row-action` acendem no hover e no
   `focus-within`); sobrevive como `title` do cabeçalho do painel.
3. **Detalhe da linha repetia o nome do grupo.** Com `displayName` igual a `name` (ou sem
   `displayName`), o `<small>` imprimia o mesmo texto do `<strong>`. Agora o nome é excluído do
   detalhe quando coincide com o rótulo; o fallback `PID <n>` mantém a identidade honesta e o
   `title` da identidade continua com nome, editor e caminho completos.

Testes: `ActivityProcessTable.test.tsx` ganhou o caso "não repete o nome do grupo" e o teste de
linha por botão passou a esperar `Google LLC` sozinho; `App.test.tsx` atualizou o título da aba.

Resíduos desta tela (não são ruído de rótulo):

- **`AO VIVO`** é estado da coleta, não rótulo decorativo.
- **Resumo × linha** (`Grupos 1`, `RAM somada 256 MB`) repetem a medida da tabela quando há um só
  grupo — são escalas diferentes (agregado × item) e o resumo sobrevive ao filtro.
- **`GPU —` no cabeçalho** só aparece quando o driver não expõe contadores; o `title` explica a
  ausência e as células mantêm `—` em vez de zero falso.
- **Intro do módulo** (87 chars) é chrome do `ShellHeading`, como nas outras abas.

## Tela 10 — Inicialização e segurança (2026-12-07)

O `browser-fixture.js` não devolvia `list_startup_items`, então a tela só existia no estado vazio
(`statePanels: 1`, resumo todo em `—`) e qualquer corte seria cego. A fatia começou acrescentando
quatro itens ao fixture (alto/médio/baixo impacto, um desativado e um somente leitura) e só então
mediu.

Antes/depois (escuro, 1440×900, fixture com itens): `textChars` 1.349 → 920, `textNodes` 85 → 73,
`buttons` 20 → 20, `badges` 9 → 8 e `noiseClasses` `["dt-note"]` → `[]`. Claro e 1180×780 com os
mesmos números e `overflowX` = 0; `shadow-clipping-audit` nas 10 abas: `total: 0`,
`overflowing: 0`, `errors: []`.

- **Metodologia da coleta** (registro HKCU/HKLM, StartupApproved, log de boot) era um parágrafo fixo
  de 210 caracteres no Windows (100 no Linux) acima da tabela; virou ícone de ajuda com `title` e
  `aria-label` — continua no nome acessível e sai da dobra.
- **Selo `AVISO DE DESEMPENHO`** repetia o que a própria frase do aviso já diz. O aviso manteve a
  contagem em negrito (o teste de plural continua válido) e uma instrução curta.
- **Linha mostrava `origem · comando completo`**: o comando é diagnóstico, não identidade da linha
  (o do Edge, com 82 caracteres, dominava a coluna). Ficou a origem visível; o comando vai para o
  `title` da linha e para um `sr-only`, então hover e leitor de tela não perdem o dado.
- **Resumo (`Itens/Ativados/Desativados/Alto impacto`) e a coluna `Iniciar`** ficaram: são estado e
  ação, não repetição.

## Próximas telas (ordem por densidade medida)

As dez abas estão fechadas: Armazenamento e Rede e segurança (2026-12-06); Desinstalar programas
(2026-12-06); Visão geral, Cotas de IA, Serviços e atualizações e Atividade (2026-12-07);
Inicialização e segurança (2026-12-07, já com fixture de itens). P2-4 fechado.

## Regras que a rodada fixou

- Corte **rótulo**, não informação: o dado continua na tela, sai a repetição.
- **Rótulo que repete o título do card** (mesmo em maiúsculas, no rodapé do card) é ruído:
  se o slot só existe para preencher, ele some quando não há dado real.
- **Número duplicado no mesmo card** conta uma vez: headline, subtítulo do gráfico e rodapé
  não podem repetir a mesma medida.
- Instrução de interação que o próprio elemento já anuncia (role + `aria-label` + ícone) sai da
  linha visível e sobrevive em `title`.
- Pílula é ação ou estado; nota de contexto é texto secundário, sem moldura.
- Título de seção não repete o nome da tela — o cabeçalho do módulo já diz qual é.
- Contagem sempre com plural real; `(s)` é placeholder de debug, não copy.
- Grade de duas colunas com número ímpar de cards: o último fecha a linha.
