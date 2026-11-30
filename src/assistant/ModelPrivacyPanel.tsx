import { useEffect, useMemo, useState } from "react";
import {
  assistantApi,
  errorText,
  formatCost,
  formatPerMillion,
  parseList,
  type AssistantConfig,
  type AssistantStatus,
  type ModelCatalog,
  type RemoteModel,
} from "./assistantApi";

function ListField({
  label,
  hint,
  value,
  disabled,
  onCommit,
}: {
  label: string;
  hint: string;
  value: string[];
  disabled: boolean;
  onCommit: (next: string[]) => void;
}) {
  const joined = value.join(", ");
  const [text, setText] = useState(joined);
  useEffect(() => setText(joined), [joined]);
  const commit = () => {
    const next = parseList(text);
    if (next.join(", ") !== joined) onCommit(next);
  };
  return (
    <label className="assistant-field">
      <span>{label}</span>
      <input
        type="text"
        value={text}
        disabled={disabled}
        placeholder="Nenhum"
        onChange={e => setText(e.target.value)}
        onBlur={commit}
        onKeyDown={e => {
          if (e.key === "Enter") commit();
        }}
      />
      <small>{hint}</small>
    </label>
  );
}

function ModelRow({
  model,
  selected,
  onPick,
  disabled,
}: {
  model: RemoteModel;
  selected: boolean;
  onPick: () => void;
  disabled: boolean;
}) {
  return (
    <li className={`assistant-model-row ${selected ? "is-selected" : ""}`}>
      <div>
        <strong>{model.name}</strong>
        <code>{model.id}</code>
        <small>
          Entrada {formatPerMillion(model.promptPerM)} · Saída {formatPerMillion(model.completionPerM)}
          {model.vision ? " · vê imagens" : " · sem visão"}
        </small>
      </div>
      <div className="assistant-model-cost">
        <small>POR PERGUNTA</small>
        <b>{model.typicalCost != null ? `≈ ${formatCost(model.typicalCost)}` : "Indisponível"}</b>
      </div>
      <button type="button" className="beta-btn-small" onClick={onPick} disabled={disabled || selected}>
        {selected ? "Em uso" : "Usar"}
      </button>
    </li>
  );
}

