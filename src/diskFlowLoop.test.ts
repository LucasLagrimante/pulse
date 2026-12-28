import { describe, expect, it } from "vitest";
import { shouldAnimateFlow } from "./diskFlowLoop";

const base = { reducedMotion: false, documentHidden: false, isForeground: true };

describe("shouldAnimateFlow", () => {
  it("anima com o documento visível e a janela em primeiro plano", () => {
    expect(shouldAnimateFlow(base)).toBe(true);
  });

  it("para com a janela visível mas atrás de outra", () => {
    expect(shouldAnimateFlow({ ...base, isForeground: false })).toBe(false);
  });

  it("para com o documento oculto", () => {
    expect(shouldAnimateFlow({ ...base, documentHidden: true })).toBe(false);
  });

  it("para com movimento reduzido", () => {
    expect(shouldAnimateFlow({ ...base, reducedMotion: true })).toBe(false);
  });

  it("para quando oculto mesmo sem sinal de primeiro plano", () => {
    expect(shouldAnimateFlow({ ...base, isForeground: null, documentHidden: true })).toBe(false);
  });

  it("mantém o comportamento antigo sem sinal de primeiro plano (null/undefined)", () => {
    expect(shouldAnimateFlow({ ...base, isForeground: null })).toBe(true);
    expect(shouldAnimateFlow({ ...base, isForeground: undefined })).toBe(true);
  });
});
