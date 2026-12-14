// Corrida entre dois merges na `main` durante o build do instalador (~20 min).
//
// `scripts/release.mjs plan` recusa release quando `HEAD` não é o topo de
// `origin/main` **no momento da decisão**, mas o build Windows leva ~20 min: se
// outro merge entra nesse intervalo, o run antigo chega ao push com a `main` já
// andada. O push falha, e o vermelho é falso — quem publica é o run do merge
// mais novo. Três releases por dia produzem pelo menos uma corrida por dia, e
// vermelho que não publicou nada ensina o time a ignorar vermelho.
//
// A regra é função pura (comparação de SHA); o `release.yml` só traduz a
// decisão e o texto do workflow é verificado em `release-race.test.mjs`.

const SHA_MIN_PREFIX = 7;

/** Normaliza um SHA: trim + minúsculas; devolve "" quando não é hex de 7–40. */
export function normalizeSha(value) {
  if (typeof value !== "string") return "";
  const trimmed = value.trim().toLowerCase();
  return /^[0-9a-f]{7,40}$/.test(trimmed) ? trimmed : "";
}

/** Dois SHAs (completo × abreviado) apontam para o mesmo commit? */
export function sameCommit(a, b) {
  const left = normalizeSha(a);
  const right = normalizeSha(b);
  if (!left || !right) return false;
  if (left === right) return true;
  const [shorter, longer] = left.length <= right.length ? [left, right] : [right, left];
  return shorter.length >= SHA_MIN_PREFIX && longer.startsWith(shorter);
}

/**
 * Decide o fim do build quando o instalador já está pronto.
 *
 * - `skip`: a `main` andou desde o commit compilado → não commita, não tagueia
 *   e o run termina **verde** com aviso; o run do merge mais novo publica.
 * - `push`: ou a `main` parou no commit compilado, ou não há SHA confiável para
 *   comparar — nesse caso quem decide é o `git push`, nunca um palpite.
 *
 * A distinção que importa é "andou" × "recusado": recusa de permissão, ruleset
 * ou rede continua sendo falha e tem de aparecer vermelha.
 */
export function decideMainPush({ base, remote } = {}) {
  if (!normalizeSha(base) || !normalizeSha(remote)) {
    return { action: "push", reason: "SHA ausente ou inválido: o push decide" };
  }
  if (sameCommit(base, remote)) {
    return { action: "push", reason: "a main não andou desde o commit compilado" };
  }
  return {
    action: "skip",
    reason: "a main andou durante o build; o run do merge mais novo publica",
  };
}

/**
 * Varredura do `release.yml`: a checagem de corrida tem de vir **antes** do
 * push da versão e da criação da tag, e a publicação na Release não pode rodar
 * só porque o plano pediu release — sem a tag criada não há o que publicar.
 */
export function workflowRaceProblems(text) {
  if (typeof text !== "string" || !text.trim()) return ["workflow vazio"];
  const problems = [];
  const check = text.indexOf("scripts/release-race.mjs");
  const push = text.indexOf('git push origin "HEAD:main"');
  const tag = text.indexOf("git tag -a");
  if (check === -1) {
    problems.push("release.yml não confere a corrida na main antes do push (scripts/release-race.mjs)");
  } else {
    if (push !== -1 && check > push) problems.push("a checagem de corrida está depois do push da versão");
    if (tag !== -1 && check > tag) problems.push("a checagem de corrida está depois da criação da tag");
  }
  if (!text.includes("steps.version.outputs.tagged == 'true'")) {
    problems.push("a publicação na Release não exige a tag criada pelo passo de versão");
  }
  if (!text.includes("needs.build-sign-publish.outputs.tagged == 'true'")) {
    problems.push("build-linux não exige a tag criada (checkout de tag inexistente na corrida)");
  }
  return problems;
}

