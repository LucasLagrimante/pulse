import { memo, useEffect, useRef } from "react";
import { shouldAnimateFlow } from "./diskFlowLoop";
import type {
  DiskFlowGraph,
  FlowLink,
  FlowSourceId,
  FlowTargetId,
  FlowTone,
} from "./diskFlowModel";

export type AnchorBand = {
  top: number;
  bottom: number;
};

type DiskFlowCanvasProps = {
  graph: DiskFlowGraph;
  sourceAnchors: Partial<Record<FlowSourceId, AnchorBand>>;
  targetAnchors: Partial<Record<FlowTargetId, AnchorBand>>;
  hoveredSourceId: FlowSourceId | null;
  hoveredTargetId: FlowTargetId | null;
  isScanning: boolean;
  /**
   * Janela em primeiro plano. `false` para o laço de `requestAnimationFrame`:
   * com a janela visível atrás de outra o canvas repintava 60x/s sem ninguém
   * olhando. Ausente ou `null` mantém o comportamento antigo.
   */
  isForeground?: boolean | null;
};

type Rgb = [number, number, number];

type Particle = {
  linkIndex: number;
  t: number;
  speed: number;
  laneOffset: number;
  radius: number;
  alpha: number;
};

type Palette = {
  origin: Rgb;
  tones: Record<FlowTone, Rgb>;
  isDark: boolean;
};

/** Converte qualquer string de cor CSS resolvida (`#rrggbb` ou `rgb(...)`) em tripla RGB. */
function parseCssColor(raw: string, fallback: Rgb): Rgb {
  const trimmed = raw.trim();
  if (trimmed.startsWith("#")) {
    const hex = trimmed.slice(1);
    if (hex.length === 3) {
      return [
        parseInt(hex[0] + hex[0], 16),
        parseInt(hex[1] + hex[1], 16),
        parseInt(hex[2] + hex[2], 16),
      ];
    }
    if (hex.length >= 6) {
      return [
        parseInt(hex.slice(0, 2), 16),
        parseInt(hex.slice(2, 4), 16),
        parseInt(hex.slice(4, 6), 16),
      ];
    }
  }
  const match = trimmed.match(/rgba?\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)/);
  if (match) {
    return [Number(match[1]), Number(match[2]), Number(match[3])];
  }
  return fallback;
}

function readThemePalette(): Palette {
  if (typeof window === "undefined" || typeof document === "undefined") {
    return {
      origin: [148, 163, 184],
      tones: {
        success: [16, 185, 129],
        info: [59, 130, 246],
        warning: [245, 158, 11],
        muted: [141, 169, 191],
      },
      isDark: true,
    };
  }
  const root = document.documentElement;
  const styles = window.getComputedStyle(root);
  const isDark = root.getAttribute("data-theme") === "dark";
  return {
    origin: parseCssColor(styles.getPropertyValue("--neu-text-secondary"), [148, 163, 184]),
    tones: {
      success: parseCssColor(styles.getPropertyValue("--neu-success"), [16, 185, 129]),
      info: parseCssColor(styles.getPropertyValue("--neu-info"), [59, 130, 246]),
      warning: parseCssColor(styles.getPropertyValue("--neu-warning"), [245, 158, 11]),
      muted: parseCssColor(styles.getPropertyValue("--neu-signal-secondary"), [141, 169, 191]),
    },
    isDark,
  };
}

function lerp(a: number, b: number, t: number): number {
  return a + (b - a) * t;
}

function lerpRgb(a: Rgb, b: Rgb, t: number): Rgb {
  return [
    Math.round(lerp(a[0], b[0], t)),
    Math.round(lerp(a[1], b[1], t)),
    Math.round(lerp(a[2], b[2], t)),
  ];
}

/** Avalia ponto em curva de Bézier cúbica horizontal clássica de Sankey. */
function cubicBezierY(y0: number, y1: number, t: number): number {
  const u = 1 - t;
  // Pontos de controle: P0=(0,y0), P1=(0.45,y0), P2=(0.55,y1), P3=(1,y1)
  return u * u * u * y0 + 3 * u * u * t * y0 + 3 * u * t * t * y1 + t * t * t * y1;
}

/** PRNG determinístico simples (Mulberry32) para distribuição orgânica estável. */
function mulberry32(seed: number) {
  let state = seed >>> 0;
  return () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let value = Math.imul(state ^ (state >>> 15), 1 | state);
    value = (value + Math.imul(value ^ (value >>> 7), 61 | value)) ^ value;
    return ((value ^ (value >>> 14)) >>> 0) / 4294967296;
  };
}

