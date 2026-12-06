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

## Resíduo conhecido (não é desta tela)

- **O mesmo processo aparece em duas seções.** "Processos detectados" mostra
  `svchost.exe PID 1234` com conexões externas e portas; "Conexões e portas" mostra o
  mesmo PID com o endpoint. Fundir as duas listas é mudança estrutural, com teste
  próprio — vale como item.
- **Copy do backend com `(s)`.** As frases de `checks[].summary` e algumas
  `explanation` chegam prontas do Rust (`1 componente(s) interno(s) do WSLg`) e o front
  só renderiza; cortar exige tocar `src-tauri`.
- **`(s)` em outras telas.** `NetworkSecurity.tsx` monta `N porta(s) em escuta` no
  próprio front — mesma correção, outra tela.
- **Barra de comando do shell.** A segunda linha do topo tem dois controles alinhados à
  direita e o resto vazio; é chrome do shell (vale para todas as telas), não da aba.

## Próximas telas (ordem por densidade medida)

Desempenho, Armazenamento, Rede e segurança, Desinstalar programas, Visão geral,
Cotas de IA, Serviços e atualizações, Atividade, Inicialização e segurança.

## Regras que a rodada fixou

- Corte **rótulo**, não informação: o dado continua na tela, sai a repetição.
- Pílula é ação ou estado; nota de contexto é texto secundário, sem moldura.
- Título de seção não repete o nome da tela — o cabeçalho do módulo já diz qual é.
- Contagem sempre com plural real; `(s)` é placeholder de debug, não copy.
- Grade de duas colunas com número ímpar de cards: o último fecha a linha.
