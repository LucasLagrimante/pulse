/**
 * Regras de higiene dos logs do ciclo de evolução, isoladas do CLI para poderem
 * ser testadas (`scripts/lib/evolution-logs.test.mjs`).
 *
 * Layout desde a migração (PR "arquivo por rodada"): cada rodada escreve um arquivo
 * próprio, então dois PRs abertos nunca disputam a mesma linha.
 * - `docs/evolution/metrics/<at>-<commit>.json` — uma amostra por arquivo;
 * - `docs/evolution/discoveries/<data>-<slug>.md` — uma descoberta por arquivo;
 * - `docs/evolution/backlog.md` — só a fila (P0/P1/P2); a seção `## Descobertas`
 *   deixou de existir e não pode voltar.
 *
 * O histórico do `backlog.md` veio de merges com `merge=union`, que somam os dois
 * lados sem conflitar: se o último texto de um lado não termina em `\n`, o bullet
 * seguinte entra colado no fim da linha anterior. Duas formas aparecem na prática:
 * texto terminando em `...lista nova.` e a linha colada começando com `- **`.
 */

const BULLET = /^- \*\*(\d{4}-\d{2}-\d{2}) · (.{0,70})/;
const BULLET_EM_QUALQUER_LUGAR = /- \*\*\d{4}-\d{2}-\d{2} · /g;
const NOME_METRICA = /^\d{4}-\d{2}-\d{2}T\d{2}-\d{2}-\d{2}(-03-00)?-[0-9a-f]{7,40}\.json$/;
const NOME_DESCOBERTA = /^(\d{4}-\d{2}-\d{2})-[a-z0-9-]+(-\d+)?\.md$/;
const CABECALHO_DESCOBERTA = /^- \*\*(\d{4}-\d{2}-\d{2}) · /;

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
      problemas.push(`${arquivo}:${i + 1} bullet colado no fim da linha anterior — separe em duas linhas`);
    }

    if (linha.trim() === "## Descobertas") {
      problemas.push(
        `${arquivo}:${i + 1} seção "## Descobertas" voltou — descoberta agora é arquivo em docs/evolution/discoveries/`,
      );
    }

    const m = linha.match(BULLET);
    if (!m) return;
    const chave = `${m[1]} · ${m[2]}`;
    if (descobertas.has(chave)) {
      problemas.push(`${arquivo}:${i + 1} bullet repetido (já em :${descobertas.get(chave)})`);
    } else {
      descobertas.set(chave, i + 1);
    }
  });

  return { descobertas, problemas };
}

/**
 * Valida a pasta de amostras: nome previsível, JSON com `at`, sem `at` repetido.
 * @param {{ nome: string, conteudo: string }[]} arquivos
 * @returns {{ ultima: string|null, problemas: string[] }}
 */
export function analisarMetrics(arquivos, pasta = "docs/evolution/metrics") {
  const problemas = [];
  const vistos = new Map();

  for (const { nome, conteudo } of arquivos) {
    const caminho = `${pasta}/${nome}`;
    if (!NOME_METRICA.test(nome)) {
      problemas.push(`${caminho}: nome fora do padrão <at>-<commit>.json`);
    }
    let registro;
    try {
      registro = JSON.parse(conteudo);
    } catch {
      problemas.push(`${caminho}: não é JSON válido`);
      continue;
    }
    if (typeof registro?.at !== "string" || !registro.at) {
      problemas.push(`${caminho}: falta o campo "at"`);
      continue;
    }
    if (vistos.has(registro.at)) {
      problemas.push(`${caminho}: amostra duplicada de ${registro.at} (já em ${vistos.get(registro.at)})`);
    } else {
      vistos.set(registro.at, caminho);
    }
  }

  const datas = [...vistos.keys()].sort();
  return { ultima: datas.at(-1) ?? null, problemas };
}

/**
 * Valida a pasta de descobertas: nome datado, cabeçalho `- **data · ` e sem bullet colado.
 * @param {{ nome: string, conteudo: string }[]} arquivos
 */
export function analisarDiscoveries(arquivos, pasta = "docs/evolution/discoveries") {
  const problemas = [];
  const vistos = new Map();

  for (const { nome, conteudo } of arquivos) {
    const caminho = `${pasta}/${nome}`;
    const nomeOk = nome.match(NOME_DESCOBERTA);
    if (!nomeOk) problemas.push(`${caminho}: nome fora do padrão <data>-<slug>.md`);

    const primeira = conteudo.split("\n")[0] ?? "";
    const cab = primeira.match(CABECALHO_DESCOBERTA);
    if (!cab) {
      problemas.push(`${caminho}: primeira linha deveria ser "- **AAAA-MM-DD · …"`);
      continue;
    }
    if (nomeOk && nomeOk[1] !== cab[1]) {
      problemas.push(`${caminho}: data do nome (${nomeOk[1]}) ≠ data do cabeçalho (${cab[1]})`);
    }
    const chave = primeira.slice(0, 90);
    if (vistos.has(chave)) {
      problemas.push(`${caminho}: descoberta repetida (mesma de ${vistos.get(chave)})`);
    } else {
      vistos.set(chave, caminho);
    }
    analisarBacklog(conteudo.split("\n"), caminho).problemas.forEach((p) => {
      if (!p.includes("seção")) problemas.push(p);
    });
  }

  return { total: vistos.size, problemas };
}
