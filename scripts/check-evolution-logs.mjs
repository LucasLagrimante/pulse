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
 * - `docs/evolution/memory-baseline.jsonl` — baseline de memória/CPU, uma amostra por linha;
 * - `docs/evolution/backlog.md` — só a fila (P0/P1/P2).
 *
 * Regras conferidas aqui:
 * - amostra: JSON válido, campo `at`, nome `<at>-<commit>.json`, sem `at` repetido;
 * - descoberta: nome `<data>-<slug>.md`, primeira linha `- **data · …`, sem repetida;
 * - baseline de memória: JSON válido por linha, `at` único, faixas `min ≤ avg ≤ max`;
 * - backlog: sem a seção `## Descobertas` de volta e sem bullet colado;
 * - o legado `docs/evolution/metrics.jsonl` **não pode existir**: se reaparecer, a
 *   próxima rodada voltou a apendar num arquivo compartilhado e o conflito com a
 *   `main` volta junto.
 *
 * Uso:
 *   node scripts/check-evolution-logs.mjs   # valida (exit 1 = gate vermelho)
 */
import { existsSync, readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { analisarBacklog, analisarDiscoveries, analisarMemoryBaseline, analisarMetrics } from "./lib/evolution-logs.mjs";

const RAIZ = "docs/evolution";
const METRICS_DIR = join(RAIZ, "metrics");
const DISCOVERIES_DIR = join(RAIZ, "discoveries");
const METRICS_LEGADO = join(RAIZ, "metrics.jsonl");
const MEMORY_BASELINE = join(RAIZ, "memory-baseline.jsonl");
const BACKLOG = join(RAIZ, "backlog.md");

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

// ---------- legado proibido: se reaparecer, a rodada voltou a apendar em arquivo único
if (existsSync(METRICS_LEGADO)) {
  problemas.push(
    `${METRICS_LEGADO}: arquivo legado reapareceu — o ciclo grava uma amostra por rodada em ${METRICS_DIR}/ ` +
      "(veja `docs/evolution/metrics.py`); para migrar o conteúdo, rode `node scripts/migrate-evolution-logs.mjs`",
  );
}

// ---------- descobertas
const descobertas = lerPasta(DISCOVERIES_DIR, ".md");
const discoveries = analisarDiscoveries(descobertas);
problemas.push(...discoveries.problemas);

if (!descobertas.length) {
  problemas.push(`${DISCOVERIES_DIR}: nenhuma descoberta (formato novo) — migração aplicada?`);
}

// ---------- baseline de memória (apendado linha por linha: linha quebrada envenena a série)
let memoria = { total: 0, ultima: null };
if (!existsSync(MEMORY_BASELINE)) {
  problemas.push(
    `${MEMORY_BASELINE}: não existe — o baseline de memória é versionado (veja ` +
      "`scripts/mem-baseline.mjs`); sem ele a série de repouso some do histórico",
  );
} else {
  memoria = analisarMemoryBaseline(readFileSync(MEMORY_BASELINE, "utf8"));
  problemas.push(...memoria.problemas);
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
    `${discoveries.total} descobertas, ${memoria.total} amostras de memória ` +
    `(última ${memoria.ultima ?? "—"}), fila em backlog.md`,
);
