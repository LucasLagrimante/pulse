- **2026-12-05 · P2-5: revisar texto por SO é barato; ação só-Windows não é.**
  O contrato de `platformCopy` estava completo (49 chaves, todas consumidas), mas
  auditoria por chave não encontra texto que nunca passou por ele: "Explorador de
  Arquivos" no `aria-label`, "Disco C:" no fallback de telemetria e o botão de data e hora
  só aparecem se você procurar o **literal** no `src`. A varredura útil foi: para cada valor
  do ramo `windows` do `platformCopy`, procurar o literal fora de `platform.ts`; e para cada
  comando `#[cfg(windows)]` do backend, procurar o `invoke` e a guarda. O caso grave era o
  relógio: comando que devolve erro em todo clique fora do Windows.
