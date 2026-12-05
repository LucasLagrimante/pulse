#!/usr/bin/env node
/**
 * Bancada local do arranque (QA, sem telemetria).
 *
 * Mede no browser, com o IPC mockado do `scripts/browser-fixture.js`:
 *   - quando o shell (`.app-shell`) montou;
 *   - a linha do tempo dos comandos `invoke` do primeiro arranque;
 *   - os marcos de `window.__pulseBoot` que o próprio app registra.
 *
 * Uso (o vite precisa estar no ar com o fixture disponível):
 *   PLAYWRIGHT_MODULES=<dir com node_modules do playwright> \
 *     node scripts/boot-benchmark.mjs --url http://127.0.0.1:5199/
 *
 * `PLAYWRIGHT_MODULES` aceita o diretório de um `node_modules` onde o pacote
 * `playwright` esteja instalado (no WSL costuma ser ~/.npm/_npx/<hash>/node_modules).
 * Nenhuma janela é aberta: roda headless em 127.0.0.1.
 */
import { createRequire } from 'node:module';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, resolve } from 'node:path';

const here = dirname(fileURLToPath(import.meta.url));
const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const index = args.indexOf(`--${name}`);
  return index >= 0 && args[index + 1] ? args[index + 1] : fallback;
};

const url = flag('url', 'http://127.0.0.1:5199/');
const settleMs = Number(flag('settle', '3500'));
const modules = process.env.PLAYWRIGHT_MODULES;
if (!modules) {
  console.error('Defina PLAYWRIGHT_MODULES com o diretório que contém o pacote playwright.');
  process.exit(2);
}

const { chromium } = createRequire(modules.replace(/\/?$/, '/'))('playwright');
const fixture = readFileSync(resolve(here, 'browser-fixture.js'), 'utf8');

const browser = await chromium.launch({
  executablePath: process.env.CHROME_PATH || '/usr/bin/google-chrome',
  args: ['--no-sandbox', '--disable-dev-shm-usage'],
});
const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
await page.addInitScript(fixture);
await page.addInitScript(() => {
  window.__bench = { calls: [], shell: null };
  const wrap = () => {
    const internals = window.__TAURI_INTERNALS__;
    if (internals && typeof internals.invoke === 'function' && !internals.__benchWrapped) {
      const original = internals.invoke.bind(internals);
      internals.invoke = (cmd, ...rest) => {
        window.__bench.calls.push({ cmd: String(cmd), at: performance.now() });
        return original(cmd, ...rest);
      };
      internals.__benchWrapped = true;
      return true;
    }
    return false;
  };
  const timer = setInterval(() => {
    if (wrap()) clearInterval(timer);
  }, 1);
  const observe = () => {
    const watcher = new MutationObserver(() => {
      if (window.__bench.shell === null && document.querySelector('.app-shell')) {
        window.__bench.shell = performance.now();
      }
    });
    watcher.observe(document.body || document.documentElement, { childList: true, subtree: true });
    if (document.querySelector('.app-shell')) window.__bench.shell = performance.now();
  };
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', observe, { once: true });
  } else observe();
});

await page.goto(url, { waitUntil: 'load' });
await page.waitForTimeout(settleMs);

const report = await page.evaluate(() => {
  const bench = window.__bench || { calls: [], shell: null };
  const calls = bench.calls.map(call => ({ cmd: call.cmd, at: Math.round(call.at) }));
  const counts = {};
  for (const call of calls) counts[call.cmd] = (counts[call.cmd] || 0) + 1;
  const early = calls.filter(call => call.at <= 1500);
  return {
    shellMs: bench.shell === null ? null : Math.round(bench.shell),
    bootCompleteMs: (calls.find(call => call.cmd === 'boot_complete') || {}).at ?? null,
    calls: calls.length,
    callsInFirst1500ms: early.length,
    duplicated: Object.entries(counts).filter(([cmd, n]) => n > 1 && !cmd.startsWith('plugin:')),
    timeline: calls,
    pulseBoot: window.__pulseBoot ?? null,
  };
});

await browser.close();
console.log(JSON.stringify(report, null, 1));
