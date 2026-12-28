- **2026-12-28 · O Pulse repassava a todo app o ambiente de quem o tinha aberto.**
  Reaberto por um terminal de agente de IA, o Pulse herdou as variáveis daquela sessão
  (mais de 90 além das do logon, entre elas um `HERMES_HOME` apontando para a pasta de um
  bot) e as passou a tudo que a Dock abriu. Um app lançado por ela leu a pasta errada e
  mostrou dados errados, com a configuração do Windows certa o tempo todo.
  - Correção: `launch_env::restore_logon_environment()` no início de `main`, só na versão
    instalada. Compara com o ambiente do logon (`CreateEnvironmentBlock` sem herança), tira
    o que sobra e devolve o que mudou. Ficam `PULSE_*`, `WEBVIEW2_*` e `RUST_*`, passados
    de propósito. Se a leitura vier sem `SystemRoot`, nada muda.
  - Por que o ambiente inteiro e não só uma variável: `PATH`, `PATHEXT` e `PSModulePath`
    também vinham alterados, e a próxima ferramenta traria outros nomes.
  - Medido com um processo aberto de propósito com a pasta errada: 123 variáveis antes,
    54 depois, em 4 ms; o programa filho recebeu a pasta certa.
