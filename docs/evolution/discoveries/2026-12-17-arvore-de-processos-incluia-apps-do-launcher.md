- **2026-12-17 · A árvore de processos do Pulse incluía os apps que o usuário abriu pelo launcher.**
  A bancada de memória (`scripts/mem-baseline.mjs`) somava todos os descendentes do processo
  principal. Como o Pulse é o pai dos aplicativos abertos pelo launcher/dock, a coleta no app em uso
  devolveu 68 processos e 8.231 MB privados: 18 processos de VS Code (2.627 MB), 4 do Hermes
  (629 MB), `wsl`/`pwsh`/`python` — contra 15 processos (4.826 MB) da família real do Pulse.
  - **Não era reciclagem de PID.** `Code.exe` tinha `ParentProcessId` do `pulse-windows` principal e
    `CreationDate` 8 min depois do arranque do app: o launcher cria o app como filho de verdade.
  - **Consequência:** "toda a árvore" transforma "quais apps o usuário abriu hoje" em baseline de
    memória; o número oscila de gigabytes entre duas rodadas sem nenhuma mudança no Pulse.
  - **Correção:** a BFS do parent chain só desce por processos da família (`familyNames`:
    executável, `pulse-assistant-host.exe`, `msedgewebview2.exe`); nó fora da família não é
    enfileirado, então a subárvore dele nunca é visitada. Função pura testada recusando
    `code.exe`/`hermes.exe`/`pwsh.exe`.
  - **Número corrigido (v1.12.4, host de voz carregado, app em uso):** 15 processos, WorkingSet
    511,6 MB (496,5 MB em v1.11.6, +3%), privada 4.827,1 MB (3.944 MB do host de voz), CPU 1,70% de
    24 núcleos — 8,36 s dos 14,44 s no processo principal, ao contrário de 2026-12-12 (renderers
    dominando), o que é a assinatura de uso durante a janela, não de repouso.
  - **Regra que fica:** medir árvore por parent chain exige allowlist de nomes; quem quer "o app"
    não quer "o que foi aberto a partir dele". Vale para qualquer bancada que some descendentes.
