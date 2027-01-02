- **2027-01-02 · O feed de 2 s relia a tabela inteira de interfaces (`GetIfTable2`, 1,35 ms) para mostrar a taxa de rede.**
  A sonda da rodada anterior apontou `sample_network_bps` como o maior item do laço
  do `pulse-shell-telemetry` (0,78 ms por volta de 2 s, medido com `GetThreadTimes`).
  Medindo o miolo no espelho NTFS (40 chamadas, build debug):
  - `sample_network_bps` (via `GetIfTable2`): **1,348 ms** de média, pior 2,338 ms,
    com **35 linhas** na tabela e **1** interface qualificada (física, não loopback/túnel, up).
  - Ler só as interfaces qualificadas com `GetIfEntry2` sobre o LUID guardado:
    **0,083 ms** com 1 LUID e **0,062 ms** de média no amostrador novo já com 2 LUIDs
    (a primeira volta, que relê a tabela, custa 1,022 ms).
  - A cada 2 s: **0,68 ms/s → 0,03 ms/s** (0,066% → 0,003% de um núcleo), mais uma
    releitura da tabela a cada 30 s. O custo era de syscall: a tabela traz 35 linhas
    de ~1 KB (`Alias`/`Description` UTF-16) para somar duas.
  - **Correção:** `NetSampler` guarda `Vec<NET_LUID_LH>` das interfaces candidatas
    (`NET_INTERFACE_TTL` = 30 s) e soma `InOctets`/`OutOctets` por `GetIfEntry2`;
    `OperStatus` continua sendo checado a cada amostra (`interface_conta_para_rede`),
    então interface que cai para de somar sem esperar o TTL. Falha do `GetIfEntry2`
    invalida a lista e devolve `None` (nunca zero inventado).
  - **Controle negativo:** `invariante_da_rede_pega_a_volta_antiga` — a volta antiga
    (`sample_network_bps`) é acusada por `rele_tabela_de_interfaces_por_volta`, e a nova
    (`net_sampler.sample()`) passa; `interface_conta_para_rede` cobre loopback, túnel,
    virtual (`HardwareInterface` = 0) e link caído.
  - **Continua sem explicação:** a thread da Dock oculta (`pulse-custom-dock`, 0,26%
    de um núcleo) — segue o maior item isolado do repouso.
  - Gate: `rust-check fmt clippy test` OK — 729 testes (4 novos; 1 de máquina falhou,
    `services::tests::real_enumeration_reads_start_name_and_classifies`) · typecheck 8 s ·
    lint 5 s · vitest 10 s (793) · build 9 s.
