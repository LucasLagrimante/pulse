// Popup "Transcrições" da Barra Superior do Shell: últimos ditados e reuniões
// com cópia em um clique. Os dados vêm dos mesmos comandos do módulo Assistente.
import { invoke } from "@tauri-apps/api/core";
import { Check, Copy, ExternalLink, FileText, FolderOpen, Mic, RefreshCw, Users, Volume2 } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { assistantApi, type DictationEntry, type MeetingInfo } from "./assistant/assistantApi";
import "./ShellTranscriptsPanel.css";

export const RECENT_DICTATIONS = 6;
export const RECENT_MEETINGS = 4;
const COPIED_MS = 1800;

/** Texto que o ditado entregou: o pós-processado quando existe, senão o bruto. */
export function dictationText(entry: Pick<DictationEntry, "finalText" | "rawText">): string {
  const final = typeof entry.finalText === "string" ? entry.finalText.trim() : "";
  if (final) return final;
  return typeof entry.rawText === "string" ? entry.rawText.trim() : "";
}

/** Ditados com texto, do mais recente para o mais antigo. */
export function recentDictations(entries: unknown, limit = RECENT_DICTATIONS): DictationEntry[] {
  if (!Array.isArray(entries)) return [];
  return entries
    .filter((e): e is DictationEntry =>
      e != null && typeof e === "object" && typeof (e as DictationEntry).id === "number" &&
      Number.isFinite((e as DictationEntry).createdAtMs) && dictationText(e as DictationEntry) !== "")
    .sort((a, b) => b.createdAtMs - a.createdAtMs)
    .slice(0, limit);
}

/** Reuniões já transcritas (gravação em curso não tem texto para copiar). */
export function recentMeetings(meetings: unknown, limit = RECENT_MEETINGS): MeetingInfo[] {
  if (!Array.isArray(meetings)) return [];
  return meetings
    .filter((m): m is MeetingInfo =>
      m != null && typeof m === "object" && typeof (m as MeetingInfo).name === "string" &&
      Number.isFinite((m as MeetingInfo).timestampMs) && (m as MeetingInfo).state !== "recording")
    .sort((a, b) => b.timestampMs - a.timestampMs)
    .slice(0, limit);
}

/** "hoje 14:32", "ontem 09:10" ou "12/12 18:05". */
export function formatWhen(ms: number, now = new Date()): string {
  if (!Number.isFinite(ms)) return "data indisponível";
  const date = new Date(ms);
  const time = date.toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" });
  const startOfDay = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const days = Math.round((startOfDay(now) - startOfDay(date)) / 86_400_000);
  if (days === 0) return `hoje ${time}`;
  if (days === 1) return `ontem ${time}`;
  return `${date.toLocaleDateString("pt-BR", { day: "2-digit", month: "2-digit" })} ${time}`;
}

export function formatDuration(secs: number): string | null {
  if (!Number.isFinite(secs) || secs <= 0) return null;
  const minutes = Math.round(secs / 60);
  if (minutes < 1) return `${Math.round(secs)} s`;
  if (minutes < 60) return `${minutes} min`;
  return `${Math.floor(minutes / 60)} h ${String(minutes % 60).padStart(2, "0")}`;
}

/** Primeiro arquivo de áudio gravado da reunião (ex.: `eu-001.wav`). */
export function meetingAudioFile(files: unknown): string | null {
  if (!Array.isArray(files)) return null;
  const wavs = files
    .filter((f): f is string => typeof f === "string" && f.toLowerCase().endsWith(".wav"))
    .sort((a, b) => a.localeCompare(b));
  return wavs[0] ?? null;
}

const errorText = (error: unknown) =>
  typeof error === "string" && error.trim() ? error : "Não foi possível ler as transcrições.";

type Loaded = { dictations: DictationEntry[]; meetings: MeetingInfo[]; dictationError: string | null; meetingError: string | null };

