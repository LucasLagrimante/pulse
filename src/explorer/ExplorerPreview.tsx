import { X } from "lucide-react";

import { EntryGlyph } from "./icons";
import { entryTypeLabel, formatExplorerDate, formatExplorerSize } from "./model";
import type { ExplorerEntry, FilePreview } from "./types";

type Props = {
  previewOpen: boolean;
  selectedEntry: ExplorerEntry | null;
  previewLoading: boolean;
  previewError: string | null;
  preview: FilePreview | null;
  onClose: () => void;
};

export function ExplorerPreview(props: Props) {
  const { previewOpen, selectedEntry, previewLoading, previewError, preview, onClose } = props;

  return (
    <>
        {previewOpen && (
          <aside className="fe-preview" aria-label="Pré-visualização do item">
            <div className="fe-preview-header">
              <h3>Pré-visualização</h3>
              <button
                type="button"
                className="fe-path-edit-btn"
                aria-label="Fechar painel de pré-visualização"
                onClick={onClose}
              >
                <X size={14} aria-hidden="true" />
              </button>
            </div>

            {!selectedEntry ? (
              <p className="fe-preview-note">
                Selecione um arquivo ou pasta para inspecionar metadados e trechos de texto.
              </p>
            ) : previewLoading ? (
              <p className="fe-preview-note" role="status">
                Carregando pré-visualização…
              </p>
            ) : previewError ? (
              <p className="fe-preview-note" role="alert">
                {previewError}
              </p>
            ) : preview ? (
              <>
                <div className="fe-preview-hero">
                  <EntryGlyph entry={selectedEntry} size={22} />
                  <div>
                    <strong>{preview.name}</strong>
                    <span>{entryTypeLabel(selectedEntry)}</span>
                  </div>
                </div>

                {preview.kind === "image" && preview.imageDataUrl && (
                  <div className="fe-preview-image-wrap">
                    <img src={preview.imageDataUrl} alt={`Pré-visualização de ${preview.name}`} />
                  </div>
                )}

                {preview.kind === "text" && preview.textSnippet != null && (
                  <>
                    <pre className="fe-preview-code">
                      <code>
                        {preview.textSnippet === "" ? "(Arquivo vazio)" : preview.textSnippet}
                      </code>
                    </pre>
                    {preview.textTruncated && (
                      <p className="fe-preview-note">
                        Exibindo os primeiros 64 KB do arquivo.
                      </p>
                    )}
                  </>
                )}

                {preview.note && <p className="fe-preview-note">{preview.note}</p>}

                <dl className="fe-preview-meta">
                  <dt>Tamanho</dt>
                  <dd>{preview.isDir ? "Pasta" : formatExplorerSize(preview.sizeBytes)}</dd>
                  <dt>Modificado</dt>
                  <dd>{formatExplorerDate(preview.modifiedUnixMs)}</dd>
                  <dt>Criado</dt>
                  <dd>{formatExplorerDate(preview.createdUnixMs)}</dd>
                  <dt>Atributos</dt>
                  <dd>
                    {[
                      preview.readonly ? "Somente leitura" : "Leitura/Escrita",
                      preview.isHidden ? "Oculto" : null,
                      preview.isSymlink ? "Link simbólico" : null,
                    ]
                      .filter(Boolean)
                      .join(" · ")}
                  </dd>
                  <dt>Caminho</dt>
                  <dd>{preview.path}</dd>
                </dl>
              </>
            ) : null}
          </aside>
        )}
    </>
  );
}
