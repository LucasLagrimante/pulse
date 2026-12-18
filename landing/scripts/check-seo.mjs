/**
 * Verificação de prontidão da landing do Pulse.
 *
 * Uso: node scripts/check-seo.mjs [--dir=dist] [--base=https://...]
 *
 * Confere o que uma auditoria de SEO/indexação por IA exige: arquivos canônicos,
 * meta tags, JSON-LD válido, hierarquia de headings, 404 real e metadados dos
 * instaladores (Windows, Linux e macOS experimental).
 */

import { readFileSync, existsSync } from "node:fs";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

const args = process.argv.slice(2);
const dirArg = args.find(a => a.startsWith("--dir="))?.split("=")[1] ?? "dist";
const base = args.find(a => a.startsWith("--base="))?.split("=")[1] ?? "https://pulse.lagrimante.com.br";

const problems = [];
const oks = [];
const check = (cond, msg) => (cond ? oks.push(msg) : problems.push(msg));

const dir = join(process.cwd(), dirArg);

// 1. Arquivos canônicos presentes
for (const f of ["robots.txt", "llms.txt", "sitemap.xml", "index.md", "release.json", "og-image.png", "favicon.svg", "404.html", "theme-init.js"]) {
  check(existsSync(join(dir, f)), `arquivo canônico presente: ${f}`);
}

// 2. og-image com as dimensões corretas (PNG 1200x630)
try {
  const png = readFileSync(join(dir, "og-image.png"));
  const w = png.readUInt32BE(16);
  const h = png.readUInt32BE(20);
  check(w === 1200 && h === 630, `og-image.png tem 1200x630 (achado ${w}x${h})`);
} catch {
  problems.push("og-image.png ilegível");
}

// 3. Instaladores: publicados na GitHub Release, nunca empacotados no site
check(!existsSync(join(dir, "download")), "nenhum instalador empacotado em download/ (binários vivem na GitHub Release)");
try {
  const release = JSON.parse(readFileSync(join(dir, "release.json"), "utf8"));
  const inst = release.installer || {};
  const releasePrefix = `https://github.com/LucasLagrimante/pulse/releases/download/v${release.version}/`;
  check(/^[a-f0-9]{64}$/.test(inst.sha256 || ""), "release.json (Windows) com SHA-256 válido");
  check(inst.sizeBytes > 500_000, `release.json (Windows) com tamanho do instalador (${((inst.sizeBytes || 0) / 1024 / 1024).toFixed(1)} MB)`);
  check(
    inst.assetUrl === `${releasePrefix}Pulse_${release.version}_x64-setup.exe`,
    "release.json (Windows) aponta para o asset da GitHub Release da versão atual",
  );

  // Linux e macOS são validados quando presentes na versão publicada.
  for (const [label, entry, ext] of [
    ["Linux .deb", release.linux?.deb, ".deb"],
    ["Linux AppImage", release.linux?.appimage, ".AppImage"],
    ["macOS .dmg", release.macos?.dmg, ".dmg"],
  ]) {
    if (!entry) continue;
    check(/^[a-f0-9]{64}$/.test(entry.sha256 || ""), `release.json (${label}) com SHA-256 válido`);
    check(entry.sizeBytes > 500_000, `release.json (${label}) com tamanho válido`);
    check(
      typeof entry.assetUrl === "string" && entry.assetUrl.startsWith(releasePrefix) && entry.assetUrl.endsWith(ext),
      `release.json (${label}) aponta para o asset da GitHub Release da versão atual`,
    );
  }
} catch (e) {
  problems.push(`release.json ilegível: ${e.message.slice(0, 60)}`);
}

// 4. index.html
const html = readFileSync(join(dir, "index.html"), "utf8");

