#!/usr/bin/env node
/**
 * Gate dos logs do ciclo de evolução.
 *
 * Desde a migração para "arquivo por rodada" não existe mais arquivo compartilhado
 * que cada PR apenda — era isso que fazia todo PR de evolução nascer `CONFLICTING`
 * (o GitHub não aplica `merge=union` no cálculo de mergeabilidade). Layout:
 *
 * - `docs/evolution/metrics/<at>-<commit>.json` — uma amostra por arquivo;
 * - `docs/evolution/discoveries/<data>-<slug>.md` — uma descoberta por arquivo;
 * - `docs/evolution/backlog.md` — só a fila (P0/P1/P2).
 *
 * Regras conferidas aqui:
 * - amostra: JSON válido, campo `at`, nome `<at>-<commit>.json`, sem `at` repetido;
 * - descoberta: nome `<data>-<slug>.md`, primeira linha `- **data · …`, sem repetida;
 * - backlog: sem a seção `## Descobertas` de volta e sem bullet colado.
 *
 * Uso:
 *   node scripts/check-evolution-logs.mjs         # valida (exit 1 = gate vermelho)
 *   node scripts/check-evolution-logs.mjs --fix   # legacy: reordena metrics.jsonl se ele existir
 */
import { existsSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { analisarBacklog, analisarDiscoveries, analisarMetrics } from "./lib/evolution-logs.mjs";

const RAIZ = "docs/evolution";
const METRICS_DIR = join(RAIZ, "metrics");
const DISCOVERIES_DIR = join(RAIZ, "discoveries");
const METRICS_LEGADO = join(RAIZ, "metrics.jsonl");
const BACKLOG = join(RAIZ, "backlog.md");
const corrigir = process.argv.includes("--fix");

const problemas = [];

function lerPasta(pasta, extensao) {
  if (!existsSync(pasta)) return [];
  return readdirSync(pasta)
    .filter((nome) => nome.endsWith(extensao))
    .sort()
    .map((nome) => ({ nome, conteudo: readFileSync(join(pasta, nome), "utf8") }));
}

// ---------- amostras
const amostras = lerPasta(METRICS_DIR, ".json");
const metrics = analisarMetrics(amostras);
problemas.push(...metrics.problemas);

if (!amostras.length) {
  problemas.push(`${METRICS_DIR}: nenhuma amostra (formato novo) — migração aplicada?`);
}

// ---------- legado: metrics.jsonl ainda no repo (transição)
if (existsSync(METRICS_LEGADO)) {
  const texto = readFileSync(METRICS_LEGADO, "utf8");
  const linhas = texto.split("\n").filter((l) => l.trim());
  let registros;
  try {
    registros = linhas.map((linha) => ({ at: JSON.parse(linha).at, linha }));
  } catch {
    problemas.push(`${METRICS_LEGADO}: tem linha que não é JSON válido`);
    registros = null;
  }
  if (registros) {
    const ordenado = registros.every((r, i) => i === 0 || registros[i - 1].at <= r.at);
    if (!ordenado) {
      if (corrigir) {
        registros.sort((a, b) => (a.at < b.at ? -1 : a.at > b.at ? 1 : 0));
        writeFileSync(METRICS_LEGADO, registros.map((r) => r.linha).join("\n") + "\n");
        console.log(`${METRICS_LEGADO}: reordenado por at (${registros.length} amostras)`);
      } else {
        problemas.push(`${METRICS_LEGADO}: série fora de ordem por at (arquivo legado)`);
      }
    }
  }
}

// ---------- descobertas
const descobertas = lerPasta(DISCOVERIES_DIR, ".md");
const discoveries = analisarDiscoveries(descobertas);
problemas.push(...discoveries.problemas);

if (!descobertas.length) {
  problemas.push(`${DISCOVERIES_DIR}: nenhuma descoberta (formato novo) — migração aplicada?`);
}

// ---------- fila
if (!existsSync(BACKLOG)) {
  problemas.push(`${BACKLOG}: não existe`);
} else {
  const { problemas: problemasBacklog } = analisarBacklog(readFileSync(BACKLOG, "utf8").split("\n"), BACKLOG);
  problemas.push(...problemasBacklog);
}

if (problemas.length) {
  console.error("logs do ciclo de evolução inconsistentes:\n- " + problemas.join("\n- "));
  process.exit(1);
}

console.log(
  `logs ok: ${amostras.length} amostras (última ${metrics.ultima ?? "—"}), ` +
    `${discoveries.total} descobertas, fila em backlog.md`,
);
