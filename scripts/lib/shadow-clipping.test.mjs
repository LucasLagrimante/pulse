import { describe, expect, it } from "vitest";
import {
  MIN_RESERVE_PX,
  SLACK_PX,
  clipContainer,
  clipMargin,
  evaluateNeighborhood,
  numbersOf,
  screenVerdict,
  shadowReserve,
  splitShadowList,
  stripFunctions,
  summarizeScreens,
} from "./shadow-clipping.mjs";

const RAISED = "8px 8px 18px #0e1013, -8px -8px 18px #22262d"; // --neu-shadow-raised: 8 + 18 = 26
const RAISED_SM = "4px 4px 10px #0e1013, -4px -4px 10px #22262d"; // raised-sm: 4 + 10 = 14

describe("shadow-clipping", () => {
  it("lê a reserva como |offset| + blur e ignora bisel inset", () => {
    expect(MIN_RESERVE_PX).toBe(4);
    expect(SLACK_PX).toBe(2);
    expect(shadowReserve(RAISED)).toBe(26);
    expect(shadowReserve(RAISED_SM)).toBe(14);
    expect(shadowReserve("inset 0 1px 0 rgba(255, 255, 255, 0.08)")).toBeNull();
    expect(shadowReserve("none")).toBeNull();
    expect(shadowReserve("")).toBeNull();
  });

  it("não confunde a cor da sombra com camadas extras", () => {
    expect(splitShadowList("rgba(0, 0, 0, 0.4) 0 2px 6px, inset 0 1px 0 #fff")).toHaveLength(2);
    expect(stripFunctions("rgba(0, 0, 0, 0.4) 8px 18px 18px").trim()).toBe("8px 18px 18px");
    expect(numbersOf("8px 18px 18px")).toEqual([8, 18, 18]);
    expect(numbersOf("0 0")).toEqual([0, 0]);
  });

  it("soma spread e pega a maior camada projetada", () => {
    expect(shadowReserve("0 2px 4px 0 rgba(0,0,0,.2), 0 24px 60px 6px rgba(0,0,0,.35)")).toBe(90);
    expect(shadowReserve("0 0 0 1px rgba(0,0,0,.2)")).toBeNull(); // anel de borda, não profundidade
  });

  it("CONTROLE NEGATIVO: sombra raised em container que corta sem padding é acusada", () => {
    const style = { overflow: "hidden" };
    const clipped = evaluateNeighborhood({ gaps: { top: 6, bottom: 6, left: 6, right: 6 }, reserve: 26, style });
    expect(clipped.clipped).toBe(true);
    expect(clipped.sides.sort()).toEqual(["bottom", "left", "right", "top"]);
    // e o mesmo filho com reserva coberta por padding passa limpo
    const clean = evaluateNeighborhood({ gaps: { top: 26, bottom: 26, left: 26, right: 26 }, reserve: 26, style });
    expect(clean.clipped).toBe(false);
    expect(clean.sides).toEqual([]);
  });

  it("a folga de 2px é o limite: 24px cobre reserva de 26, 23px não", () => {
    const style = { overflow: "hidden" };
    const gaps = (gap) => ({ top: gap, bottom: gap, left: gap, right: gap });
    expect(evaluateNeighborhood({ gaps: gaps(24), reserve: 26, style }).clipped).toBe(false);
    expect(evaluateNeighborhood({ gaps: gaps(23), reserve: 26, style }).clipped).toBe(true);
  });

  it("eixo que rola não conta como corte, o outro eixo continua contando", () => {
    const style = { overflowX: "hidden", overflowY: "auto" };
    const onlyVertical = evaluateNeighborhood({
      gaps: { top: 4, bottom: 4, left: 30, right: 30 },
      reserve: 26,
      style,
    });
    expect(onlyVertical.clipped).toBe(false);
    const horizontal = evaluateNeighborhood({
      gaps: { top: 30, bottom: 30, left: 4, right: 30 },
      reserve: 26,
      style,
    });
    expect(horizontal.clipped).toBe(true);
    expect(horizontal.sides).toEqual(["left"]);
  });

  it("overflow-clip-margin só vale com os dois eixos em clip", () => {
    const both = { overflowX: "clip", overflowY: "clip", overflowClipMargin: "20px" };
    expect(clipMargin(both)).toBe(20);
    expect(clipMargin({ overflowX: "clip", overflowY: "auto", overflowClipMargin: "20px" })).toBe(0);
    // margem de 20 cobre parcialmente: gap 8 + 20 = 28 >= 24 (26 - folga)
    expect(evaluateNeighborhood({ gaps: { top: 8, bottom: 8, left: 8, right: 8 }, reserve: 26, style: both }).clipped).toBe(false);
    const mixed = { overflowX: "hidden", overflowY: "clip", overflowClipMargin: "20px" };
    expect(evaluateNeighborhood({ gaps: { top: 8, bottom: 8, left: 8, right: 8 }, reserve: 26, style: mixed }).clipped).toBe(true);
  });

  it("container que não corta nunca acusa, mesmo com filho maior que ele", () => {
    expect(clipContainer({ overflow: "visible" }).clips).toBe(false);
    expect(
      evaluateNeighborhood({ gaps: { top: 0, bottom: 0, left: 0, right: 0 }, reserve: 26, style: { overflow: "visible" } }).clipped,
    ).toBe(false);
  });

  it("filho que passa da borda é overflow, não sombra cortada", () => {
    const result = evaluateNeighborhood({
      gaps: { top: 10, bottom: -6, left: 10, right: 10 },
      reserve: 26,
      style: { overflow: "hidden" },
    });
    expect(result.overflowing).toBe(true);
    expect(result.clipped).toBe(false);
    expect(result.sides).toEqual([]);
  });

  it("sombra com var() não resolvida é ignorada em vez de virar falso positivo", () => {
    expect(shadowReserve("0 8px 18px var(--neu-shadow-raised)")).toBeNull();
    expect(
      evaluateNeighborhood({ gaps: { top: 2, bottom: 2, left: 2, right: 2 }, reserve: shadowReserve("0 8px 18px var(--x)"), style: { overflow: "hidden" } }).clipped,
    ).toBe(false);
  });

  it("tela que caiu no error boundary ou sem texto invalida a medição", () => {
    expect(screenVerdict({ crash: true, chars: 900 }).valid).toBe(false);
    expect(screenVerdict({ chars: 40 }).valid).toBe(false);
    expect(screenVerdict({ crash: false, chars: 1019 })).toEqual({ valid: true, reason: null });
  });

  it("resumo soma só telas válidas e nomeia as inválidas", () => {
    const summary = summarizeScreens({
      "Visão geral": { clipped: [], overflowing: [], crash: false, chars: 1019 },
      Atividade: { clipped: [{}, {}], overflowing: [], crash: false, chars: 694 },
      Serviços: { clipped: [], overflowing: [], crash: true, chars: 12 },
      Rede: { clipped: [], overflowing: [], crash: false, chars: 30 },
      Cotas: { skip: "aba ausente" },
      fundo: { html: "rgb(24, 27, 32)" },
    });
    expect(summary.clipped).toBe(2);
    expect(summary.screens).toEqual({
      "Visão geral": { clipped: 0, overflowing: 0 },
      Atividade: { clipped: 2, overflowing: 0 },
    });
    expect(summary.invalid.map((item) => item.screen).sort()).toEqual(["Cotas", "Rede", "Serviços"]);
  });
});
