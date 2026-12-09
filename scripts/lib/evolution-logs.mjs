/**
 * Regras de higiene dos logs do ciclo de evolução, isoladas do CLI para poderem
 * ser testadas (`scripts/lib/evolution-logs.test.mjs`).
 *
 * `backlog.md` é append-only e vive com `merge=union`: o Git soma os dois lados
 * sem conflitar, mas se o último texto de um lado não termina em `\n` o bullet
 * seguinte entra colado no fim da linha anterior. Duas formas aparecem na prática:
 * texto terminando em `...lista nova.` e o caso em que a linha colada começa com
 * `- **`, que um guard `startsWith("- **")` deixa passar.
 */

const BULLET = /^- \*\*(\d{4}-\d{2}-\d{2}) · (.{0,70})/;
const BULLET_EM_QUALQUER_LUGAR = /- \*\*\d{4}-\d{2}-\d{2} · /g;

/**
 * @param {string[]} linhas linhas do backlog (já separadas por `\n`)
 * @param {string} arquivo caminho usado nas mensagens
 * @returns {{ descobertas: Map<string, number>, problemas: string[] }}
 */
export function analisarBacklog(linhas, arquivo = "docs/evolution/backlog.md") {
  const descobertas = new Map();
  const problemas = [];

  linhas.forEach((linha, i) => {
    // Um bullet legítimo tem uma única ocorrência, em index 0. Colagem produz duas
    // formas: uma ocorrência depois do index 0 (bullet colado em texto) ou duas
    // ocorrências na mesma linha (bullet colado em bullet — `match` devolveria o
    // index 0 e esconderia o defeito).
    const ocorrencias = [...linha.matchAll(BULLET_EM_QUALQUER_LUGAR)];
    if (ocorrencias.length > 1 || (ocorrencias.length === 1 && ocorrencias[0].index > 0)) {
      problemas.push(
        `${arquivo}:${i + 1} bullet colado no fim da linha anterior (merge union sem newline) — separe em duas linhas`,
      );
    }

    const m = linha.match(BULLET);
    if (!m) return;
    const chave = `${m[1]} · ${m[2]}`;
    if (descobertas.has(chave)) {
      problemas.push(
        `${arquivo}:${i + 1} bullet repetido (já em :${descobertas.get(chave)}) — merge union duplicou texto?`,
      );
    } else {
      descobertas.set(chave, i + 1);
    }
  });

  return { descobertas, problemas };
}
