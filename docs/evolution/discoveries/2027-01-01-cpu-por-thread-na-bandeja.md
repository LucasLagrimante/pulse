- **2027-01-01 · Com a janela na bandeja, a CPU está em 4–5 threads do processo do app e não no tick da Dock.**
  `--per-pid` já dizia que o custo é do `pulse-windows`; `--per-thread` (novo em
  `scripts/mem-baseline.mjs`) mostra qual laço paga: numa amostra de 30 s com só a barra
  visível, 1,2–1,6% de um núcleo em 4–5 threads — Dock 0,3–0,5%, Barra 0,2%, um tid sem
  janela 0,3% (kernel-mode), 0,1–0,2% em outro tid. O Windows não dá nome às threads do Rust
  (`GetThreadDescription` volta vazio), então a thread é identificada pela janela que possui
  (`GetWindowThreadProcessId` → `PulseMacDockLayeredClass`, `PulseTopBarClass`); a Barra
  também possui o `tooltips_class32` do sistema, que vem antes na enumeração e não pode ser
  o rótulo.
  - Sonda no espelho NTFS descartou o candidato óbvio: o tick de auto-hide (60 ms com a Dock
    oculta) custa 5–25 µs (`is_foreground_fullscreen_on_primary` 2–25 µs, `GetCursorPos`
    0,5–7 µs, `GetWindowRect` 0,5–2,7 µs), ou seja ~0,01–0,04% de um núcleo a 16,7 ticks/s —
    não os 0,3–0,5% medidos na thread da Dock.
  - Também descartados: o custo do próprio callback de hook (`SetWinEventHook` com as três
    faixas da Dock: 11,1 eventos/s, todos com `id_object == 0`, 0,27 µs dentro do callback) e
    a troca de contexto por post. Sobra no processo do app um consumo de syscalls que o tick,
    o hook e o feed da Barra (1,15 ms a cada 2 s) não explicam — a próxima investigação é
    por thread, com o `--per-thread`, não mais por processo.
  - Uma thread que nasceu durante a janela fica fora da atribuição (delta = vida inteira);
    limiar de ruído 0,1% de um núcleo (o contador tem resolução de 15,6 ms), top 6.
  - Gate: `npm run typecheck` 8 s · `lint` 4 s · `vitest` 10 s (793, 3 novos) · `build` 9 s ·
    `verify:logs` ok. Sem mudança de Rust: `rust-check` não entra.
