import { ArrowDown, ArrowUp } from "lucide-react";
import { useState, type DragEvent, type ReactNode } from "react";

/** Arrastar-e-soltar das listas ordenáveis; `ids` segue a ordem persistida na configuração. */
export function useDragReorder<T extends string>(
  ids: readonly T[],
  enabled: boolean,
  onMove: (from: number, to: number) => Promise<void>,
) {
  const [drag, setDrag] = useState<T | null>(null);
  const [over, setOver] = useState<T | null>(null);
  const reset = () => {
    setDrag(null);
    setOver(null);
  };

  return (id: T, baseClass = "beta-order-row") => ({
    draggable: enabled,
    className: `${baseClass}${drag === id ? " is-dragging" : ""}${over === id ? " is-drag-over" : ""}`,
    onDragStart: () => setDrag(id),
    onDragOver: (event: DragEvent) => {
      event.preventDefault();
      if (drag && drag !== id) setOver(id);
    },
    onDragLeave: () => {
      if (over === id) setOver(null);
    },
    onDrop: (event: DragEvent) => {
      event.preventDefault();
      const from = drag ? ids.indexOf(drag) : -1;
      const to = ids.indexOf(id);
      reset();
      if (from >= 0 && from !== to) void onMove(from, to);
    },
    onDragEnd: reset,
  });
}

/** Botões ↑ / ↓ (alternativa de teclado ao arraste), com ações extras opcionais. */
export function OrderActions({
  name,
  index,
  count,
  busy,
  onUp,
  onDown,
  children,
}: {
  name: string;
  index: number;
  count: number;
  busy: boolean;
  onUp: () => void;
  onDown: () => void;
  children?: ReactNode;
}) {
  return (
    <div className="beta-order-actions">
      <button
        type="button"
        className="beta-move-btn"
        aria-label={`Mover ${name} para cima`}
        disabled={index === 0 || busy}
        onClick={onUp}
      >
        <ArrowUp size={13} aria-hidden="true" />
      </button>
      <button
        type="button"
        className="beta-move-btn"
        aria-label={`Mover ${name} para baixo`}
        disabled={index === count - 1 || busy}
        onClick={onDown}
      >
        <ArrowDown size={13} aria-hidden="true" />
      </button>
      {children}
    </div>
  );
}
