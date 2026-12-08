import { useCallback, useEffect, useMemo, useState } from "react";
import { SparklineChart } from "../Charts";
import {
  assistantApi,
  errorText,
  formatCost,
  type AssistantConfig,
  type BudgetState,
  type UsageSummary,
} from "./assistantApi";
import { quantia } from "../appShared";

const KIND_LABEL: Record<string, string> = {
  chat: "Conversa",
  vision: "Visão (print)",
  web: "Busca na web",
  embed: "Índice do vault",
};

function kindLabel(kind: string): string {
  return KIND_LABEL[kind] ?? kind;
}

function formatWhen(ms: number): string {
  return new Date(ms).toLocaleString("pt-BR", {
    day: "2-digit",
    month: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  });
}

function formatTokens(prompt: number | null, completion: number | null): string {
  if (prompt == null && completion == null) return "Indisponível";
  const p = prompt != null ? prompt.toLocaleString("pt-BR") : "?";
  const c = completion != null ? completion.toLocaleString("pt-BR") : "?";
  return `${p} → ${c}`;
}

function BudgetField({
  label,
  hint,
  value,
  onCommit,
  disabled,
}: {
  label: string;
  hint: string;
  value: number;
  onCommit: (next: number) => void;
  disabled: boolean;
}) {
  const [text, setText] = useState(() => (value > 0 ? String(value) : ""));
  useEffect(() => setText(value > 0 ? String(value) : ""), [value]);
  const commit = () => {
    const parsed = text.trim() === "" ? 0 : Number(text.replace(",", "."));
    if (Number.isFinite(parsed) && parsed >= 0 && parsed !== value) onCommit(parsed);
    else setText(value > 0 ? String(value) : "");
  };
  return (
    <label className="assistant-field">
      <span>{label}</span>
      <input
        type="text"
        inputMode="decimal"
        placeholder="Sem limite"
        value={text}
        disabled={disabled}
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

export function UsagePanel({
  config,
  budget,
  busy,
  onSave,
}: {
  config: AssistantConfig;
  budget: BudgetState | null;
  busy: boolean;
  onSave: (patch: Partial<AssistantConfig>) => void;
}) {
  const [summary, setSummary] = useState<UsageSummary | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      setSummary(await assistantApi.usage());
      setError(null);
    } catch (err) {
      setError(errorText(err, "Não foi possível ler o histórico de custos local."));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const daily = useMemo(() => summary?.byDay.map(b => b.costUsd) ?? [], [summary]);
  const dailyMax = useMemo(() => Math.max(0.0001, ...daily), [daily]);
  const hasData = (summary?.requests30 ?? 0) > 0 || (summary?.recent.length ?? 0) > 0;

  return (
    <div className="assistant-panel-grid">
      <section className="assistant-section" aria-labelledby="assistant-cost-title">
        <header className="assistant-section-head">
          <h3 id="assistant-cost-title">Gasto local com o OpenRouter</h3>
          <button type="button" className="beta-btn-small" onClick={() => void load()} disabled={loading}>
            {loading ? "Lendo…" : "Atualizar"}
          </button>
        </header>
        <p className="assistant-muted">
          Calculado a partir do custo que o próprio OpenRouter devolve em cada resposta. Fica só neste
          computador, sem nenhum texto das conversas.
        </p>
        {error && (
          <p className="assistant-error" role="alert">
            {error}
          </p>
        )}
        {budget?.message && (
          <p className={budget.blocked ? "assistant-error" : "assistant-warning"} role="status">
            {budget.message}
          </p>
        )}
        {summary && !hasData && !error && (
          <p className="assistant-empty">Nenhuma pergunta registrada ainda. Os custos aparecem aqui após o primeiro uso.</p>
        )}
        {summary && hasData && (
          <>
            <div className="assistant-kpis">
              <div>
                <small>HOJE</small>
                <strong>{formatCost(summary.todayUsd)}</strong>
              </div>
              <div>
                <small>ESTE MÊS</small>
                <strong>{formatCost(summary.monthUsd)}</strong>
              </div>
              <div>
                <small>7 DIAS</small>
                <strong>{formatCost(summary.last7Usd)}</strong>
              </div>
              <div>
                <small>30 DIAS</small>
                <strong>{formatCost(summary.last30Usd)}</strong>
              </div>
              <div>
                <small>POR PERGUNTA (MÉDIA)</small>
                <strong>{formatCost(summary.avgPerQuestionUsd)}</strong>
              </div>
              <div>
                <small>PERGUNTAS · 30 DIAS</small>
                <strong>{summary.questions30.toLocaleString("pt-BR")}</strong>
              </div>
            </div>
            {summary.unknownCost30 > 0 && (
              <p className="assistant-muted">
                {quantia(summary.unknownCost30, "requisição", "requisições")} sem custo informado pelo provedor — ficam fora dos
                totais em vez de contar como zero.
              </p>
            )}
            {daily.length >= 2 && (
              <div className="assistant-chart">
                <small>CUSTO POR DIA · ÚLTIMOS 30 DIAS</small>
                <SparklineChart
                  data={daily}
                  min={0}
                  max={dailyMax}
                  height={56}
                  showGrid
                  ariaLabel="Custo diário do assistente nos últimos 30 dias"
                />
              </div>
            )}
          </>
        )}
      </section>

      {summary && hasData && (
        <section className="assistant-section" aria-labelledby="assistant-breakdown-title">
          <h3 id="assistant-breakdown-title">Onde o dinheiro vai</h3>
          <div className="assistant-split">
            <div>
              <small className="assistant-label">POR MODELO</small>
              <ul className="assistant-bars">
                {summary.byModel.map(b => (
                  <li key={b.key}>
                    <span title={b.key}>{b.key}</span>
                    <b>{formatCost(b.costUsd)}</b>
                    <small>{b.requests} req.</small>
                  </li>
                ))}
              </ul>
            </div>
            <div>
              <small className="assistant-label">POR TIPO</small>
              <ul className="assistant-bars">
                {summary.byKind.map(b => (
                  <li key={b.key}>
                    <span>{kindLabel(b.key)}</span>
                    <b>{formatCost(b.costUsd)}</b>
                    <small>{b.requests} req.</small>
                  </li>
                ))}
              </ul>
            </div>
          </div>
        </section>
      )}

      <section className="assistant-section" aria-labelledby="assistant-budget-title">
        <h3 id="assistant-budget-title">Orçamento</h3>
        <p className="assistant-muted">
          Ao atingir o limite o assistente recusa novas perguntas e avisa. Aos 80% ele alerta. Deixe vazio para
          não limitar.
        </p>
        <div className="assistant-fields-row">
          <BudgetField
            label="Limite diário (US$)"
            hint="Zera à meia-noite."
            value={config.dailyBudgetUsd}
            disabled={busy}
            onCommit={v => onSave({ dailyBudgetUsd: v })}
          />
          <BudgetField
            label="Limite mensal (US$)"
            hint="Zera no dia 1º."
            value={config.monthlyBudgetUsd}
            disabled={busy}
            onCommit={v => onSave({ monthlyBudgetUsd: v })}
          />
        </div>
      </section>

      {summary && summary.recent.length > 0 && (
        <section className="assistant-section" aria-labelledby="assistant-recent-title">
          <h3 id="assistant-recent-title">Últimas requisições</h3>
          <div className="assistant-table-wrap">
            <table className="assistant-table">
              <thead>
                <tr>
                  <th>Quando</th>
                  <th>Tipo</th>
                  <th>Modelo</th>
                  <th>Tokens</th>
                  <th>Custo</th>
                  <th>Tempo</th>
                </tr>
              </thead>
              <tbody>
                {summary.recent.map((r, i) => (
                  <tr key={`${r.tsMs}-${i}`} className={r.ok ? "" : "is-failed"}>
                    <td>{formatWhen(r.tsMs)}</td>
                    <td>{kindLabel(r.kind)}</td>
                    <td title={r.provider ? `via ${r.provider}` : undefined}>{r.model}</td>
                    <td>{formatTokens(r.promptTokens, r.completionTokens)}</td>
                    <td>{formatCost(r.costUsd)}</td>
                    <td>{(r.latencyMs / 1000).toLocaleString("pt-BR", { maximumFractionDigits: 1 })} s</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </section>
      )}
    </div>
  );
}
