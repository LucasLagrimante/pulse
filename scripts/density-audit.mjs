// Auditoria de densidade visual por aba (QA headless, sem Tauri).
//
// Mede o que uma limpeza de densidade precisa mover, no DOM e não no screenshot:
// caracteres e nós de texto visíveis, botões, cabeçalhos, badges, classes de
// "hint/meta/desc" e textos repetidos na mesma tela. O aceite de uma fatia de
// densidade é a queda desses números sem perder estado nem ação.
//
// Uso (com o app servido por `vite --port 5199`):
//   node scripts/density-audit.mjs                       # todas as abas, tema escuro
//   node scripts/density-audit.mjs --theme light --w 1180 --h 780
//   node scripts/density-audit.mjs --area "Segurança"
//
// O IPC vem do `scripts/browser-fixture.js` (mockIPC), então nenhuma coleta real
// acontece. Saída: JSON com uma linha por aba, no stdout.

import { existsSync, readFileSync, readdirSync } from "node:fs";
import { createRequire } from "node:module";
import { homedir } from "node:os";
import { join } from "node:path";

function arg(name, fallback) {
  const i = process.argv.indexOf(`--${name}`);
  return i >= 0 && process.argv[i + 1] ? process.argv[i + 1] : fallback;
}

const theme = arg("theme", "dark");
const width = Number(arg("w", "1440"));
const height = Number(arg("h", "900"));
const port = Number(arg("port", "5199"));
const onlyArea = arg("area", "");

function loadPlaywright() {
  if (process.env.PLAYWRIGHT_MODULE) {
    return createRequire(join(process.env.PLAYWRIGHT_MODULE, "noop.js"))("playwright");
  }
  const npxRoot = join(homedir(), ".npm", "_npx");
  if (!existsSync(npxRoot)) throw new Error("playwright não encontrado: defina PLAYWRIGHT_MODULE");
  for (const entry of readdirSync(npxRoot)) {
    const candidate = join(npxRoot, entry, "node_modules");
    if (existsSync(join(candidate, "playwright", "package.json"))) {
      return createRequire(join(candidate, "noop.js"))("playwright");
    }
  }
  throw new Error("playwright não encontrado: defina PLAYWRIGHT_MODULE");
}

const root = new URL("..", import.meta.url).pathname;
const fixture = readFileSync(join(root, "scripts", "browser-fixture.js"), "utf8");
const { chromium } = loadPlaywright();

const browser = await chromium.launch({
  executablePath: process.env.PULSE_CHROME || "/usr/bin/google-chrome",
  args: ["--no-sandbox", "--disable-dev-shm-usage"],
});
const page = await browser.newPage({ viewport: { width, height } });
await page.addInitScript((value) => {
  try {
    localStorage.setItem("pulse-theme", value);
  } catch {
    /* storage bloqueado: segue no tema padrão */
  }
}, theme);

await page.goto(`http://127.0.0.1:${port}/`, { waitUntil: "load" });
await page.addScriptTag({ content: fixture });
await page.waitForTimeout(600);
// O launcher cobre o shell na primeira tela; sem este clique tudo medido é o splash.
await page.evaluate(() => {
  const button = Array.from(document.querySelectorAll("button")).find((el) =>
    (el.textContent || "").includes("Continuar para o painel"),
  );
  button?.click();
});
await page.waitForTimeout(1200);

function measure() {
  const main = document.querySelector("main") || document.body;
  const visible = (el) => {
    const rect = el.getBoundingClientRect();
    const style = getComputedStyle(el);
    return rect.width > 0 && rect.height > 0 && style.visibility !== "hidden" && style.display !== "none";
  };
  const texts = [];
  const walker = document.createTreeWalker(main, NodeFilter.SHOW_TEXT);
  let node;
  while ((node = walker.nextNode())) {
    const text = (node.textContent || "").trim();
    const parent = node.parentElement;
    if (!text || !parent || !visible(parent) || parent.closest(".sr-only")) continue;
    texts.push(text);
  }
  const classes = new Set();
  main.querySelectorAll("*").forEach((el) => {
    if (!visible(el)) return;
    const value = el.className;
    if (typeof value === "string" && value.trim()) value.split(/\s+/).forEach((name) => classes.add(name));
  });
  const counts = new Map();
  texts.forEach((text) => counts.set(text, (counts.get(text) || 0) + 1));
  return {
    textChars: texts.join(" ").length,
    textNodes: texts.length,
    buttons: main.querySelectorAll("button").length,
    headings: main.querySelectorAll("h1,h2,h3,h4").length,
    sections: main.querySelectorAll("section").length,
    badges: main.querySelectorAll('[class*="badge"]').length,
    statePanels: main.querySelectorAll(".state-panel").length,
    noiseClasses: [...classes].filter((name) => /hint|note|meta|sub$|desc|help|tip|legend|caption/i.test(name)),
    duplicateTexts: [...counts.entries()]
      .filter(([, count]) => count > 1)
      .sort((a, b) => b[1] - a[1])
      .slice(0, 8),
    scrollHeight: main.scrollHeight,
    clientHeight: main.clientHeight,
    overflowX: document.documentElement.scrollWidth - window.innerWidth,
    crash: Boolean(document.querySelector(".crash")),
  };
}

const areas = await page.evaluate(() =>
  Array.from(document.querySelectorAll("button.nav-item")).map((el) => el.getAttribute("title")),
);

const rows = [];
for (const area of areas) {
  if (onlyArea && area !== onlyArea) continue;
  await page.evaluate((title) => {
    const button = Array.from(document.querySelectorAll("button.nav-item")).find(
      (el) => el.getAttribute("title") === title,
    );
    button?.click();
  }, area);
  await page.waitForTimeout(700);
  rows.push({ area, ...(await page.evaluate(measure)) });
}

console.log(JSON.stringify({ theme, width, height, rows }, null, 1));
await browser.close();