function buildParticles(links: FlowLink[]): Particle[] {
  if (links.length === 0) return [];
  const totalBytes = links.reduce((sum, link) => sum + link.bytes, 0);
  if (totalBytes <= 0) return [];

  const targetTotal = Math.min(460, Math.max(180, links.length * 48));
  const rand = mulberry32(133742);
  const particles: Particle[] = [];

  links.forEach((link, linkIndex) => {
    const share = link.bytes / totalBytes;
    const count = Math.max(12, Math.round(share * targetTotal));
    for (let i = 0; i < count; i += 1) {
      particles.push({
        linkIndex,
        t: rand(),
        speed: 0.045 + rand() * 0.055,
        laneOffset: (rand() - 0.5) * 0.88,
        radius: 1.05 + rand() * 1.15,
        alpha: 0.42 + rand() * 0.52,
      });
    }
  });

  return particles;
}

function defaultBand(index: number, count: number, height: number): AnchorBand {
  const padding = Math.min(28, height * 0.08);
  const usable = Math.max(40, height - padding * 2);
  const step = usable / Math.max(1, count);
  const center = padding + step * (index + 0.5);
  const half = Math.min(26, step * 0.36);
  return { top: center - half, bottom: center + half };
}

export const DiskFlowCanvas = memo(function DiskFlowCanvas({
  graph,
  sourceAnchors,
  targetAnchors,
  hoveredSourceId,
  hoveredTargetId,
  isScanning,
  isForeground = null,
}: DiskFlowCanvasProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const particlesRef = useRef<Particle[]>([]);
  const paletteRef = useRef<Palette>(readThemePalette());
  const syncLoopRef = useRef<(() => void) | null>(null);
  const isForegroundRef = useRef<boolean | null>(isForeground);
  const propsRef = useRef({
    graph,
    sourceAnchors,
    targetAnchors,
    hoveredSourceId,
    hoveredTargetId,
    isScanning,
  });

  isForegroundRef.current = isForeground;
  propsRef.current = {
    graph,
    sourceAnchors,
    targetAnchors,
    hoveredSourceId,
    hoveredTargetId,
    isScanning,
  };

  useEffect(() => {
    particlesRef.current = buildParticles(graph.links);
  }, [graph.links]);

  useEffect(() => {
    const container = containerRef.current;
    const canvas = canvasRef.current;
    if (!container || !canvas) return;

    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    let width = Math.max(1, container.clientWidth);
    let height = Math.max(1, container.clientHeight);
    let dpr = Math.min(window.devicePixelRatio || 1, 2);

    const syncSize = () => {
      width = Math.max(1, container.clientWidth);
      height = Math.max(1, container.clientHeight);
      dpr = Math.min(window.devicePixelRatio || 1, 2);
      canvas.width = Math.round(width * dpr);
      canvas.height = Math.round(height * dpr);
      canvas.style.width = `${width}px`;
      canvas.style.height = `${height}px`;
    };

    syncSize();

    const resizeObserver =
      typeof ResizeObserver !== "undefined" ? new ResizeObserver(syncSize) : null;
    resizeObserver?.observe(container);

    const themeObserver =
      typeof MutationObserver !== "undefined"
        ? new MutationObserver(() => {
            paletteRef.current = readThemePalette();
          })
        : null;
    themeObserver?.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["data-theme"],
    });

    const reducedMotion =
      typeof window.matchMedia === "function" &&
      window.matchMedia("(prefers-reduced-motion: reduce)").matches;

    let rafId = 0;
    let lastTimestamp = performance.now();
    let running = false;

    const shouldAnimate = () =>
      shouldAnimateFlow({
        reducedMotion,
        documentHidden: document.hidden,
        isForeground: isForegroundRef.current,
      });

    const drawFrame = (dtSeconds: number) => {
      const {
        graph: currentGraph,
        sourceAnchors: sAnchors,
        targetAnchors: tAnchors,
        hoveredSourceId: hoverS,
        hoveredTargetId: hoverT,
        isScanning: scanning,
      } = propsRef.current;
      const palette = paletteRef.current;

      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, width, height);

      const links = currentGraph.links;
      if (links.length === 0) return;

      const sourceIndexById = new Map<FlowSourceId, number>();
      currentGraph.sources.forEach((s, idx) => sourceIndexById.set(s.id, idx));

      const targetIndexById = new Map<FlowTargetId, number>();
      const targetToneById = new Map<FlowTargetId, FlowTone>();
      currentGraph.targets.forEach((t, idx) => {
        targetIndexById.set(t.id, idx);
        targetToneById.set(t.id, t.tone);
      });

      const getSourceBand = (id: FlowSourceId): AnchorBand =>
        sAnchors[id] ??
        defaultBand(sourceIndexById.get(id) ?? 0, currentGraph.sources.length, height);

      const getTargetBand = (id: FlowTargetId): AnchorBand =>
        tAnchors[id] ??
        defaultBand(targetIndexById.get(id) ?? 0, currentGraph.targets.length, height);

      const hasHover = hoverS !== null || hoverT !== null;
      const isHighlighted = (link: FlowLink) =>
        !hasHover || link.sourceId === hoverS || link.targetId === hoverT;

      // 1. Feixes guia sutis (curvas Sankey)
      const totalBytes = Math.max(1, currentGraph.totalAccountedBytes);
      for (const link of links) {
        const sBand = getSourceBand(link.sourceId);
        const tBand = getTargetBand(link.targetId);
        const y0 = (sBand.top + sBand.bottom) * 0.5;
        const y1 = (tBand.top + tBand.bottom) * 0.5;
        const tone = targetToneById.get(link.targetId) ?? "muted";
        const color = palette.tones[tone];
        const active = isHighlighted(link);
        const strokeAlpha = active
          ? hasHover
            ? palette.isDark
              ? 0.22
              : 0.26
            : palette.isDark
              ? 0.075
              : 0.11
          : 0.02;

        const gradient = ctx.createLinearGradient(0, y0, width, y1);
        gradient.addColorStop(
          0,
          `rgba(${palette.origin[0]}, ${palette.origin[1]}, ${palette.origin[2]}, ${strokeAlpha * 0.8})`,
        );
        gradient.addColorStop(
          1,
          `rgba(${color[0]}, ${color[1]}, ${color[2]}, ${strokeAlpha})`,
        );

        ctx.beginPath();
        ctx.moveTo(0, y0);
        ctx.bezierCurveTo(width * 0.45, y0, width * 0.55, y1, width, y1);
        ctx.strokeStyle = gradient;
        ctx.lineWidth = Math.max(1.5, Math.min(18, (link.bytes / totalBytes) * 32));
        ctx.stroke();
      }

      // 2. Partículas direcionadas
      const speedScale = scanning ? 2.1 : 1;
      const particles = particlesRef.current;

      for (let i = 0; i < particles.length; i += 1) {
        const p = particles[i];
        const link = links[p.linkIndex];
        if (!link) continue;

        if (!reducedMotion && dtSeconds > 0) {
          p.t += p.speed * speedScale * dtSeconds;
          if (p.t > 1) p.t -= 1;
        }

        const active = isHighlighted(link);
        const sBand = getSourceBand(link.sourceId);
        const tBand = getTargetBand(link.targetId);

        const sHalf = Math.max(6, (sBand.bottom - sBand.top) * 0.45);
        const tHalf = Math.max(6, (tBand.bottom - tBand.top) * 0.45);

        const y0 = (sBand.top + sBand.bottom) * 0.5 + p.laneOffset * sHalf;
        const y1 = (tBand.top + tBand.bottom) * 0.5 + p.laneOffset * tHalf;

        const x = p.t * width;
        const y = cubicBezierY(y0, y1, p.t);

        const tone = targetToneById.get(link.targetId) ?? "muted";
        const targetColor = palette.tones[tone];
        // A cor transita de neutra (origem) para a cor semântica do destino
        const colorMix = Math.min(1, Math.max(0, (p.t - 0.15) / 0.75));
        const rgb = lerpRgb(palette.origin, targetColor, colorMix);

        // Fade suave nas extremidades para nascer/entrar nos rails sem corte duro
        const edgeFade = Math.min(1, p.t * 10, (1 - p.t) * 10);
        const baseAlpha = p.alpha * edgeFade * (active ? (hasHover ? 1 : 0.88) : 0.12);

        ctx.beginPath();
        ctx.arc(x, y, active && hasHover ? p.radius * 1.15 : p.radius, 0, Math.PI * 2);
        ctx.fillStyle = `rgba(${rgb[0]}, ${rgb[1]}, ${rgb[2]}, ${baseAlpha.toFixed(3)})`;
        ctx.fill();
      }
    };

    const tick = (now: number) => {
      if (!shouldAnimate()) {
        running = false;
        rafId = 0;
        return;
      }
      const dt = Math.min(0.05, Math.max(0, (now - lastTimestamp) / 1000));
      lastTimestamp = now;
      drawFrame(dt);
      rafId = window.requestAnimationFrame(tick);
    };

    const syncLoop = () => {
      if (shouldAnimate()) {
        if (running) return;
        running = true;
        lastTimestamp = performance.now();
        rafId = window.requestAnimationFrame(tick);
        return;
      }
      running = false;
      if (rafId) window.cancelAnimationFrame(rafId);
      rafId = 0;
    };

    paletteRef.current = readThemePalette();
    drawFrame(0);
    syncLoopRef.current = syncLoop;
    document.addEventListener("visibilitychange", syncLoop);
    syncLoop();

    return () => {
      syncLoopRef.current = null;
      document.removeEventListener("visibilitychange", syncLoop);
      if (rafId) window.cancelAnimationFrame(rafId);
      resizeObserver?.disconnect();
      themeObserver?.disconnect();
    };
  }, []);

  useEffect(() => {
    syncLoopRef.current?.();
  }, [isForeground]);

  return (
    <div className="disk-flow-canvas-host" ref={containerRef} aria-hidden="true">
      <canvas ref={canvasRef} className="disk-flow-canvas" />
    </div>
  );
});
