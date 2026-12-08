# Sombra cortada (P0-6): a regra, o detector e o controle negativo

O neumorfismo depende de sombra difusa **fora** da caixa. Container com `overflow` corta a sombra
dos filhos na borda, e o resultado parece "mal encaixado". A regra de aceite está em `AGENTS.md`
§4.5; este documento registra como ela é medida, por que o critério mudou uma vez e o que impede o
detector de devolver "0 sombras cortadas" para uma tela que nunca montou.

## Regra

- **Reserva** = `|offset| + blur (+ spread)` da maior camada **não-inset** do filho. O bisel interno
  (`inset 0 1px 0 …`) não projeta nada para fora e não pede espaço.
- Container que corta (`hidden`, `clip`, `auto`, `scroll`) só pode ter filho com sombra
  `raised*` se o `padding` interno cobrir a reserva, com **2px de folga**.
- Eixo que **rola** (`auto`/`scroll`) não conta como corte: a borda do scroll anda com o usuário.
- `overflow: clip` nos **dois** eixos + `overflow-clip-margin` amplia a área de pintura. Com um eixo
  rolando, o `clip` computa para `hidden` e a margem é ignorada — nesse caso a reserva é `padding`.
- Filho com `gap` negativo passa da borda do container: é conteúdo maior que a janela/scroll
  (`overflowing`), não sombra cortada.

Valores reais dos tokens (`src/styles/theme/theme-tokens.css`) e a reserva que eles exigem:

| token | camadas | reserva |
| --- | --- | --- |
| `--neu-shadow-raised-xs` | `2px 2px 6px` | 8px |
| `--neu-shadow-raised-sm` | `4px 4px 10px` | 14px |
| `--neu-shadow-raised` | `8px 8px 18px` | 26px |
| `--neu-shadow-raised-lg` | `14px 14px 28px` (claro) / `30px` (escuro) | 42px / 44px |

Cada token tem duas camadas (luz e sombra) de mesmo offset e blur, então a reserva é a mesma nos
quatro lados.

## Por que o critério deixou de ser "sombra projetada no desktop"

As janelas de painel do Pulse são **opacas**: builds do WebView2 (154+) ignoram
`DefaultBackgroundColor` com alpha 0 e pintam uma base opaca, então qualquer canvas transparente
ganha uma moldura escura que nenhum CSS remove. A forma que fechou foi janela opaca do tamanho
exato do painel, `"shadow": false`, documento pintando a superfície do tema e profundidade por
**bisel interno**. Consequência aceita: não há sombra projetada no desktop para cortar — o que se
mede hoje é a sombra dentro do painel (cards, linhas, botões).

## Medição (2026-12-08, `shadow-clipping-audit.mjs`, DOM)

App 1440×900, tema escuro, 3 abas, mais `tray-flyout` 476×796 com o mesmo fixture:

| config | `clipped` | `overflowing` | `invalid` | chars |
| --- | --- | --- | --- | --- |
| Visão geral | 0 | 0 | — | 1.019 |
| Atividade | 0 | 0 | — | 694 |
| Desempenho | 0 | 0 | — | 1.182 |
| flyout 476×796 | 0 | 1 | — | 502 |

Fundo de `html`/`body`/`#root` no flyout: `rgb(24, 27, 32)`, igual à superfície escura (sem moldura).

**O zero não vem de limiar frouxo.** O detector antigo comparava o `gap` com `min(reserva, 12)` —
ou seja, uma sombra de 26px cortada a 15px da borda passava como limpa. Rodando o mesmo fixture com
o critério documentado (`gap + margem < reserva − 2`), o resultado continua **0 nas três abas**: os
containers que cortam não têm filho com sombra `raised*` sem padding suficiente. O `overflowing: 1`
do flyout é um botão de fechar que passa 22px da borda inferior da lista de processos — borda de
scroll, não sombra.

## Guardas contra falso limpo

Um detector devolve `clipped: []` tanto para "está tudo certo" quanto para "não medi nada". O custo
disso já apareceu duas vezes: telas no error boundary contavam como limpas, e o mount do flyout
parou de funcionar quando o `TrayFlyout` saiu do `App.tsx` (P2-3) — o script importava
`mod.TrayFlyout`, recebia `undefined`, o React estourava "Element type is invalid" e a árvore nunca
montava. O JSON saía com `total: 0`.

O que passou a valer no script e nos testes:

- cada aba e o `root` das janelas de painel reportam `crash` e `chars`;
- `invalid` lista as telas que caíram no crash ou ficaram abaixo de 200 caracteres, e o script sai
  com código **1** quando há qualquer inválida — medição inválida não é aprovação;
- o flyout importa `TrayFlyout` do próprio módulo (`/src/TrayFlyout.tsx`), não do `App`;
- screenshot em `try/catch`: o print pode estourar em viewport largo, mas o JSON tem que sair.

## Onde a regra é testada

`scripts/lib/shadow-clipping.mjs` implementa a regra como função pura (reserva, eixos que cortam,
margem de `clip`, overflow, veredito de tela) e `scripts/lib/shadow-clipping.test.mjs` trava o
**controle negativo**: sombra `raised` (26px) em container `overflow: hidden` com 6px de folga é
acusada nos quatro lados; com 26px de padding passa; 24px cobre pela folga de 2px e 23px não. O
teste também fixa a semântica dos eixos, da margem de `clip`, do bisel inset e das telas inválidas.
Sem ele, "0 sombras cortadas" é opinião.

## Como rodar

```bash
# vite na 5199 a partir do worktree do ciclo, com o fixture da branch
node <skill>/scripts/shadow-clipping-audit.mjs \
  --fixture ~/projects/pulse-auto/scripts/browser-fixture.js \
  --theme dark --nav "Visão geral,Atividade,Desempenho"
node <skill>/scripts/shadow-clipping-audit.mjs --mount flyout --w 476 --h 796 \
  --fixture ~/projects/pulse-auto/scripts/browser-fixture.js
```

Aceite: `total: 0`, `invalid: []` e `errors` sem exceção de montagem. `errors` com
`TimeoutError: page.screenshot` não invalida a medição — o JSON já saiu.
