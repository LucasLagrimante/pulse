import { SettingsSummary } from "./AssistantUi";
import { Brain, Check, Pencil, Sparkles, Trash2, X } from "lucide-react";
import { useCallback, useState } from "react";
import {
  assistantApi,
  errorText,
  type AssistantConfig,
  type CurationReport,
  type MemoryFile,
  type MemoryItem,
  type MemoryKind,
  type MemoryView,
} from "./assistantApi";

const SOURCE_LABEL: Record<string, string> = {
  curadoria: "Aprendido nas conversas",
  pedido: "Você pediu para lembrar",
  manual: "Escrito por você",
};

export function memorySourceLabel(source: string): string {
  return SOURCE_LABEL[source] ?? "Escrito por você";
}

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

function when(ms: number | null): string {
  if (ms == null || ms <= 0) return "nunca";
  return new Date(ms).toLocaleString("pt-BR", { day: "2-digit", month: "2-digit", hour: "2-digit", minute: "2-digit" });
}

/** Resumo da curadoria para o usuário. */
export function curationMessage(report: Partial<CurationReport> & { conversations: number }): string {
  if (report.conversations === 0) return "Nenhuma conversa nova desde a última curadoria.";
  const parts: string[] = [];
  if (report.added) parts.push(plural(report.added, "item novo", "itens novos"));
  if (report.updated) parts.push(plural(report.updated, "item corrigido", "itens corrigidos"));
  if (report.promoted) parts.push(plural(report.promoted, "item promovido à alma", "itens promovidos à alma"));
  if (report.removed) parts.push(plural(report.removed, "item antigo removido", "itens antigos removidos"));
  const skipped = report.skipped
    ? ` ${plural(report.skipped, "item ficou", "itens ficaram")} de fora por falta de espaço.`
    : "";
  if (parts.length === 0) return `Li as conversas novas e não encontrei nada durável para guardar.${skipped}`;
  return `Pronto: ${parts.join(", ")}.${skipped}`;
}

const FILES: { kind: MemoryKind; key: "soul" | "memory"; title: string; hint: string; example: string }[] = [
  {
    kind: "alma",
    key: "soul",
    title: "Alma",
    hint: "Quem você é e como quer ser tratado. Muda pouco.",
    example: "Ex.: Mora em Juiz de Fora (MG).",
  },
  {
    kind: "memoria",
    key: "memory",
    title: "Memória",
    hint: "Contexto em andamento: projetos, planos, situação atual. O que se firmar aqui sobe para a alma.",
    example: "Ex.: Está migrando o notebook para o Linux.",
  },
];

