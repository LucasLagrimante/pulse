import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";

import { formatErrorMessage } from "./model";
import type { ExplorerEntry, FilePreview } from "./types";

/**
 * Pré-visualização do item selecionado. Mantém a última requisição válida (seq) para
 * que uma resposta antiga não sobrescreva a seleção atual.
 */
export function useFilePreview(selectedEntry: ExplorerEntry | null, previewOpen: boolean) {
  const previewSeqRef = useRef(0);
  const [preview, setPreview] = useState<FilePreview | null>(null);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [previewError, setPreviewError] = useState<string | null>(null);

  useEffect(() => {
    if (!previewOpen || !selectedEntry) {
      setPreview(null);
      setPreviewError(null);
      setPreviewLoading(false);
      return;
    }

    const seq = ++previewSeqRef.current;
    setPreview(null);
    setPreviewLoading(true);
    setPreviewError(null);

    void invoke<FilePreview>("explorer_preview_file", { path: selectedEntry.path })
      .then(result => {
        if (previewSeqRef.current !== seq) return;
        setPreview(result);
        setPreviewLoading(false);
      })
      .catch(err => {
        if (previewSeqRef.current !== seq) return;
        setPreview(null);
        setPreviewError(formatErrorMessage(err, "Pré-visualização indisponível."));
        setPreviewLoading(false);
      });
  }, [previewOpen, selectedEntry]);

  return { preview, previewLoading, previewError };
}
