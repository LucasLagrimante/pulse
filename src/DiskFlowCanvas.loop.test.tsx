import { act, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { DiskFlowCanvas } from "./DiskFlowCanvas";
import type { DiskFlowGraph } from "./diskFlowModel";

const emptyGraph: DiskFlowGraph = {
  sources: [],
  targets: [],
  links: [],
  totalAccountedBytes: 0,
  reclaimableBytes: 0,
  hasDiskScan: false,
};

const baseProps = {
  graph: emptyGraph,
  sourceAnchors: {},
  targetAnchors: {},
  hoveredSourceId: null,
  hoveredTargetId: null,
  isScanning: false,
};

function canvas2dStub() {
  return {
    setTransform: vi.fn(),
    clearRect: vi.fn(),
    createLinearGradient: vi.fn(() => ({ addColorStop: vi.fn() })),
    beginPath: vi.fn(),
    moveTo: vi.fn(),
    bezierCurveTo: vi.fn(),
    stroke: vi.fn(),
    arc: vi.fn(),
    fill: vi.fn(),
    strokeStyle: "",
    fillStyle: "",
    lineWidth: 1,
  };
}

function setDocumentHidden(hidden: boolean) {
  Object.defineProperty(document, "hidden", { configurable: true, value: hidden });
}

describe("DiskFlowCanvas — laço de render", () => {
  beforeEach(() => {
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(canvas2dStub() as never);
  });

  afterEach(() => {
    vi.restoreAllMocks();
    setDocumentHidden(false);
  });

  it("não agenda frames fora do primeiro plano e retoma quando a janela volta", () => {
    const raf = vi.spyOn(window, "requestAnimationFrame").mockImplementation(() => 1);
    const cancel = vi.spyOn(window, "cancelAnimationFrame").mockImplementation(() => undefined);

    const { rerender } = render(<DiskFlowCanvas {...baseProps} isForeground={false} />);
    expect(raf).not.toHaveBeenCalled();

    rerender(<DiskFlowCanvas {...baseProps} isForeground={true} />);
    expect(raf).toHaveBeenCalledTimes(1);

    rerender(<DiskFlowCanvas {...baseProps} isForeground={false} />);
    expect(cancel).toHaveBeenCalledWith(1);
  });

  it("mantém o laço quando o primeiro plano ainda não foi informado", () => {
    const raf = vi.spyOn(window, "requestAnimationFrame").mockImplementation(() => 1);
    render(<DiskFlowCanvas {...baseProps} />);
    expect(raf).toHaveBeenCalledTimes(1);
  });

  it("para quando o documento fica oculto e volta ao reaparecer", () => {
    const raf = vi.spyOn(window, "requestAnimationFrame").mockImplementation(() => 1);
    const cancel = vi.spyOn(window, "cancelAnimationFrame").mockImplementation(() => undefined);

    render(<DiskFlowCanvas {...baseProps} isForeground={true} />);
    expect(raf).toHaveBeenCalledTimes(1);

    act(() => {
      setDocumentHidden(true);
      document.dispatchEvent(new Event("visibilitychange"));
    });
    expect(cancel).toHaveBeenCalledWith(1);

    act(() => {
      setDocumentHidden(false);
      document.dispatchEvent(new Event("visibilitychange"));
    });
    expect(raf).toHaveBeenCalledTimes(2);
  });
});
