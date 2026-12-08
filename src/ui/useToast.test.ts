import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { useToast } from "./useToast";

describe("useToast", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("fecha sozinho depois do prazo e zera o timer", () => {
    const { result } = renderHook(() => useToast());

    act(() => {
      result.current.showToast("success", "Dados atualizados com sucesso", 2500);
    });
    expect(result.current.toast).toEqual({ type: "success", message: "Dados atualizados com sucesso" });

    act(() => {
      vi.advanceTimersByTime(2499);
    });
    expect(result.current.toast).not.toBeNull();

    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(result.current.toast).toBeNull();
  });

  it("descarta o timer anterior quando um toast novo chega", () => {
    const { result } = renderHook(() => useToast());

    act(() => {
      result.current.showToast("info", "Primeiro aviso", 2000);
    });
    act(() => {
      vi.advanceTimersByTime(1500);
    });

    act(() => {
      result.current.showToast("success", "Segundo aviso", 2000);
    });
    act(() => {
      // 2100 ms desde o primeiro toast: se o timer antigo tivesse sobrevivido, ele fecharia agora.
      vi.advanceTimersByTime(600);
    });
    expect(result.current.toast).toEqual({ type: "success", message: "Segundo aviso" });

    act(() => {
      vi.advanceTimersByTime(1400);
    });
    expect(result.current.toast).toBeNull();
  });

  it("limpa o timer pendente no unmount, sem deixar callback órfão", () => {
    const { result, unmount } = renderHook(() => useToast());

    act(() => {
      result.current.showToast("success", "Arquivos recentes atualizados", 2000);
    });
    const timersBeforeUnmount = vi.getTimerCount();
    expect(timersBeforeUnmount).toBeGreaterThan(0);

    unmount();

    // O timer do auto-dismiss é o único que este hook agenda: sobrar um dele é o que fazia o
    // jsdom derrubar o CI com "window is not defined" depois do fim do teste.
    expect(vi.getTimerCount()).toBe(timersBeforeUnmount - 1);
  });

  it("dismiss manual também cancela o auto-dismiss", () => {
    const { result } = renderHook(() => useToast());

    act(() => {
      result.current.showToast("info", "Relatório JSON copiado", 2200);
    });
    expect(vi.getTimerCount()).toBe(1);

    act(() => {
      result.current.dismissToast();
    });
    expect(result.current.toast).toBeNull();
    expect(vi.getTimerCount()).toBe(0);

    act(() => {
      vi.advanceTimersByTime(5000);
    });
    expect(result.current.toast).toBeNull();
  });
});
