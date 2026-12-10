- **2026-12-05 · P2-3: chunk lazy custa um round-trip local, não uma pintura.** O entry caiu
  105 kB e o flyout ganhou um chunk próprio; em WebView2 sobre arquivo local o `lazy` resolve
  sem rede e o `<Suspense fallback={null}>` não chega a pintar. Em janelas compactas mantenha
  `fallback={null}`: um spinner maior que o painel pisca mais que o atraso.
