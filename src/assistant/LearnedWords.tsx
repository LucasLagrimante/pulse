import { listen } from "@tauri-apps/api/event";
import { Check, Pencil, X } from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";
import {
  assistantApi,
  errorText,
  VOCABULARY_CHUNK_EVENT,
  VOCABULARY_FINISHED_EVENT,
  VOCABULARY_PROGRESS_EVENT,
  type AssistantStatus,
  type LearnedVocabulary,
  type LearnedWord,
  type LearnChunk,
  type LearnOutcome,
  type LearnProgress,
  type ModelVocabulary,
  type VocabularySuspect,
} from "./assistantApi";

/** Mesmo limite de `MAX_WORD_CHARS` em vocabulary/learn.rs. */
const MAX_WORD_CHARS = 50;
const AUTO_REFERENCE = "";
/** Precisão relativa dos modelos de voz (igual a `stt_accuracy` no Rust). */
const STT_ACCURACY: Record<string, number> = {
  "parakeet-ultra-int8": 1,
  "whisper-turbo": 2,
  "parakeet-ultra-fp32": 3,
};

/** Mais fortes primeiro: mais erradas, depois mais recentes. */
const byStrength = <T extends { count: number; lastSeen?: number }>(a: T, b: T) =>
  b.count - a.count || (b.lastSeen ?? 0) - (a.lastSeen ?? 0);

const activeSuspects = (v: ModelVocabulary | undefined): VocabularySuspect[] =>
  (v?.suspects ?? []).filter(s => !s.dismissed).sort(byStrength);

const answerKey = (modelId: string, heardAs: string) => `${modelId}\u0000${heardAs}`;

function plural(n: number, one: string, many: string): string {
  return `${n.toLocaleString("pt-BR")} ${n === 1 ? one : many}`;
}

/**
 * Palavras que o modelo de voz errou, aprendidas dos ditados e das reuniões
 * gravadas: um modelo mais preciso retranscreve o áudio, a IA compara e o
 * Pulse guarda os termos conferidos. Uma lista só, que vale no ditado e na
 * reunião, para o modelo que errou.
 */
