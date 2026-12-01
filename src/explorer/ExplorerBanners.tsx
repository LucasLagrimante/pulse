import { X } from "lucide-react";

import type { ExplorerTab, StatusBanner } from "./types";

type Props = {
  activeTab: ExplorerTab;
  banner: StatusBanner | null;
  onClearSearch: () => void;
  onDismissBanner: () => void;
};

export function ExplorerBanners({ activeTab, banner, onClearSearch, onDismissBanner }: Props) {
  return (
    <>
          {activeTab.searchResults !== null && (
            <div className="fe-banner is-info">
              <span>
                Busca em subpastas para <strong>"{activeTab.searchQueryApplied}"</strong>:{" "}
                {activeTab.searchResults.length} resultado(s).
              </span>
              <button type="button" className="fe-pill-btn" onClick={onClearSearch}>
                Voltar à pasta
              </button>
            </div>
          )}

          {activeTab.listing?.truncated && activeTab.searchResults === null && (
            <div className="fe-banner is-warn" role="status">
              <span>
                Pasta muito extensa: exibindo os primeiros 5.000 itens ({activeTab.listing.totalSeen}{" "}
                encontrados) para manter a interface responsiva.
              </span>
            </div>
          )}

          {banner && (
            <div
              className={`fe-banner ${banner.tone === "error" ? "is-error" : "is-info"}`}
              role={banner.tone === "error" ? "alert" : "status"}
            >
              <span>{banner.text}</span>
              <button
                type="button"
                className="fe-path-edit-btn"
                aria-label="Fechar aviso"
                onClick={onDismissBanner}
              >
                <X size={13} aria-hidden="true" />
              </button>
            </div>
          )}
    </>
  );
}
