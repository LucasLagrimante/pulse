- **2026-12-31 · A varredura de periféricos custava 1,06 s por coleta: 6 slots HID++ vazios esperando 140 ms cada um — e a sonda é espera, não CPU.**
  Sonda no espelho NTFS (`collect()` em `hid_windows.rs`, 10 voltas): **1066 ms** por coleta
  no G305 Lightspeed — slot `0xFF` sem resposta (154 ms), slot `0x01` respondendo HID++ em
  121 ms (ping + bateria + nome) e **0x02..0x06 sem resposta nenhuma, cada um pagando o
  prazo inteiro de 140 ms** (~0,87 s). `hyperx` custa 23 ms e Razer/SteelSeries/Corsair/Sony
  ~0. Com `CACHE_TTL` de 30 s e o feed perguntando a cada 15 s, o trabalho caro caía a cada
  30 s (~1,9 % de um núcleo em espera no log `peripheral_battery`).
  - **CPU não é o custo:** medido com `mem-baseline --process pulse_windows_lib-…` enquanto
    o laço de 20 coletas rodava: **0,2 % de um núcleo** contra 100 % de espera. A varredura
    bloqueia o thread do feed, não queima processador — o resíduo de 2,6 % de um núcleo
    observado no processo do app (`--per-pid`) não vem dela.
  - Correção: `slot_probe_timeout_ms(saw_hidpp_reply)` — antes da primeira resposta da
    coleção mantém 140 ms (periférico que acorda devagar ainda é encontrado); depois dela a
    coleção está acordada e os slots vazios gastam 40 ms (`hidpp_call_within`, com
    `hidpp_call` mantendo o prazo padrão para os outros chamadores). Mesma coleta:
    **1066 → ~551 ms** (média de 10 voltas: 551; pior 590 ms), G305 em 20 % e HyperX "Hid
    Interface" (sem bateria) iguais. `hidpp_call_within` precisou de
    `#[allow(clippy::too_many_arguments)]` (8 args).
  - Travas em `hid_windows.rs::tests`: `sonda_curta_so_depois_de_resposta_da_colecao`
    (40 < 140, valores por estado) e `sonda_dos_slots_usa_o_prazo_adaptativo` (bloco de
    `probe_logitech_collection` precisa citar `slot_probe_timeout_ms(saw_hidpp_reply)`).
  - Gate: `rust-check fmt clippy test` OK (708 testes; `real_enumeration_reads_start_name_and_classifies`
    falhou como teste de máquina) · typecheck 8 s · lint 6 s · vitest 10 s · build 9 s.
