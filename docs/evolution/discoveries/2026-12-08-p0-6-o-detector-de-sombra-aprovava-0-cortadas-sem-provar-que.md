- **2026-12-08 · P0-6: o detector de sombra aprovava "0 cortadas" sem provar que mede algo.**
  Três furos somados: (1) o limiar era `min(reserva, 12)`, então sombra de 26px cortada a 15px da
  borda passava como limpa — rodando com o critério documentado (`gap + margem < reserva − 2`) o
  resultado segue 0 nas abas medidas, ou seja, o zero é de implementação, não de critério frouxo;
  (2) o mount do flyout importava `TrayFlyout` do `App.tsx`, de onde ele saiu no P2-3 — o componente
  vinha `undefined`, o React estourava "Element type is invalid" e o medidor aprovava uma árvore que
  nunca montou (agora importa `/src/TrayFlyout.tsx`); (3) janela de painel não reportava `chars`, e
  tela sem texto é indistinguível de tela limpa. O script passou a expor `invalid` e a sair com
  código 1 quando há tela inválida, e a regra virou função pura testada com **controle negativo** em
  `scripts/lib/shadow-clipping.{mjs,test.mjs}`. Método, tabela de reservas e a medição de 2026-12-08
  em `docs/evolution/shadow-clipping.md`.
