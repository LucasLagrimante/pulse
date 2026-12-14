// Caminho do repositório irmão da landing (`pulse-lp`).
//
// `sync-landing.mjs` espelha `landing/**` em `../pulse-lp`, que é o repositório
// que publica o site. Essa conta (`rootDir/../pulse-lp`) vale no checkout local
// (`~/projects/pulse` → `~/projects/pulse-lp`), mas NÃO no runner: lá o checkout
// do `pulse-lp` feito com `path: pulse-lp` cai em `$GITHUB_WORKSPACE/pulse-lp`,
// um nível ABAIXO do repositório do app. O espelho escrevia numa pasta que não
// existia, `existsSync` era falso, a cópia era pulada em silêncio, o `git add -A`
// no checkout real não via diff e o passo de commit anunciava "Landing já estava
// sincronizada" — verde, sem publicar. Foi assim que as Releases 1.11.4 → 1.11.9
// saíram com sucesso enquanto o site continuava em 1.11.3.
//
// `PULSE_LP_DIR` (env) fixa o caminho real do checkout; `siblingLpMirrorProblem`
// transforma o espelho impossível em falha alta em vez de verde vazio.
import { resolve } from "node:path";

/**
 * Diretório do espelho: `PULSE_LP_DIR` quando definido (absoluto ou relativo à
 * raiz do repo), senão o irmão `../pulse-lp`.
 */
export function resolveSiblingLpDir(rootDir, env = {}) {
  const override = String(env.PULSE_LP_DIR ?? "").trim();
  if (override) return resolve(rootDir, override);
  return resolve(rootDir, "..", "pulse-lp");
}

/**
 * Problema que impede o espelho de usar o diretório (`null` = pode seguir).
 *
 * Só acusa no CI: rodar a sincronização ali sem o repositório irmão significa
 * que nada vai ser publicado e o passo de commit seguinte terminaria verde sem
 * diff. Fora do CI o espelho é opcional (quem só quer atualizar `landing/`).
 */
export function siblingLpMirrorProblem({ dir, exists, ci }) {
  if (exists) return null;
  if (!ci) return null;
  return `espelho da landing não existe em ${dir}; no CI defina PULSE_LP_DIR apontando para o checkout do pulse-lp`;
}
