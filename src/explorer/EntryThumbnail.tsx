import { useEffect, useRef, useState } from "react";

import { EntryGlyph } from "./icons";
import {
  cachedThumbnail,
  canHaveThumbnail,
  requestThumbnail,
  thumbnailKey,
} from "./thumbnailLoader";
import type { ExplorerEntry, IconSize } from "./types";

/** `box`: área exibida (px); `source`: lado pedido ao backend (nítido em telas 150%). */
export const ICON_SIZES: Record<IconSize, { box: number; glyph: number; source: number }> = {
  small: { box: 48, glyph: 28, source: 96 },
  medium: { box: 96, glyph: 52, source: 192 },
  large: { box: 160, glyph: 84, source: 256 },
  xlarge: { box: 256, glyph: 128, source: 384 },
};

export function EntryThumbnail({ entry, size }: { entry: ExplorerEntry; size: IconSize }) {
  const { box, glyph, source } = ICON_SIZES[size];
  const ref = useRef<HTMLSpanElement | null>(null);
  const eligible = canHaveThumbnail(entry);
  const key = thumbnailKey(entry, source);
  const [loaded, setLoaded] = useState<{ key: string; url: string | null } | null>(null);
  const url = eligible
    ? (cachedThumbnail(key) ?? (loaded?.key === key ? loaded.url : null))
    : null;

  useEffect(() => {
    if (!eligible || cachedThumbnail(key) !== undefined) return;
    let cancel: (() => void) | null = null;
    const start = () => {
      cancel ??= requestThumbnail(entry, source, result => setLoaded({ key, url: result }));
    };
    const node = ref.current;
    if (!node || typeof IntersectionObserver === "undefined") {
      start();
      return () => cancel?.();
    }
    // Só decodifica o que está visível (ou quase).
    const observer = new IntersectionObserver(
      records => {
        if (records.some(record => record.isIntersecting)) start();
        else {
          cancel?.();
          cancel = null;
        }
      },
      { rootMargin: "200px" },
    );
    observer.observe(node);
    return () => {
      observer.disconnect();
      cancel?.();
    };
    // `key` resume caminho, data, tamanho do arquivo e lado pedido.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [eligible, key]);

  return (
    <span ref={ref} className="fe-thumb" style={{ width: box, height: box }}>
      {url ? (
        <img
          src={url}
          alt=""
          draggable={false}
          onError={() => setLoaded({ key, url: null })}
        />
      ) : (
        <EntryGlyph entry={entry} size={glyph} />
      )}
    </span>
  );
}
