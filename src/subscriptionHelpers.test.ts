import { describe, expect, it } from "vitest";
import { quotaSampleAgeMs, type ProviderUsage } from "./subscriptionHelpers";

function provider(id: string, sampledAtUnixMs?: number | null): ProviderUsage {
  return {
    id,
    provider: id,
    subtitle: id,
    status: "available",
    windows: [{ id: "session", label: "Sessão", remainingPercent: 50 }],
    sampledAtUnixMs,
    source: "teste",
  };
}

describe("quotaSampleAgeMs", () => {
  it("usa a amostra mais recente entre os provedores", () => {
    const now = 10_000_000;
    const age = quotaSampleAgeMs([provider("claude", now - 5_400_000), provider("codex", now - 60_000)], now);
    expect(age).toBe(60_000);
  });

  it("ignora provedor sem horário confirmado", () => {
    const now = 10_000_000;
    expect(quotaSampleAgeMs([provider("claude", null), provider("codex", undefined)], now)).toBeNull();
  });

  it("nunca devolve idade negativa quando o relógio do provedor está adiantado", () => {
    const now = 10_000_000;
    expect(quotaSampleAgeMs([provider("claude", now + 30_000)], now)).toBe(0);
  });

  it("devolve nulo para lista vazia", () => {
    expect(quotaSampleAgeMs([], 10_000_000)).toBeNull();
  });
});