/** Chave do OpenRouter (a mesma de Cotas de IA, no cofre do sistema). */
export function OpenRouterKeyField({ status, onRefresh }: { status: AssistantStatus; onRefresh: () => void }) {
  const [orKey, setOrKey] = useState("");
  const [message, setMessage] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const save = async () => {
    if (!orKey.trim()) return;
    setBusy(true);
    setMessage(null);
    try {
      await assistantApi.setOpenRouterKey(orKey.trim());
      setOrKey("");
      setMessage("Chave do OpenRouter salva no cofre do sistema.");
      onRefresh();
    } catch (err) {
      setMessage(errorText(err, "Não foi possível salvar a chave."));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="assistant-key-field">
      <p className={status.keyConfigured ? "assistant-ok" : "assistant-warning"}>
        {status.keyConfigured
          ? "Chave do OpenRouter configurada (a mesma de Cotas de IA)."
          : "Cole sua chave do OpenRouter: é ela que paga as respostas. Fica no cofre do sistema, nunca em arquivo."}
      </p>
      <div className="assistant-inline-form">
        <input
          type="password"
          autoComplete="off"
          spellCheck={false}
          aria-label="Chave OpenRouter"
          placeholder={status.keyConfigured ? "Cole outra chave para trocar" : "sk-or-…"}
          value={orKey}
          onChange={e => setOrKey(e.target.value)}
          onKeyDown={e => {
            if (e.key === "Enter") void save();
          }}
        />
        <button type="button" className="beta-btn-small" disabled={busy || !orKey.trim()} onClick={() => void save()}>
          Salvar
        </button>
      </div>
      {message && (
        <p className="assistant-muted" role="status">
          {message}
        </p>
      )}
    </div>
  );
}

/**
 * Escolha do modelo: a lista do OpenRouter carrega sozinha (com a chave) e as
 * sugestões de custo-benefício já aparecem prontas para um clique.
 */
export function ModelPicker({
  status,
  busy,
  onSave,
}: {
  status: AssistantStatus;
  busy: boolean;
  onSave: (patch: Partial<AssistantConfig>) => void;
}) {
  const { config } = status;
  const [catalog, setCatalog] = useState<ModelCatalog | null>(null);
  const [catalogError, setCatalogError] = useState<string | null>(null);
  const [catalogLoading, setCatalogLoading] = useState(false);
  const [query, setQuery] = useState("");

  const loadCatalog = async () => {
    setCatalogLoading(true);
    setCatalogError(null);
    try {
      setCatalog(await assistantApi.listModels());
    } catch (err) {
      setCatalogError(errorText(err, "Não foi possível listar os modelos do OpenRouter."));
    } finally {
      setCatalogLoading(false);
    }
  };

  const keyConfigured = status.keyConfigured;
  useEffect(() => {
    if (!keyConfigured) return;
    let cancelled = false;
    assistantApi
      .listModels()
      .then(next => {
        if (!cancelled) setCatalog(next);
      })
      .catch(err => {
        if (!cancelled) setCatalogError(errorText(err, "Não foi possível listar os modelos do OpenRouter."));
      });
    return () => {
      cancelled = true;
    };
  }, [keyConfigured]);

  const filtered = useMemo(() => {
    if (!catalog) return [];
    const q = query.trim().toLocaleLowerCase("pt-BR");
    const list = catalog.models.filter(m => m.tools);
    if (!q) return list.slice(0, 40);
    return list
      .filter(m => m.id.toLocaleLowerCase("pt-BR").includes(q) || m.name.toLocaleLowerCase("pt-BR").includes(q))
      .slice(0, 40);
  }, [catalog, query]);

  const visionCandidates = useMemo(() => catalog?.models.filter(m => m.tools && m.vision) ?? [], [catalog]);
  const current = catalog?.models.find(m => m.id === config.model);
  const currentInSuggestions = catalog?.suggestions.some(m => m.id === config.model) ?? false;

  return (
    <div className="assistant-model-picker">
      <p className="assistant-muted">
        Em uso: <code>{config.model}</code>
        {current?.typicalCost != null && ` · ≈ ${formatCost(current.typicalCost)} por pergunta`}
      </p>
      {catalogError && (
        <p className="assistant-error" role="alert">
          {catalogError}{" "}
          <button type="button" className="beta-btn-small" disabled={catalogLoading} onClick={() => void loadCatalog()}>
            Tentar de novo
          </button>
        </p>
      )}
      {!catalog && !catalogError && keyConfigured && <p className="assistant-muted">Buscando modelos e preços…</p>}
      {catalog && catalog.suggestions.length > 0 && (
        <>
          <small className="assistant-label">SUGERIDOS · MELHOR CUSTO-BENEFÍCIO (TOOLS + VISÃO)</small>
          <ul className="assistant-model-list">
            {current && !currentInSuggestions && (
              <ModelRow model={current} selected disabled={busy} onPick={() => undefined} />
            )}
            {catalog.suggestions.map(m => (
              <ModelRow key={m.id} model={m} selected={m.id === config.model} disabled={busy} onPick={() => onSave({ model: m.id })} />
            ))}
          </ul>
        </>
      )}
      {catalog && (
        <details className="assistant-details">
          <summary>Outros modelos e modelo para prints</summary>
          <label className="assistant-field">
            <span>Buscar outro modelo</span>
            <input type="search" value={query} placeholder="ex.: gemini, claude, gpt" onChange={e => setQuery(e.target.value)} />
          </label>
          <ul className="assistant-model-list is-scroll">
            {filtered.map(m => (
              <ModelRow key={m.id} model={m} selected={m.id === config.model} disabled={busy} onPick={() => onSave({ model: m.id })} />
            ))}
            {filtered.length === 0 && <li className="assistant-empty">Nenhum modelo com tools encontrado.</li>}
          </ul>
          <label className="assistant-field">
            <span>Modelo para prints da tela</span>
            <select value={config.visionModel} disabled={busy} onChange={e => onSave({ visionModel: e.target.value })}>
              <option value="">O mesmo da conversa{current && !current.vision ? " (não vê imagens!)" : ""}</option>
              {visionCandidates.map(m => (
                <option key={m.id} value={m.id}>
                  {m.name} — {m.typicalCost != null ? `≈ ${formatCost(m.typicalCost)}` : "preço indisponível"}
                </option>
              ))}
            </select>
            <small>Usado só quando você pede para olhar a tela.</small>
          </label>
        </details>
      )}
    </div>
  );
}

/** Regras de privacidade enviadas ao OpenRouter em cada requisição. */
export function PrivacySettings({
  status,
  busy,
  onSave,
}: {
  status: AssistantStatus;
  busy: boolean;
  onSave: (patch: Partial<AssistantConfig>) => void;
}) {
  const { config } = status;
  return (
    <div className="assistant-settings-block">
      <p className="assistant-muted">
        Vai em cada requisição como regra de roteamento: o OpenRouter só usa provedores que cumprem o que você marcar.
      </p>
      <p className="assistant-ok">
        Proteção local sempre ativa: chaves de API, tokens, senhas, chaves privadas e CPF são bloqueados e removidos
        automaticamente antes de qualquer leitura ou envio à nuvem (e prints de cofres de senha ou arquivos <code>.env</code> são bloqueados).
      </p>
      <label className="beta-option-row">
        <div>
          <strong>Retenção zero de dados (ZDR)</strong>
          <span>Só provedores que não guardam o pedido. Reduz a lista de modelos disponíveis.</span>
        </div>
        <input
          type="checkbox"
          aria-label="Retenção zero de dados"
          checked={config.privacy.zeroDataRetention}
          disabled={busy}
          onChange={e => onSave({ privacy: { ...config.privacy, zeroDataRetention: e.target.checked } })}
        />
      </label>
      <label className="beta-option-row">
        <div>
          <strong>Negar uso para treino</strong>
          <span>Exclui provedores que coletam dados (data_collection: deny).</span>
        </div>
        <input
          type="checkbox"
          aria-label="Negar uso para treino"
          checked={config.privacy.denyDataCollection}
          disabled={busy}
          onChange={e => onSave({ privacy: { ...config.privacy, denyDataCollection: e.target.checked } })}
        />
      </label>
      <label className="beta-option-row">
        <div>
          <strong>Permitir provedor reserva</strong>
          <span>Se o provedor preferido cair, outro que cumpra as regras acima responde.</span>
        </div>
        <input
          type="checkbox"
          aria-label="Permitir provedor reserva"
          checked={config.privacy.allowFallbacks}
          disabled={busy}
          onChange={e => onSave({ privacy: { ...config.privacy, allowFallbacks: e.target.checked } })}
        />
      </label>
      <div className="assistant-fields-row">
        <ListField
          label="Só estes provedores"
          hint="Vazio = qualquer um. Ex.: anthropic, google-vertex"
          value={config.privacy.allowedProviders}
          disabled={busy}
          onCommit={v => onSave({ privacy: { ...config.privacy, allowedProviders: v } })}
        />
        <ListField
          label="Nunca estes provedores"
          hint="Separados por vírgula."
          value={config.privacy.blockedProviders}
          disabled={busy}
          onCommit={v => onSave({ privacy: { ...config.privacy, blockedProviders: v } })}
        />
      </div>
    </div>
  );
}

/** Mecanismo de busca na web (plugin do OpenRouter ou Brave com chave própria). */
export function WebSearchSettings({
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
  const { config } = status;
  const [braveKey, setBraveKey] = useState("");
  const [message, setMessage] = useState<string | null>(null);
  const [keyBusy, setKeyBusy] = useState(false);

  const saveBrave = async (clear: boolean) => {
    setKeyBusy(true);
    setMessage(null);
    try {
      if (clear) await assistantApi.clearBraveKey();
      else await assistantApi.setBraveKey(braveKey.trim());
      setBraveKey("");
      setMessage(clear ? "Chave da Brave Search removida." : "Chave da Brave Search salva no cofre do sistema.");
      onRefresh();
    } catch (err) {
      setMessage(errorText(err, "Não foi possível alterar a chave da Brave Search."));
    } finally {
      setKeyBusy(false);
    }
  };

  return (
    <div className="assistant-settings-block">
      <p className="assistant-muted">Só acontece quando o modelo decide pesquisar. Cada busca aparece nos custos.</p>
      <label className="assistant-field">
        <span>Mecanismo</span>
        <select
          value={config.webSearch}
          disabled={busy}
          onChange={e => onSave({ webSearch: e.target.value === "brave" ? "brave" : "openrouter" })}
        >
          <option value="openrouter">Plugin web do OpenRouter (cobrado por busca)</option>
          <option value="brave">Brave Search com chave própria (camada gratuita)</option>
        </select>
      </label>
      {config.webSearch === "brave" && (
        <>
          <div className="assistant-inline-form">
            <input
              type="password"
              autoComplete="off"
              spellCheck={false}
              aria-label="Chave Brave Search"
              placeholder={status.braveConfigured ? "Chave configurada — cole outra para trocar" : "Chave da Brave Search API"}
              value={braveKey}
              onChange={e => setBraveKey(e.target.value)}
            />
            <button type="button" className="beta-btn-small" disabled={keyBusy || !braveKey.trim()} onClick={() => void saveBrave(false)}>
              Salvar
            </button>
            {status.braveConfigured && (
              <button type="button" className="beta-btn-small" disabled={keyBusy} onClick={() => void saveBrave(true)}>
                Remover
              </button>
            )}
          </div>
          {!status.braveConfigured && <p className="assistant-warning">Sem chave da Brave, a busca usa o plugin do OpenRouter.</p>}
        </>
      )}
      {message && (
        <p className="assistant-muted" role="status">
          {message}
        </p>
      )}
    </div>
  );
}
