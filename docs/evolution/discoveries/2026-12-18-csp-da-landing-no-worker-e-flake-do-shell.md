- **2026-12-18 · CSP da landing mora no Worker (não em `_headers`) e o inline de tema quebrava a política; `App.shell.test` tem flake de timing sob carga.**
  A issue #38 pedia `_headers` ou os cabeçalhos no Worker. O projeto de `landing/wrangler.jsonc`
  é Workers Static Assets com `run_worker_first: ["/*"]` — o Worker intercepta **todo** caminho, então
  os cabeçalhos de segurança ficam num único lugar (`withSecurityHeaders` em `landing/worker.js`)
  e valem também para os 302 de `/download/*`, o 404 e a negociação `Accept: text/markdown`.
  `_headers` é do Cloudflare Pages; não foi usado.
  - **CSP sem `'unsafe-inline'` em script exige tirar o inline do `<head>`:** o bootstrap de tema
    virou `landing/public/theme-init.js` referenciado como `<script src="/theme-init.js">` (clássico,
    bloqueante, sem piscada). `style-src` mantém `'unsafe-inline'` porque o HTML usa 31 atributos
    `style` e o `404.html` tem `<style>`; `img-src`/`script-src`/`style-src`/`connect-src` liberam
    `https://lagrimante.com.br` (ticker carrega CSS/JS versionados e logos de lá).
  - **Prova de violação de CSP no Chrome headless:** `--enable-logging=stderr --v=0 --dump-dom` registra
    `CONSOLE: … violates the following Content Security Policy directive …` (validado com um probe
    negativo com CSP em `<meta>`). Na landing sob a CSP nova: zero linhas `CONSOLE` e o
    `lagrimante-projects.<hash>.js` injetado no DOM (ticker rodou). Onde não há Coop/Cooe/CORP de
    propósito — não estavam na issue e CORP `same-origin` quebraria prévia em `og:image`.
  - **`src/App.shell.test.tsx` é flaky sob carga paralela:** 2 de 3 rodadas de `npm test` passaram e uma
    falhou em `renders the product identity…` / `opens the corresponding module…` com o app ainda no
    `boot-overlay`. O arquivo sozinho passa 2/2 (41 testes). Causa provável: `waitFor` default de
    1000 ms contra `INITIAL_BOOT_MINIMUM_MS` 1200 ms, com 69 arquivos de jsdom competindo por CPU
    (load average 7–13 na máquina). Não é do PR de landing (diff só em `landing/**`). Regra: rodar o
    gate de novo em vez de tratar como regressão; corrigir o teste em item próprio (esperar o boot
    via fake timers ou folga explícita no `waitFor`).
