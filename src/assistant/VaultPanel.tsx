import { useEffect, useState } from "react";
import {
  assistantApi,
  errorText,
  parseList,
  type AssistantConfig,
  type AssistantStatus,
  type DetectedVault,
  type IndexReport,
} from "./assistantApi";
import { quantia } from "../appShared";

function TextField({
  label,
  hint,
  value,
  placeholder,
  disabled,
  onCommit,
}: {
  label: string;
  hint?: string;
  value: string;
  placeholder?: string;
  disabled: boolean;
  onCommit: (next: string) => void;
}) {
  const [text, setText] = useState(value);
  useEffect(() => setText(value), [value]);
  const commit = () => {
    if (text.trim() !== value) onCommit(text.trim());
  };
  return (
    <label className="assistant-field">
      <span>{label}</span>
      <input
        type="text"
        value={text}
        placeholder={placeholder}
        disabled={disabled}
        onChange={e => setText(e.target.value)}
        onBlur={commit}
        onKeyDown={e => {
          if (e.key === "Enter") commit();
        }}
      />
      {hint && <small>{hint}</small>}
    </label>
  );
}

function reportLine(report: IndexReport): string {
  const base = `${report.notes.toLocaleString("pt-BR")} notas · ${report.chunks.toLocaleString("pt-BR")} trechos`;
  return report.semanticUnavailable
    ? `${base} · busca por palavras`
    : `${base} · ${report.vectors.toLocaleString("pt-BR")} vetores semânticos`;
}

export function VaultPanel({
  status,
  busy,
  onSave,
  onRefresh,
}: {
  status: AssistantStatus;
  busy: boolean;
  onSave: (patch: Partial<AssistantConfig>) => void;
  onRefresh: () => void;
}) {
  const { config, vault } = status;
  const [detected, setDetected] = useState<DetectedVault[] | null>(null);
  const [indexing, setIndexing] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let disposed = false;
    assistantApi
      .detectVaults()
      .then(list => {
        if (!disposed) setDetected(Array.isArray(list) ? list : []);
      })
      .catch(() => {
        if (!disposed) setDetected([]);
      });
    return () => {
      disposed = true;
    };
  }, []);

  const embedReady = status.models.some(m => m.kind === "embed" && m.installed);

  const reindex = async () => {
    setIndexing(true);
    setError(null);
    setMessage(null);
    try {
      const report = await assistantApi.reindexVault();
      setMessage(
        `Índice atualizado: ${reportLine(report)}. ${quantia(report.updated, "alterada", "alteradas")}, ${quantia(report.removed, "removida", "removidas")}.` +
          (report.limited ? " Limite de notas atingido — parte do vault ficou de fora." : ""),
      );
      onRefresh();
    } catch (err) {
      setError(errorText(err, "Não foi possível indexar o vault."));
    } finally {
      setIndexing(false);
    }
  };

  const patchVault = (patch: Partial<AssistantConfig["vault"]>) => onSave({ vault: { ...config.vault, ...patch } });

  return (
    <div className="assistant-panel-grid">
      <section className="assistant-section" aria-labelledby="assistant-vault-title">
        <h3 id="assistant-vault-title">Vault do Obsidian</h3>
        <p className="assistant-muted">
          O assistente pesquisa, lê e cria notas no seu vault. O índice (palavras + significado) fica em disco local;
          só os trechos que o modelo pedir vão ao OpenRouter. Notas existentes nunca são sobrescritas nem apagadas.
          Arquivos/pastas de credenciais, chaves, tokens, senhas ou CPF são bloqueados automaticamente na indexação e na leitura.
        </p>
        {detected && detected.length > 0 && (
          <ul className="assistant-vault-list">
            {detected.map(v => (
              <li key={v.path} className={v.path === config.vault.path ? "is-selected" : ""}>
                <div>
                  <strong>{v.name}</strong>
                  <small title={v.path}>{v.path}</small>
                  {!v.exists && <small className="assistant-warning">Pasta não encontrada</small>}
                </div>
                <button
                  type="button"
                  className="beta-btn-small"
                  disabled={busy || !v.exists || v.path === config.vault.path}
                  onClick={() => patchVault({ path: v.path })}
                >
                  {v.path === config.vault.path ? "Em uso" : "Usar"}
                </button>
              </li>
            ))}
          </ul>
        )}
        {detected && detected.length === 0 && (
          <p className="assistant-empty">Nenhum vault detectado na configuração do Obsidian. Informe o caminho abaixo.</p>
        )}
        <TextField
          label="Caminho do vault"
          placeholder="C:\\Users\\voce\\Documents\\MeuVault"
          value={config.vault.path}
          disabled={busy}
          onCommit={path => patchVault({ path })}
        />
        <div className="assistant-fields-row">
          <TextField
            label="Pasta para notas novas"
            hint="Criada dentro do vault se não existir."
            value={config.vault.outputFolder}
            disabled={busy}
            onCommit={outputFolder => patchVault({ outputFolder })}
          />
          <TextField
            label="Pastas ignoradas"
            hint="Separadas por vírgula. .obsidian e .trash já ficam de fora."
            value={config.vault.excludedFolders.join(", ")}
            disabled={busy}
            onCommit={text => patchVault({ excludedFolders: parseList(text) })}
          />
        </div>
      </section>

      <section className="assistant-section" aria-labelledby="assistant-index-title">
        <header className="assistant-section-head">
          <h3 id="assistant-index-title">Índice local</h3>
          <button
            type="button"
            className="beta-btn-small"
            disabled={!vault.configured || !vault.exists || indexing || vault.indexing}
            onClick={() => void reindex()}
          >
            {indexing || vault.indexing ? "Indexando…" : "Reindexar"}
          </button>
        </header>
        {!vault.configured && <p className="assistant-empty">Escolha um vault para indexar.</p>}
        {vault.configured && !vault.exists && <p className="assistant-error">A pasta do vault não existe mais.</p>}
        {vault.lastReport ? (
          <p className="assistant-ok">{reportLine(vault.lastReport)}</p>
        ) : (
          vault.configured && vault.exists && <p className="assistant-muted">Índice ainda não criado. A primeira busca cria sozinha.</p>
        )}
        {vault.lastReport?.semanticUnavailable && (
          <p className="assistant-warning">Busca semântica indisponível: {vault.lastReport.semanticUnavailable}</p>
        )}
        {!embedReady && (
          <p className="assistant-muted">
            Baixe o modelo de significado (aba Geral) para encontrar notas por assunto, não só por palavra exata.
          </p>
        )}
        {vault.lastSyncMs != null && (
          <p className="assistant-muted">Última atualização: {new Date(vault.lastSyncMs).toLocaleString("pt-BR")}</p>
        )}
        {vault.error && <p className="assistant-error">{vault.error}</p>}
        {message && <p className="assistant-ok" role="status">{message}</p>}
        {error && <p className="assistant-error" role="alert">{error}</p>}
      </section>
    </div>
  );
}
