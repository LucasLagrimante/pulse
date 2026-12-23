import { getConfig } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { INITIAL_BOOT_MINIMUM_MS } from "../appShared";
import { ASYNC_UTIL_TIMEOUT_MS } from "./setup";

describe("timeout assíncrono dos testes de UI", () => {
  it("está aplicado no Testing Library", () => {
    expect(getConfig().asyncUtilTimeout).toBe(ASYNC_UTIL_TIMEOUT_MS);
  });

  it("espera mais do que o boot mínimo do shell", () => {
    // O padrão do Testing Library (1.000 ms) é menor que INITIAL_BOOT_MINIMUM_MS (1.200 ms):
    // com ele, esperar conteúdo pós-boot falha por construção sob carga (flake do App.shell.test).
    expect(ASYNC_UTIL_TIMEOUT_MS).toBeGreaterThan(INITIAL_BOOT_MINIMUM_MS);
    expect(getConfig().asyncUtilTimeout).toBeGreaterThan(INITIAL_BOOT_MINIMUM_MS);
  });
});
