import "@testing-library/jest-dom/vitest";
import { configure } from "@testing-library/react";

/** O `waitFor`/`findBy` padrão do Testing Library é 1.000 ms, mas o shell só sai do
 *  `.boot-overlay` depois de `INITIAL_BOOT_MINIMUM_MS` (1.200 ms): sob carga paralela o
 *  teste que espera conteúdo pós-boot falha por construção (flake do App.shell.test).
 *  A folga cobre o boot mínimo com margem; `asyncUtilTimeout.test.ts` trava a relação. */
export const ASYNC_UTIL_TIMEOUT_MS = 3000;

configure({ asyncUtilTimeout: ASYNC_UTIL_TIMEOUT_MS });
