import { Folder, Plus, X } from "lucide-react";

import type { ExplorerTab } from "./types";

type Props = {
  tabs: ExplorerTab[];
  activeTabId: string;
  onSelect: (tabId: string) => void;
  onClose: (tabId: string) => void;
  onNew: () => void;
};

export function ExplorerTabs({ tabs, activeTabId, onSelect, onClose, onNew }: Props) {
  return (
      <div className="fe-tabs-bar" role="tablist" aria-label="Abas do explorador">
        {tabs.map(tab => {
          const isActive = tab.id === activeTabId;
          return (
            <div key={tab.id} className={`fe-tab-group${isActive ? " is-active" : ""}`}>
              <button
                type="button"
                role="tab"
                aria-selected={isActive}
                className="fe-tab-btn"
                title={tab.currentPath || tab.title}
                onClick={() => onSelect(tab.id)}
              >
                <Folder size={13} aria-hidden="true" />
                <span className="fe-tab-title">{tab.title}</span>
              </button>
              {tabs.length > 1 && (
                <button
                  type="button"
                  className="fe-tab-close"
                  aria-label={`Fechar aba ${tab.title}`}
                  onClick={() => onClose(tab.id)}
                >
                  <X size={12} aria-hidden="true" />
                </button>
              )}
            </div>
          );
        })}
        <button
          type="button"
          className="fe-tab-add"
          aria-label="Nova aba"
          title="Abrir nova aba"
          onClick={onNew}
        >
          <Plus size={14} aria-hidden="true" />
        </button>
      </div>
  );
}
