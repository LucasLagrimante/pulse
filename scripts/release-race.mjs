#!/usr/bin/env node
// Tradução de `decideMainPush` para o `release.yml`:
//
//   node scripts/release-race.mjs --base <sha> --remote <sha>
//
// Imprime `push` ou `skip` em uma linha (o que o passo do workflow lê) e a
// razão em stderr, que fica no log sem contaminar o valor capturado.
import { decideMainPush } from "./lib/release-race.mjs";

function argValue(name) {
  const index = process.argv.indexOf(name);
  return index === -1 ? "" : (process.argv[index + 1] ?? "");
}

const decision = decideMainPush({
  base: argValue("--base"),
  remote: argValue("--remote"),
});
console.error(`release-race: ${decision.reason}`);
console.log(decision.action);