function MemoryRow({
  item,
  busy,
  onSave,
  onDelete,
}: {
  item: MemoryItem;
  busy: boolean;
  onSave: (text: string) => Promise<boolean>;
  onDelete: () => void;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  if (draft != null) {
    const save = () => void onSave(draft).then(ok => ok && setDraft(null));
    return (
      <li className="assistant-memory-item is-editing">
        <textarea
          value={draft}
          maxLength={200}
          rows={2}
          aria-label="Editar item"
          autoFocus
          onChange={e => setDraft(e.target.value)}
          onKeyDown={e => {
            if (e.key === "Escape") setDraft(null);
            if (e.key === "Enter" && !e.shiftKey) {
              e.preventDefault();
              save();
            }
          }}
        />
        <div className="assistant-memory-actions">
          <button type="button" className="beta-btn-small" disabled={busy || draft.trim() === ""} onClick={save}>
            <Check size={12} aria-hidden="true" /> Salvar
          </button>
          <button type="button" className="beta-btn-small" onClick={() => setDraft(null)}>
            <X size={12} aria-hidden="true" /> Cancelar
          </button>
        </div>
      </li>
    );
  }
  return (
    <li className="assistant-memory-item">
      <div className="assistant-memory-text">
        <span>{item.text}</span>
        <small>{memorySourceLabel(item.source)}</small>
      </div>
      <div className="assistant-memory-actions">
        <button
          type="button"
          className="assistant-memory-icon"
          title="Editar"
          aria-label={`Editar: ${item.text}`}
          disabled={busy}
          onClick={() => setDraft(item.text)}
        >
          <Pencil size={13} aria-hidden="true" />
        </button>
        <button
          type="button"
          className="assistant-memory-icon"
          title="Apagar"
          aria-label={`Apagar: ${item.text}`}
          disabled={busy}
          onClick={onDelete}
        >
          <Trash2 size={13} aria-hidden="true" />
        </button>
      </div>
    </li>
  );
}

function MemoryFileSection({
  title,
  hint,
  example,
  kind,
  file,
  busy,
  act,
}: {
  title: string;
  hint: string;
  example: string;
  kind: MemoryKind;
  file: MemoryFile;
  busy: boolean;
  act: (action: () => Promise<MemoryView>, fallback: string) => Promise<boolean>;
}) {
  const [draft, setDraft] = useState("");
  const [confirmClear, setConfirmClear] = useState(false);
  const ratio = Math.min(1, file.used / file.limit);
  const full = file.used >= file.limit;
  const add = async () => {
    if (draft.trim() === "") return;
    if (await act(() => assistantApi.memoryAdd(kind, draft), "Não foi possível guardar.")) setDraft("");
  };

  return (
    <section className="assistant-memory-file" aria-label={title}>
      <header className="assistant-memory-head">
        <div>
          <strong>{title}</strong>
          <span>{hint}</span>
        </div>
        <span className={`assistant-memory-usage${ratio >= 0.9 ? " is-high" : ""}`} title={file.path}>
          <span className="assistant-memory-bar" aria-hidden="true">
            <i style={{ width: `${(ratio * 100).toFixed(1)}%` }} />
          </span>
          {file.used.toLocaleString("pt-BR")} / {file.limit.toLocaleString("pt-BR")} caracteres
        </span>
      </header>

      {file.items.length === 0 ? (
        <p className="assistant-muted">Vazia.</p>
      ) : (
        <ul className="assistant-memory-list" aria-label={`Itens: ${title}`}>
          {file.items.map(item => (
            <MemoryRow
              key={item.id}
              item={item}
              busy={busy}
              onSave={text => act(() => assistantApi.memoryUpdate(item.id, text), "Não foi possível salvar.")}
              onDelete={() => void act(() => assistantApi.memoryDelete(item.id), "Não foi possível apagar.")}
            />
          ))}
        </ul>
      )}

      <form
        className="assistant-memory-add"
        onSubmit={e => {
          e.preventDefault();
          void add();
        }}
      >
        <input
          type="text"
          value={draft}
          maxLength={200}
          placeholder={full ? "Cheia: resuma ou apague um item" : example}
          aria-label={`Novo item: ${title}`}
          onChange={e => setDraft(e.target.value)}
        />
        <button type="submit" className="beta-btn-small" disabled={busy || draft.trim() === ""}>
          Adicionar
        </button>
        {file.items.length > 0 &&
          (confirmClear ? (
            <>
              <button
                type="button"
                className="beta-btn-small"
                disabled={busy}
                onClick={() =>
                  void act(() => assistantApi.memoryClear(kind), "Não foi possível apagar.").then(() =>
                    setConfirmClear(false),
                  )
                }
              >
                Confirmar
              </button>
              <button type="button" className="beta-btn-small" onClick={() => setConfirmClear(false)}>
                Cancelar
              </button>
            </>
          ) : (
            <button type="button" className="beta-btn-small" disabled={busy} onClick={() => setConfirmClear(true)}>
              Apagar tudo
            </button>
          ))}
      </form>
    </section>
  );
}

/**
 * Memória do usuário em dois arquivos pequenos (alma e memória), sempre
 * visíveis e editáveis. Conversas não vão para o disco; só estes fatos.
 */
export function MemoryPanel({
  config,
  busy: configBusy,
  onSave,
}: {
  config: AssistantConfig;
  busy: boolean;
  onSave: (patch: Partial<AssistantConfig>) => void;
}) {
  const [view, setView] = useState<MemoryView | null>(null);
  const [busy, setBusy] = useState(false);
  const [curating, setCurating] = useState(false);
  const [message, setMessage] = useState<{ text: string; error: boolean } | null>(null);

  const load = useCallback(async () => {
    try {
      setView(await assistantApi.memory());
    } catch (err) {
      setMessage({ text: errorText(err, "Não foi possível ler a memória."), error: true });
    }
  }, []);

  const act = async (action: () => Promise<MemoryView>, fallback: string): Promise<boolean> => {
    setBusy(true);
    setMessage(null);
    try {
      setView(await action());
      return true;
    } catch (err) {
      setMessage({ text: errorText(err, fallback), error: true });
      return false;
    } finally {
      setBusy(false);
    }
  };

  const curate = async () => {
    setCurating(true);
    setMessage(null);
    try {
      setMessage({ text: curationMessage(await assistantApi.memoryCurate()), error: false });
    } catch (err) {
      setMessage({ text: errorText(err, "A curadoria falhou."), error: true });
    } finally {
      setCurating(false);
      void load();
    }
  };

  const pending = view?.pendingConversations ?? 0;
  const running = curating || view?.curating === true;

  return (
    <details
      className="assistant-settings-item"
      onToggle={e => {
        if ((e.currentTarget as HTMLDetailsElement).open) void load();
      }}
    >
      <SettingsSummary icon={<Brain size={16} />} title="Memória e alma" hint="O que o assistente sabe de você" />
      <div className="assistant-memory">
        <p className="assistant-muted">
          Dois arquivos curtos que o assistente lê em toda conversa: a <strong>alma</strong> (quem você é) e a{" "}
          <strong>memória</strong> (o que está acontecendo). O teto é baixo de propósito, para custar pouco e não
          virar ruído: ao encher, a curadoria resume e sobe para a alma o que se firmou. As conversas em si nunca vão
          para o disco. Tudo aqui é seu: edite, apague ou escreva o que quiser.
        </p>

        <label className="beta-option-row">
          <div>
            <strong>Usar a memória nas respostas</strong>
            <span>Desligado, o assistente não lê nem acrescenta nada à alma e à memória.</span>
          </div>
          <input
            type="checkbox"
            aria-label="Usar a memória nas respostas"
            checked={config.memoryEnabled}
            disabled={configBusy}
            onChange={e => onSave({ memoryEnabled: e.target.checked })}
          />
        </label>
        <label className="beta-option-row">
          <div>
            <strong>Aprender sozinho quando a conversa parar</strong>
            <span>
              Depois de 10 minutos sem falar, uma chamada curta ao seu modelo revisa as trocas novas. Entra no custo e
              no orçamento do assistente.
            </span>
          </div>
          <input
            type="checkbox"
            aria-label="Aprender sozinho quando a conversa parar"
            checked={config.memoryAutoCurate}
            disabled={configBusy || !config.memoryEnabled}
            onChange={e => onSave({ memoryAutoCurate: e.target.checked })}
          />
        </label>

        <div className="assistant-test-row">
          <button
            type="button"
            className="beta-btn-small"
            disabled={running || pending === 0 || !config.memoryEnabled}
            onClick={() => void curate()}
          >
            <Sparkles size={12} aria-hidden="true" />
            {running ? "Aprendendo…" : "Aprender com as conversas"}
          </button>
          <span className="assistant-muted">
            {pending > 0 ? `${plural(pending, "troca nova", "trocas novas")} nesta sessão` : "Nenhuma troca nova nesta sessão"}{" "}
            · última curadoria: {when(view?.lastCurationMs ?? null)}
          </span>
        </div>

        {message && (
          <p className={message.error ? "assistant-error" : "assistant-muted"} role={message.error ? "alert" : "status"}>
            {message.text}
          </p>
        )}

        {view == null ? (
          <p className="assistant-muted">Lendo a memória…</p>
        ) : (
          FILES.map(f => (
            <MemoryFileSection
              key={f.kind}
              title={f.title}
              hint={f.hint}
              example={f.example}
              kind={f.kind}
              file={view[f.key]}
              busy={busy}
              act={act}
            />
          ))
        )}
      </div>
    </details>
  );
}