export function ShellTranscriptsPanel({ isForeground }: { isForeground: boolean | null }) {
  const [data, setData] = useState<Loaded | null>(null);
  const [loading, setLoading] = useState(false);
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const disposed = useRef(false);
  const copiedTimer = useRef(0);

  useEffect(() => {
    disposed.current = false;
    return () => {
      disposed.current = true;
      window.clearTimeout(copiedTimer.current);
    };
  }, []);

  const load = useCallback(() => {
    setLoading(true);
    void Promise.allSettled([assistantApi.dictationHistory(RECENT_DICTATIONS * 2), assistantApi.meetingList()])
      .then(([dictations, meetings]) => {
        if (disposed.current) return;
        setData({
          dictations: dictations.status === "fulfilled" ? recentDictations(dictations.value) : [],
          meetings: meetings.status === "fulfilled" ? recentMeetings(meetings.value) : [],
          dictationError: dictations.status === "rejected" ? errorText(dictations.reason) : null,
          meetingError: meetings.status === "rejected" ? errorText(meetings.reason) : null,
        });
      })
      .finally(() => {
        if (!disposed.current) setLoading(false);
      });
  }, []);

  // Relê sempre que o popup volta ao primeiro plano: o ditado novo aparece na hora.
  useEffect(() => {
    if (isForeground === false) return;
    load();
  }, [isForeground, load]);

  const markCopied = (key: string) => {
    setCopiedKey(key);
    window.clearTimeout(copiedTimer.current);
    copiedTimer.current = window.setTimeout(() => {
      if (!disposed.current) setCopiedKey(prev => (prev === key ? null : prev));
    }, COPIED_MS);
  };

  const copy = async (key: string, read: () => Promise<string>) => {
    setMessage(null);
    setBusyKey(key);
    try {
      const text = (await read()).trim();
      if (!text) {
        setMessage("Esta gravação ainda não tem texto para copiar.");
        return;
      }
      await navigator.clipboard.writeText(text);
      markCopied(key);
    } catch (error) {
      setMessage(typeof error === "string" && error.trim() ? error : "Não foi possível copiar para a área de transferência.");
    } finally {
      if (!disposed.current) setBusyKey(null);
    }
  };

  const openMeetingFolder = (name: string) => {
    setMessage(null);
    assistantApi.meetingOpenFolder(name).catch(error => {
      setMessage(typeof error === "string" && error.trim() ? error : "Não foi possível abrir a pasta da reunião.");
    });
  };

  const openMeetingAudio = (name: string, file: string) => {
    setMessage(null);
    assistantApi.meetingOpenFile(name, file).catch(error => {
      setMessage(typeof error === "string" && error.trim() ? error : "Não foi possível abrir o áudio da reunião.");
    });
  };

  const openDictationFolder = (id?: number) => {
    setMessage(null);
    assistantApi.dictationOpenFolder(id).catch(error => {
      setMessage(typeof error === "string" && error.trim() ? error : "Não foi possível abrir a pasta dos ditados.");
    });
  };

  const openDictationAudio = (id: number) => {
    setMessage(null);
    assistantApi.dictationOpenAudio(id).catch(error => {
      setMessage(typeof error === "string" && error.trim() ? error : "Não foi possível abrir o áudio do ditado.");
    });
  };

  const openAssistant = () => {
    void invoke("shell_topbar_hide_popup").catch(() => undefined);
    void invoke("show_main_module", { module: "Assistente" }).catch(() => undefined);
  };

  const copyIcon = (key: string) =>
    busyKey === key ? (
      <RefreshCw size={12} aria-hidden="true" className="is-spinning" />
    ) : copiedKey === key ? (
      <Check size={12} aria-hidden="true" />
    ) : (
      <Copy size={12} aria-hidden="true" />
    );

  if (data == null) {
    return (
      <section className="shell-transcripts" aria-label="Transcrições recentes">
        <p className="shell-transcripts-muted">Lendo transcrições…</p>
      </section>
    );
  }

  return (
    <section className="shell-transcripts" aria-label="Transcrições recentes">
      <div className="flyout-section-title">
        <span>DITADOS</span>
        <div className="shell-transcripts-header-actions">
          <button
            type="button"
            className="shell-transcripts-icon-btn"
            title="Abrir pasta dos ditados"
            aria-label="Abrir pasta dos ditados"
            onClick={() => openDictationFolder()}
          >
            <FolderOpen size={12} aria-hidden="true" />
          </button>
          <button
            type="button"
            className="shell-transcripts-icon-btn"
            title="Atualizar"
            aria-label="Atualizar transcrições"
            disabled={loading}
            onClick={load}
          >
            <RefreshCw size={12} aria-hidden="true" className={loading ? "is-spinning" : undefined} />
          </button>
        </div>
      </div>
      {data.dictationError ? (
        <p className="shell-transcripts-muted">Histórico de ditado indisponível: {data.dictationError}</p>
      ) : data.dictations.length === 0 ? (
        <p className="shell-transcripts-muted">Nenhum ditado ainda.</p>
      ) : (
        <ul className="shell-transcripts-list">
          {data.dictations.map(entry => {
            const key = `d:${entry.id}`;
            const text = dictationText(entry);
            return (
              <li key={key} className="shell-transcripts-meeting">
                <button
                  type="button"
                  className={`shell-transcripts-row${copiedKey === key ? " is-copied" : ""}`}
                  title="Copiar texto do ditado"
                  onClick={() => void copy(key, () => Promise.resolve(text))}
                >
                  <Mic size={13} aria-hidden="true" />
                  <span className="shell-transcripts-body">
                    <span className="shell-transcripts-text">{text}</span>
                    <small>{formatWhen(entry.createdAtMs)}</small>
                  </span>
                  <span className="shell-transcripts-action" aria-label={copiedKey === key ? "Copiado" : "Copiar"}>
                    {copyIcon(key)}
                  </span>
                </button>
                {entry.hasAudio && (
                  <div className="shell-transcripts-meeting-actions">
                    <button
                      type="button"
                      className="shell-transcripts-summary"
                      title="Abrir a gravação de áudio original deste ditado"
                      onClick={() => openDictationAudio(entry.id)}
                    >
                      <Volume2 size={11} aria-hidden="true" />
                      Abrir áudio
                    </button>
                    <button
                      type="button"
                      className="shell-transcripts-summary"
                      title="Mostrar o arquivo de áudio deste ditado na pasta"
                      onClick={() => openDictationFolder(entry.id)}
                    >
                      <FolderOpen size={11} aria-hidden="true" />
                      Abrir pasta
                    </button>
                  </div>
                )}
              </li>
            );
          })}
        </ul>
      )}

      <div className="flyout-section-title shell-transcripts-section">
        <span>REUNIÕES</span>
      </div>
      {data.meetingError ? (
        <p className="shell-transcripts-muted">Reuniões indisponíveis: {data.meetingError}</p>
      ) : data.meetings.length === 0 ? (
        <p className="shell-transcripts-muted">Nenhuma reunião transcrita ainda.</p>
      ) : (
        <ul className="shell-transcripts-list">
          {data.meetings.map(meeting => {
            const key = `m:${meeting.name}`;
            const summaryKey = `s:${meeting.name}`;
            const duration = formatDuration(meeting.durationSecs);
            const hasSummary = meeting.state === "summarized";
            const audioFile = meetingAudioFile(meeting.files);
            return (
              <li key={key} className="shell-transcripts-meeting">
                <button
                  type="button"
                  className={`shell-transcripts-row${copiedKey === key ? " is-copied" : ""}`}
                  title="Copiar transcrição completa da reunião"
                  disabled={busyKey != null}
                  onClick={() => void copy(key, () => assistantApi.meetingTranscript(meeting.name))}
                >
                  <Users size={13} aria-hidden="true" />
                  <span className="shell-transcripts-body">
                    <span className="shell-transcripts-text">{meeting.preview?.trim() || meeting.name}</span>
                    <small>
                      {formatWhen(meeting.timestampMs)}
                      {duration ? ` · ${duration}` : ""}
                      {meeting.state === "finishing" || meeting.state === "unfinished" ? " · transcrição parcial" : ""}
                    </small>
                  </span>
                  <span className="shell-transcripts-action" aria-label={copiedKey === key ? "Copiado" : "Copiar"}>
                    {copyIcon(key)}
                  </span>
                </button>
                <div className="shell-transcripts-meeting-actions">
                  {audioFile && (
                    <button
                      type="button"
                      className="shell-transcripts-summary"
                      title={`Abrir a gravação de áudio (${audioFile})`}
                      onClick={() => openMeetingAudio(meeting.name, audioFile)}
                    >
                      <Volume2 size={11} aria-hidden="true" />
                      Abrir áudio
                    </button>
                  )}
                  <button
                    type="button"
                    className="shell-transcripts-summary"
                    title="Abrir a pasta desta reunião no gerenciador de arquivos"
                    onClick={() => openMeetingFolder(meeting.name)}
                  >
                    <FolderOpen size={11} aria-hidden="true" />
                    Abrir pasta
                  </button>
                  {hasSummary && (
                    <button
                      type="button"
                      className="shell-transcripts-summary"
                      title="Copiar resumo da reunião"
                      disabled={busyKey != null}
                      onClick={() => void copy(summaryKey, () => assistantApi.meetingReadSummary(meeting.name))}
                    >
                      {copiedKey === summaryKey ? <Check size={11} aria-hidden="true" /> : <FileText size={11} aria-hidden="true" />}
                      {copiedKey === summaryKey ? "Resumo copiado" : "Copiar resumo"}
                    </button>
                  )}
                </div>
              </li>
            );
          })}
        </ul>
      )}

      {message && (
        <p className="shell-transcripts-message" role="alert">
          {message}
        </p>
      )}

      <button type="button" className="shell-transcripts-open" onClick={openAssistant}>
        <ExternalLink size={13} aria-hidden="true" />
        Abrir histórico completo
      </button>
    </section>
  );
}