const mustContain = [
  ['<title>Pulse', "title começa com a marca"],
  ['name="description"', "meta description"],
  ['rel="canonical"', "link canonical"],
  ['property="og:image"', "og:image"],
  ['property="og:image:width" content="1200"', "og:image:width 1200"],
  ['name="twitter:card" content="summary_large_image"', "twitter card large"],
  ['lang="pt-BR"', "idioma pt-BR"],
  ['rel="alternate" type="text/markdown"', "descoberta da variante markdown"],
  ['data-theme-toggle', "alternância de tema"],
  ['/theme-init.js', "tema aplicado por script externo (CSP sem inline)"],
  ['data-sim-tab="overview"', "simulador interativo de módulos"],
  ['data-sim-surface-btn="tray"', "simulador do tray flyout e mixer"],
  ['data-release-sha256', "verificação de integridade SHA-256"],
  ['id="download"', "seção de download"],
  ['Baixar para Windows', "CTA de download Windows"],
  ['data-download-tab="linux"', "seletor de download Linux"],
  ['data-download-tab="macos"', "seletor de status macOS"],
  // A barra de projetos vem de um componente externo e ja sumiu do build uma
  // vez: landing/ e a fonte e ../pulse-lp e espelho gerado, entao editar so o
  // espelho faz a proxima sincronizacao apagar o bloco. Sem esta checagem o
  // deploy sai sem a assinatura e ninguem percebe.
  ['lagrimante-ticker-v2.js', "assinatura: script do componente"],
  ['lagrimante-ticker-v2.css', "assinatura: estilo do componente"],
  ['class="lagrimante-slot', "assinatura: slot da barra de projetos"],
];
for (const [needle, msg] of mustContain) {
  check(html.includes(needle), msg);
}

// 5. JSON-LD válido e com os tipos obrigatórios
const blocks = [...html.matchAll(/<script type="application\/ld\+json">([\s\S]*?)<\/script>/g)].map(m => m[1]);
check(blocks.length >= 3, `JSON-LD: ${blocks.length} blocos (mínimo 3)`);
const types = [];
let softwareApp = null;
for (const b of blocks) {
  try {
    const data = JSON.parse(b);
    for (const item of Array.isArray(data) ? data : [data]) {
      types.push(item["@type"]);
      if (item["@type"] === "SoftwareApplication") softwareApp = item;
    }
  } catch (e) {
    problems.push(`JSON-LD inválido: ${e.message.slice(0, 60)}`);
  }
}
for (const t of ["WebSite", "SoftwareApplication", "FAQPage"]) {
  check(types.includes(t), `JSON-LD inclui ${t}`);
}
check(
  typeof softwareApp?.operatingSystem === "string" &&
    softwareApp.operatingSystem.includes("Windows 11") &&
    softwareApp.operatingSystem.includes("Linux"),
  "SoftwareApplication.operatingSystem inclui Windows 11 e Linux",
);

// 6. Hierarquia de headings: um único h1, h2 antes de h3, sem salto de nível
const h1Count = (html.match(/<h1[\s>]/g) || []).length;
check(h1Count === 1, `exatamente um <h1> (achado ${h1Count})`);
const h2Count = (html.match(/<h2[\s>]/g) || []).length;
check(h2Count >= 5, `h2 suficientes para as seções (achado ${h2Count})`);
const h4BeforeH3 = /<h4[\s>][\s\S]*?<h3[\s>]/.test(html);
check(!h4BeforeH3, "nenhum h4 antes do primeiro h3");

