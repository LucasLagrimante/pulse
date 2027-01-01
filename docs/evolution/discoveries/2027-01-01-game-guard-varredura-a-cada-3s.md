- **2027-01-01 · `pulse-game-guard` era a maior thread do app em repouso: 6,6 ms de CPU a cada 3 s varrendo todos os processos.**
  Depois do `--per-thread` (PR #178) a thread de 0,32–0,53% de um núcleo ficava sem
  nome; `GetThreadDescription` **devolve** o nome das threads do Rust quando o
  handle é aberto com `THREAD_QUERY_LIMITED_INFORMATION` (sonda por `ctypes`):
  24476 = `pulse-game-guard`, 24460 = `pulse-meeting-call-watcher`, 24580 =
  `pulse-top-bar`, 24644 = `pulse-custom-dock`, 25128 = `pulse-shell-telemetry`
  (o feed), 24456 = `pulse-assistant-tick`, 20568 = `main`.
  - **Custo medido no espelho NTFS (`GetThreadTimes`, 30–40 chamadas por rodada):**
    `scan()` do `game_guard` custa **5,1–6,6 ms** de CPU por chamada — o
    `CreateToolhelp32Snapshot` + um `Process32NextW` por processo do sistema (~350),
    não a alocação. A cada 3 s (const `POLL`) isso é ~2,2 ms/s = **0,22% de um
    núcleo**, batendo com os 0,37% da thread (o resto é `wanted()` e folga do
    contador de 15,6 ms). Trocar `String::from_utf16_lossy` por casamento direto
    no buffer UTF-16 (`find_guarded_wide`) rendeu só 15–20% (6,6 → 5,1–5,9 ms) e
    parar no primeiro casamento idem — o custo é de syscall, não de heap.
  - **Correção:** `POLL` 3 s → 10 s (5,1–6,6 ms / 10 s ≈ 0,06% de um núcleo) mais o
    casamento sem alocação. Preço aceito: o hook da tecla Windows leva até 10 s
    para pausar depois que um jogo protegido abre.
  - **Controle negativo da regra nova:** `find_guarded_wide` exige `c < 128`; sem
    essa guarda, `ģod.exe` (0x0163) casa com `cod.exe` pelo byte baixo — mutação
    no espelho derruba `wide_matches_like_find_guarded_and_rejects_non_ascii`
    (`Some("cod.exe")` contra `None`).
  - **O que o laço do feed (`pulse-shell-telemetry`, 0,16%) custa por volta de 2 s,
    medido com `GetThreadTimes`:** `sample_network_bps` **0,78 ms** (maior item),
    `media` 0,26 ms (o TTL do cache é 1,2 s < 2 s do laço, então relê SMTC sempre),
    `volume` 0,08 ms, `cpu` 0,05 ms, `ram`/`battery` ~0 — 0,79 ms/s, ou ~0,08% de
    um núcleo. A varredura de periféricos é **3,9 ms de CPU** por coleta (não os
    0,2% de antes) e ~400 ms de espera HID++; a cada 15–32 s é desprezível em CPU.
  - **Continua sem explicação:** a thread da Dock oculta (`pulse-custom-dock`, 0,26%)
    — o tick de 60 ms, o hook e os dois timers desligados já foram descartados em
    rodadas anteriores; a sonda desta rodada só confirmou que a janela está
    `vis=False` e que o gasto é contínuo, não em rajada de evento.
  - Gate: `rust-check fmt clippy test` OK — 725 testes (1 novo) · typecheck 9 s ·
    lint 5 s · vitest 12 s · build 9 s.
