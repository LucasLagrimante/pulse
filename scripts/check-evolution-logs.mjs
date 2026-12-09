#!/usr/bin/env node
/**
 * Confere os logs do ciclo de evolução (P0 — higiene de PR).
 *
 * `docs/evolution/metrics.jsonl` e `docs/evolution/backlog.md` são append-only e
 * cada rodada abre um PR: com `merge=union` no `.gitattributes` o Git soma os dois
 * lados em vez de conflitar. O preço é que a ordem passa a ser responsabilidade do
 * repositório — este script é o gate.
 *
 * Regras:
 * - toda linha de `metrics.jsonl` é JSON válido e a série é ascendente por `at`;
 * - nenhum bullet de descoberta repetido em `backlog.md` (union mal resolvido
 *   duplica a mesma linha; um conflito de edição real juntaria dois textos).
 *
 * Uso:
 *   node scripts/check-evolution-logs.mjs         # valida (exit 1 = gate vermelho)
 *   node scripts/check-evolution-logs.mjs --fix   # reordena metrics.jsonl por `at`
 */
import { readFileSync, writeFileSync } from "node:fs";

const METRICS = "docs/evolution/metrics.jsonl";
const BACKLOG = "docs/evolution/backlog.md";
const corrigir = process.argv.includes("--fix");

const problemas = [];

const linhas = readFileSync(METRICS, "utf8")
  .split("\n")
  .map((l, i) => ({ linha: l, numero: i + 1 }))
  .filter(({ linha }) => linha.trim());

// Append sem newline final cola a linha nova na última e corrompe o JSONL — foi o
// que aconteceu antes deste gate existir. Exigir o \n final evita a classe inteira.
if (!readFileSync(METRICS, "utf8").endsWith("\n")) {
  problemas.push(`${METRICS}: não termina com newline (append com \`>>\` corrompe a última linha)`);
}

const registros = [];
for (const { linha, numero } of linhas) {
  try {
    registros.push({ at: JSON.parse(linha).at, linha });
  } catch {
    problemas.push(`${METRICS}:${numero} não é JSON válido`);
  }
}

const ordenado = registros.every((r, i) => i === 0 || registros[i - 1].at <= r.at);
if (!ordenado) {
  if (corrigir) {
    registros.sort((a, b) => (a.at < b.at ? -1 : a.at > b.at ? 1 : 0));
    writeFileSync(METRICS, registros.map((r) => r.linha).join("\n") + "\n");
    console.log(`${METRICS}: reordenado por at (${registros.length} amostras)`);
  } else {
    problemas.push(`${METRICS}: série fora de ordem por at — rode \`npm run verify:logs -- --fix\``);
  }
}

const backlog = readFileSync(BACKLOG, "utf8");
const vistos = new Map();
backlog.split("\n").forEach((linha, i) => {
  // `union` concatena os dois lados: se o último bullet do nosso lado não terminar em
  // newline, o bullet seguinte entra colado no fim da mesma linha e nenhuma regra que
  // exija `^- ` o enxerga. Caso real: backlog.md:313 do PR #57 (P0-5 + P2-5 na mesma linha).
  if (!linha.startsWith("- **") && /- \*\*\d{4}-\d{2}-\d{2} · /.test(linha)) {
    problemas.push(
      `${BACKLOG}:${i + 1} bullet colado no fim da linha anterior (merge union sem newline) — separe em duas linhas`,
    );
  }
  const m = linha.match(/^- \*\*(\d{4}-\d{2}-\d{2}) · (.{0,70})/);
  if (!m) return;
  const chave = `${m[1]} · ${m[2]}`;
  if (vistos.has(chave)) {
    problemas.push(`${BACKLOG}:${i + 1} bullet repetido (já em :${vistos.get(chave)}) — merge union duplicou texto?`);
  } else {
    vistos.set(chave, i + 1);
  }
});

if (problemas.length) {
  console.error("logs do ciclo de evolução inconsistentes:\n- " + problemas.join("\n- "));
  process.exit(1);
}

console.log(
  `logs ok: ${registros.length} amostras (última ${registros.at(-1)?.at ?? "—"}), ${vistos.size} descobertas no backlog`,
);
