#!/usr/bin/env node
/**
 * Migração one-off: tira os dois arquivos append-only do ciclo de evolução do
 * caminho de todo PR.
 *
 * Por quê: cada rodada abria um PR que apendava em `docs/evolution/metrics.jsonl` e
 * em `## Descobertas` do `backlog.md`. O GitHub não aplica `merge=union` no cálculo
 * de mergeabilidade, então todo PR de evolução nascia `CONFLICTING` assim que outro
 * mergeava — resolvíamos à mão dezenas de vezes por dia.
 *
 * Depois desta migração:
 * - `docs/evolution/metrics/<at>-<commit>.json` — uma amostra por arquivo;
 * - `docs/evolution/discoveries/<data>-<slug>.md` — uma descoberta por arquivo;
 * - `backlog.md` fica só com a fila (P0/P1/P2), que só muda quando um item fecha.
 *
 * Uso: node scripts/migrate-evolution-logs.mjs   (idempotente: sai se já migrado)
 */
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

const METRICS = "docs/evolution/metrics.jsonl";
const BACKLOG = "docs/evolution/backlog.md";
const METRICS_DIR = "docs/evolution/metrics";
const DISCOVERIES_DIR = "docs/evolution/discoveries";

if (!existsSync(METRICS) && !existsSync(BACKLOG)) {
  console.log("migração já aplicada (metrics.jsonl e backlog.md não existem)");
  process.exit(0);
}

function slug(texto) {
  return texto
    .normalize("NFD")
    .replace(/[\u0300-\u036f]/g, "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 60)
    .replace(/-+$/g, "");
}

// ---------- metrics.jsonl -> metrics/<at>-<commit>.json
mkdirSync(METRICS_DIR, { recursive: true });
let amostras = 0;
if (existsSync(METRICS)) {
  const linhas = readFileSync(METRICS, "utf8").split("\n").filter((l) => l.trim());
  for (const linha of linhas) {
    const registro = JSON.parse(linha);
    const at = String(registro.at).replace(/[:+]/g, "-");
    const arquivo = join(METRICS_DIR, `${at}-${registro.commit}.json`);
    if (existsSync(arquivo)) continue;
    mkdirSync(dirname(arquivo), { recursive: true });
    writeFileSync(arquivo, JSON.stringify(registro) + "\n");
    amostras += 1;
  }
  rmSync(METRICS);
  console.log(`metrics: ${amostras} amostras em arquivos próprios (${linhas.length} linhas lidas)`);
}

// ---------- backlog.md: extrai "## Descobertas" para discoveries/
mkdirSync(DISCOVERIES_DIR, { recursive: true });
let descobertas = 0;
if (existsSync(BACKLOG)) {
  const linhas = readFileSync(BACKLOG, "utf8").split("\n");
  const inicio = linhas.findIndex((l) => l.trim() === "## Descobertas");
  if (inicio === -1) {
    console.log("backlog: sem seção ## Descobertas (nada a extrair)");
  } else {
    const antes = linhas.slice(0, inicio);
    const depois = linhas.slice(inicio + 1);

    const blocos = [];
    let atual = null;
    for (const linha of depois) {
      if (/^- \*\*\d{4}-\d{2}-\d{2} · /.test(linha)) {
        if (atual) blocos.push(atual);
        atual = [linha];
      } else if (atual) {
        atual.push(linha);
      } else if (linha.trim()) {
        // texto solto antes do primeiro bullet: preserva no backlog
        antes.push(linha);
      }
    }
    if (atual) blocos.push(atual);

    const usados = new Set();
    for (const bloco of blocos) {
      while (bloco.length && !bloco[bloco.length - 1].trim()) bloco.pop();
      // Título pode terminar na mesma linha (`...corte.** O fixture…`) ou quebrar na
      // seguinte (`...tamanho da\n  fonte.** …`) — nos dois casos o bullet começa com
      // `- **data · `, então corta no fechamento do negrito quando ele existir.
      const cab = bloco[0].match(/^- \*\*(\d{4}-\d{2}-\d{2}) · (.+)$/);
      if (!cab) {
        console.warn("bloco sem cabeçalho reconhecível, mantido no backlog:", bloco[0].slice(0, 60));
        antes.push(...bloco, "");
        continue;
      }
      const [, data, resto] = cab;
      const titulo = resto.replace(/\*\*.*$/, "").trim();
      let base = `${data}-${slug(titulo)}`;
      let nome = `${base}.md`;
      let n = 2;
      while (usados.has(nome) || existsSync(join(DISCOVERIES_DIR, nome))) {
        nome = `${base}-${n}.md`;
        n += 1;
      }
      usados.add(nome);
      writeFileSync(join(DISCOVERIES_DIR, nome), bloco.join("\n") + "\n");
      descobertas += 1;
    }

    // remove a seção e o excesso de linhas em branco no fim
    while (antes.length && !antes[antes.length - 1].trim()) antes.pop();
    writeFileSync(BACKLOG, antes.join("\n") + "\n");
    console.log(`backlog: ${descobertas} descobertas em arquivos próprios, seção removida`);
  }
}

console.log("migração concluída");