export function LearnedWords({ status }: { status: AssistantStatus }) {
  const [vocabulary, setVocabulary] = useState<LearnedVocabulary | null>(null);
  const [running, setRunning] = useState(false);
  const [progress, setProgress] = useState<LearnProgress | null>(null);
  const [outcome, setOutcome] = useState<LearnOutcome | null>(null);
  const [pending, setPending] = useState<{ dictations: number; meetings: number } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [editing, setEditing] = useState<{ modelId: string; word: string } | null>(null);
  const [draft, setDraft] = useState("");
  const [answers, setAnswers] = useState<Record<string, string>>({});

  const sttModels = useMemo(() => status.models.filter(m => m.kind === "stt"), [status.models]);
  const currentModel =
    sttModels.find(m => m.installed && m.id === status.config.sttModel)?.id ?? sttModels.find(m => m.installed)?.id;
  const modelName = useCallback((id: string) => sttModels.find(m => m.id === id)?.label ?? id, [sttModels]);

  const refreshStatus = useCallback(async () => {
    try {
      const s = await assistantApi.vocabularyStatus();
      setRunning(s.running);
      setProgress(s.progress);
      setPending({ dictations: s.pending, meetings: s.pendingMeetings ?? 0 });
      if (!s.running) setOutcome(s.last);
    } catch {
      // sem estado: o botão continua disponível
    }
  }, []);

  useEffect(() => {
    let alive = true;
    void assistantApi
      .vocabularyGet()
      .then(v => alive && setVocabulary(v))
      .catch(() => undefined);
    void refreshStatus();
    const stops: Promise<() => void>[] = [
      listen<LearnProgress>(VOCABULARY_PROGRESS_EVENT, ev => {
        if (!alive) return;
        setRunning(true);
        setProgress(ev.payload);
      }),
      listen<LearnChunk>(VOCABULARY_CHUNK_EVENT, ev => {
        if (!alive) return;
        setOutcome({ report: ev.payload.report, error: null });
        setPending({ dictations: ev.payload.pending, meetings: ev.payload.pendingMeetings ?? 0 });
        void assistantApi.vocabularyGet().then(v => alive && setVocabulary(v));
      }),
      listen<LearnOutcome>(VOCABULARY_FINISHED_EVENT, ev => {
        if (!alive) return;
        setRunning(false);
        setProgress(null);
        setOutcome(ev.payload);
        void assistantApi.vocabularyGet().then(v => alive && setVocabulary(v));
        void refreshStatus();
      }),
    ];
    return () => {
      alive = false;
      stops.forEach(p => void p.then(stop => stop()).catch(() => undefined));
    };
  }, [refreshStatus]);

  const installedRefs = sttModels.filter(m => m.installed);
  const autoReference = installedRefs
    .filter(m => m.id !== currentModel && (STT_ACCURACY[m.id] ?? 0) > (STT_ACCURACY[currentModel ?? ""] ?? 0))
    .sort((a, b) => (STT_ACCURACY[b.id] ?? 0) - (STT_ACCURACY[a.id] ?? 0))[0];

  const modelIds = useMemo(
    () =>
      Object.entries(vocabulary?.models ?? {})
        .filter(([, v]) => (v?.words ?? []).length > 0 || activeSuspects(v).length > 0)
        .map(([id]) => id)
        .sort((a, b) => Number(b === currentModel) - Number(a === currentModel) || modelName(a).localeCompare(modelName(b))),
    [vocabulary, currentModel, modelName],
  );

  const summary = useMemo(() => {
    const report = outcome?.report;
    if (!report) return null;
    const meetingLines = report.meetingLines ?? 0;
    if (report.analyzed === 0 && meetingLines === 0) {
      return report.withoutReference.length > 0 ? null : "Nada novo para ler nos ditados e reuniões.";
    }
    const all = (perModel: Record<string, string[]>) => Object.values(perModel).flat();
    const learned = all(report.learned);
    const reinforced = all(report.reinforced);
    const suspected = all(report.suspects);
    return [
      `${[
        report.analyzed > 0 ? plural(report.analyzed, "ditado lido", "ditados lidos") : "",
        meetingLines > 0 ? plural(meetingLines, "fala de reunião lida", "falas de reunião lidas") : "",
      ]
        .filter(Boolean)
        .join(" e ")}.`,
      learned.length > 0 ? `Aprendidas: ${learned.join(", ")}.` : "Nenhuma palavra nova.",
      reinforced.length > 0 ? `Erradas de novo: ${reinforced.join(", ")}.` : "",
      suspected.length > 0 ? `A revisar: ${suspected.join(", ")}.` : "",
      report.cancelled ? "Interrompido." : "",
    ]
      .filter(Boolean)
      .join(" ");
  }, [outcome]);

  const apply = async (action: Promise<LearnedVocabulary>, fallback: string) => {
    setError(null);
    try {
      setVocabulary(await action);
    } catch (err) {
      setError(errorText(err, fallback));
    }
  };

  const learn = async () => {
    setError(null);
    setRunning(true);
    setProgress(null);
    setOutcome(null);
    try {
      await assistantApi.vocabularyLearn();
    } catch {
      // O resultado chega pelo evento; um erro sem ele é execução já em andamento.
      await refreshStatus();
    }
  };

  const saveEdit = async () => {
    const current = editing;
    const newWord = draft.trim();
    setEditing(null);
    if (!current || !newWord || newWord === current.word) return;
    await apply(
      assistantApi.vocabularyRenameWord(current.modelId, current.word, newWord),
      "Não foi possível corrigir a palavra.",
    );
  };

  const resolve = async (modelId: string, heardAs: string) => {
    const key = answerKey(modelId, heardAs);
    const word = (answers[key] ?? "").trim();
    if (!word) return;
    await apply(assistantApi.vocabularyResolveSuspect(modelId, heardAs, word), "Não foi possível salvar a palavra.");
    setAnswers(({ [key]: _ignored, ...rest }) => rest);
  };

  const blockPrefix =
    progress?.block && progress.totalBlocks && progress.totalBlocks > 1
      ? `Bloco ${progress.block} de ${progress.totalBlocks} · `
      : "";
  const progressText = progress
    ? progress.phase === "transcribing"
      ? `${blockPrefix}Retranscrevendo com o modelo de referência · ${Math.min(progress.done + 1, progress.total)} de ${progress.total}`
      : `${blockPrefix}Comparando com a IA · lote ${Math.min(progress.done + 1, Math.max(progress.total, 1))} de ${Math.max(progress.total, 1)}`
    : "Começando…";

  const renderWord = (modelId: string, w: LearnedWord) =>
    editing?.modelId === modelId && editing.word === w.word ? (
      <input
        key={w.word}
        type="text"
        className="dm-input lw-edit"
        aria-label={`Nova grafia de ${w.word}`}
        autoFocus
        value={draft}
        maxLength={MAX_WORD_CHARS}
        onChange={e => setDraft(e.target.value)}
        onBlur={() => void saveEdit()}
        onKeyDown={e => {
          if (e.key === "Enter") void saveEdit();
          else if (e.key === "Escape") setEditing(null);
        }}
      />
    ) : (
      <span
        key={w.word}
        className="lw-word"
        title={[
          `Errada ${plural(w.count, "vez", "vezes")} (ditados e reuniões)`,
          w.heardAs.length > 0 ? `O modelo escreveu: ${w.heardAs.join(", ")}` : "",
        ]
          .filter(Boolean)
          .join("\n")}
      >
        <span className="lw-word-text">{w.word}</span>
        <span className="lw-count" aria-label={`errada ${w.count} vezes`}>
          ×{w.count}
        </span>
        {w.heardAs[0] && <span className="lw-heard">“{w.heardAs[0]}”</span>}
        <button
          type="button"
          className="lw-icon-btn"
          disabled={running}
          aria-label={`Corrigir a grafia de ${w.word}`}
          title="Corrigir a grafia"
          onClick={() => {
            setEditing({ modelId, word: w.word });
            setDraft(w.word);
          }}
        >
          <Pencil size={12} />
        </button>
        <button
          type="button"
          className="lw-icon-btn"
          disabled={running}
          aria-label={`Remover ${w.word}`}
          title="Remover"
          onClick={() => void apply(assistantApi.vocabularyRemoveWord(modelId, w.word), "Não foi possível remover.")}
        >
          <X size={12} />
        </button>
      </span>
    );

  const renderSuspect = (modelId: string, s: VocabularySuspect) => {
    const key = answerKey(modelId, s.heardAs);
    return (
      <li key={key} className="lw-suspect">
        <div className="lw-suspect-text">
          <strong>{s.heardAs}</strong> <span className="lw-count">×{s.count}</span>
          {s.context && <small title={s.context}>“{s.context}”</small>}
        </div>
        <div className="dm-inline-form">
          <input
            type="text"
            className="dm-input"
            aria-label={`Grafia certa de ${s.heardAs}`}
            placeholder="Grafia certa"
            maxLength={MAX_WORD_CHARS}
            disabled={running}
            value={answers[key] ?? ""}
            onChange={e => setAnswers(cur => ({ ...cur, [key]: e.target.value }))}
            onKeyDown={e => {
              if (e.key === "Enter") void resolve(modelId, s.heardAs);
            }}
          />
          <button
            type="button"
            className="dm-btn dm-btn-sm dm-btn-primary"
            disabled={running || !(answers[key] ?? "").trim()}
            aria-label={`Salvar a grafia de ${s.heardAs}`}
            onClick={() => void resolve(modelId, s.heardAs)}
          >
            <Check size={13} /> Salvar
          </button>
          <button
            type="button"
            className="dm-btn dm-btn-sm"
            disabled={running}
            onClick={() =>
              void apply(assistantApi.vocabularyDismissSuspect(modelId, s.heardAs), "Não foi possível ignorar.")
            }
          >
            Ignorar
          </button>
        </div>
      </li>
    );
  };

  const missingReference = outcome?.report?.withoutReference ?? [];

  return (
    <div className="lw">
      <div className="lw-run">
        <div className="lw-run-text">
          <strong>Aprender com o histórico</strong>
          <span>
            Um modelo de voz mais preciso relê os ditados e as reuniões gravadas ainda não lidos; a IA do ditado compara
            em blocos curtos (até 15 ditados ou blocos de reunião) e devolve o resultado a cada etapa, sem reenviar o
            que já foi revisado. Só texto vai à IA, nunca áudio.
          </span>
        </div>
        <div className="lw-run-controls">
          <label className="dm-field lw-ref">
            <span>Modelo de referência</span>
            <select
              className="dm-select"
              aria-label="Modelo de referência"
              value={vocabulary?.referenceModel ?? AUTO_REFERENCE}
              disabled={running}
              onChange={e =>
                void apply(
                  assistantApi.vocabularySetReference(e.target.value || null),
                  "Não foi possível trocar o modelo de referência.",
                )
              }
            >
              <option value={AUTO_REFERENCE}>
                Automático{autoReference ? ` (${autoReference.label})` : " (só texto polido)"}
              </option>
              {installedRefs
                .filter(m => m.id !== currentModel)
                .map(m => (
                  <option key={m.id} value={m.id}>
                    {m.label}
                  </option>
                ))}
            </select>
          </label>
          {running ? (
            <button type="button" className="dm-btn" onClick={() => void assistantApi.vocabularyCancel()}>
              Parar
            </button>
          ) : (
            <button
              type="button"
              className="dm-btn dm-btn-primary"
              disabled={!status.keyConfigured}
              onClick={() => void learn()}
            >
              Aprender agora
            </button>
          )}
        </div>
      </div>

      {!running && pending && pending.dictations + pending.meetings > 0 && (
        <p className="dm-muted lw-hint">
          Ainda não lidos:{" "}
          {[
            pending.dictations > 0 ? plural(pending.dictations, "ditado", "ditados") : "",
            pending.meetings > 0 ? plural(pending.meetings, "reunião", "reuniões") : "",
          ]
            .filter(Boolean)
            .join(" e ")}
          .
        </p>
      )}
      {!status.keyConfigured && (
        <p className="dm-warn" role="status">
          Configure a chave do OpenRouter na aba Assistente: é a IA que compara os textos.
        </p>
      )}
      {!autoReference && !vocabulary?.referenceModel && status.keyConfigured && (
        <p className="dm-muted lw-hint">
          Sem um segundo modelo de voz instalado, o aprendizado compara só com o texto polido pela IA. Instale outro
          modelo (ex.: Parakeet Ultra completo ou Whisper Turbo) em Assistente → Configuração → Modelos de voz para comparar o
          áudio.
        </p>
      )}
      {running && (
        <p className="lw-progress" role="status">
          <span className="lw-spinner" aria-hidden="true" />
          {progressText}
        </p>
      )}
      {summary && (
        <p className="lw-summary" role="status">
          {running ? `Até agora: ${summary}` : summary}
        </p>
      )}
      {!running && missingReference.length > 0 && (
        <p className="dm-warn" role="status">
          Ditados e reuniões de {missingReference.map(modelName).join(", ")} ficaram para depois: falta um modelo mais
          preciso para comparar o áudio.
        </p>
      )}
      {(error || outcome?.error) && (
        <p className="dm-error" role="alert">
          {error ?? outcome?.error}
        </p>
      )}

      {modelIds.length === 0 ? (
        <p className="dm-muted">Nenhuma palavra aprendida ainda.</p>
      ) : (
        modelIds.map(modelId => {
          const v = vocabulary?.models?.[modelId];
          const words = [...(v?.words ?? [])].sort(byStrength);
          const suspects = activeSuspects(v);
          return (
            <section key={modelId} className="lw-model" aria-label={`Palavras aprendidas de ${modelName(modelId)}`}>
              <header className="lw-model-head">
                <span>
                  <strong>{modelName(modelId)}</strong>
                  {modelId === currentModel && <span className="dm-badge-ok">em uso</span>}
                  <small>{plural(words.length, "palavra", "palavras")}</small>
                </span>
                <button
                  type="button"
                  className="dm-btn dm-btn-sm"
                  disabled={running}
                  onClick={() => void apply(assistantApi.vocabularyClear(modelId), "Não foi possível limpar.")}
                >
                  Limpar
                </button>
              </header>
              {words.length > 0 && <div className="lw-words">{words.map(w => renderWord(modelId, w))}</div>}
              {suspects.length > 0 && (
                <div className="lw-suspects">
                  <span className="lw-suspects-title">
                    A revisar ({suspects.length}) — a IA achou estranho, mas não soube a grafia certa
                  </span>
                  <ul>{suspects.map(s => renderSuspect(modelId, s))}</ul>
                </div>
              )}
            </section>
          );
        })
      )}
    </div>
  );
}
