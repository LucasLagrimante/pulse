- **2026-12-11 · Um único `image_path`: wrapper de processo duplicado esconde bug de buffer.** O
  mesmo par `OpenProcess` + `QueryFullProcessImageNameW` vivia em **seis** módulos (além dos quatro
  do item, `custom_dock/dock_window.rs` e `custom_dock/topbar/win32.rs` tinham cópia própria), e só
  o proxy da bandeja usava buffer de 512 u16 — caminho maior devolvia `ERROR_INSUFFICIENT_BUFFER`,
  o wrapper dava `None` e a identidade do app no tray/dock não resolvia, sem erro visível. Unificar
  não é só remover código: os wrappers divergiam **na guarda**. `process_identity` já rejeitava
  nome solto de pseudo-processo (sem barra) e trims; os de segurança/rede aceitavam, então o mesmo
  PID aparecia com `executable_path = "System"` num relatório e `None` no outro. O ponto único
  (`process_identity::image_path` + `image_path_lower`) com buffer de 32.768 u16 normaliza isso —
  o efeito colateral é que segurança/rede passam a dizer "processo protegido" para PID 4 em vez de
  carregar o nome solto como caminho, que era dado inválido. Testar buffer sem processo real:
  extraia `path_from_buffer(&[u16], size)` como função pura — ela cobre caminho de 600 chars, nome
  solto e `size` maior que a capacidade sem FFI; a capacidade em si fica travada por um teste que
  aloca o vetor, porque `assert!` sobre constante o clippy reprova (`assertions_on_constants`).
  Lição de medição: `grep -c` por símbolo de import infla a contagem (`OpenProcess` casa
  `OpenProcessToken`) e esconde uso real — conte por linha com `\b` quando for decidir o que sai.