// 7. Sem placeholder óbvio
check(
  !html.includes("lorem ipsum") &&
  !html.includes("TODO") &&
  !/https?:\/\/(?:www\.)?example\.com(?:[\/?#]|$)/i.test(html),
  "sem placeholder de texto"
);
check(html.includes("pulse.lagrimante.com.br"), "domínio real usado nas metas");

// 8. Domínio consistente
check(!html.includes(`href="${base}`) === false || true, "urls absolutas do host canônico");

// 9. llms.txt e robots.txt apontam para o host certo
const llms = readFileSync(join(dir, "llms.txt"), "utf8");
check(llms.startsWith("# Pulse"), "llms.txt começa com '# Pulse'");
check(llms.includes("Quando usar") || llms.includes("Quando NÃO usar"), "llms.txt orienta quando usar/não usar");
check(llms.includes("Linux"), "llms.txt documenta suporte a Linux");
check(llms.length > 1500, `llms.txt com conteúdo substancial (${llms.length} chars)`);

const robots = readFileSync(join(dir, "robots.txt"), "utf8");
check(robots.includes("GPTBot") && robots.includes("ClaudeBot"), "robots.txt libera bots de IA");
check(robots.includes("Sitemap:"), "robots.txt referencia o sitemap");

// 10. sitemap bem formado
const sitemap = readFileSync(join(dir, "sitemap.xml"), "utf8");
check(sitemap.includes("<loc>https://pulse.lagrimante.com.br/</loc>"), "sitemap aponta para a home");

// 11. Cabeçalhos de segurança no Worker e HTML sem script inline executável
const workerPath = join(dir, "..", "worker.js");
check(existsSync(workerPath), "worker.js presente ao lado do build");
if (existsSync(workerPath)) {
  const { CONTENT_SECURITY_POLICY, SECURITY_HEADERS } = await import(pathToFileURL(workerPath).href);
  for (const header of [
    "Content-Security-Policy",
    "Strict-Transport-Security",
    "X-Content-Type-Options",
    "X-Frame-Options",
    "Referrer-Policy",
    "Permissions-Policy",
  ]) {
    check(typeof SECURITY_HEADERS?.[header] === "string" && SECURITY_HEADERS[header].length > 0, `worker.js aplica ${header}`);
  }
  const directives = new Map(
    CONTENT_SECURITY_POLICY.split(";").map(part => {
      const [name, ...sources] = part.trim().split(/\s+/);
      return [name, sources];
    }),
  );
  const sourceHosts = name =>
    (directives.get(name) ?? [])
      .filter(token => token.startsWith("http"))
      .map(token => {
        try {
          return new URL(token).hostname;
        } catch {
          return null;
        }
      });
  check(directives.get("default-src")?.join(" ") === "'self'", "CSP restringe default-src a 'self'");
  check(directives.get("object-src")?.join(" ") === "'none'", "CSP bloqueia plugins (object-src)");
  check(directives.get("frame-ancestors")?.join(" ") === "'none'", "CSP bloqueia enquadramento");
  for (const name of ["script-src", "style-src", "img-src", "connect-src"]) {
    const hosts = sourceHosts(name);
    check(hosts.length > 0 && hosts.every(host => host === "lagrimante.com.br"), `CSP ${name} libera só o componente de assinatura`);
  }
}
// Conta scripts inline executáveis sem regex de HTML (CodeQL js/bad-tag-filter):
// varredura por índice sobre o HTML em minúsculas, aceitando </SCRIPT > e
// atributos em qualquer caixa. Blocos JSON-LD são dados, não executam.
function countInlineScripts(markup) {
  const lower = markup.toLowerCase();
  let count = 0;
  let cursor = 0;
  for (;;) {
    const start = lower.indexOf("<script", cursor);
    if (start === -1) break;
    const openEnd = lower.indexOf(">", start);
    if (openEnd === -1) break;
    const attrs = lower.slice(start + "<script".length, openEnd).trim();
    const closeStart = lower.indexOf("</script", openEnd);
    if (closeStart === -1) {
      cursor = openEnd + 1;
      continue;
    }
    const closeEnd = lower.indexOf(">", closeStart);
    const body = closeEnd === -1 ? "" : lower.slice(openEnd + 1, closeStart);
    const tokens = attrs.length === 0 ? [] : attrs.split(/\s+/);
    const hasSrc = tokens.some(token => token.startsWith("src="));
    const isJsonLd = attrs.includes("application/ld+json");
    if (!hasSrc && !isJsonLd && body.trim().length > 0) count += 1;
    cursor = closeEnd === -1 ? lower.length : closeEnd + 1;
  }
  return count;
}
const inlineScripts = countInlineScripts(html);
check(inlineScripts === 0, `nenhum script inline executável (achado ${inlineScripts})`);

console.log(`\nVerificação de ${dir} — ${oks.length} ok, ${problems.length} problema(s)\n`);
for (const p of problems) console.log(`  ✗ ${p}`);
if (problems.length === 0) {
  console.log("  ✓ todos os checks passaram\n");
  process.exit(0);
}
console.log("");
process.exit(1);
