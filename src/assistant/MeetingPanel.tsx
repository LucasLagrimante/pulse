import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useState } from "react";
import {
  assistantApi,
  DEFAULT_DICTATION_CONFIG,
  DEFAULT_MEETING_CONFIG,
  MEETING_STATE_EVENT,
  MEETINGS_CHANGED_EVENT,
  errorText,
  type AssistantConfig,
  type AssistantStatus,
  type HotkeyConfig,
  type MeetingConfig,
  type MeetingInfo,
  type MeetingState,
  type MeetingStatus,
  type MeetingStopAction,
} from "./assistantApi";
import { BookOpenCheck, Keyboard, PhoneCall, Sparkles } from "lucide-react";
import { usePlatform } from "../platform";
import { HotkeyEditor, Keycaps, LoadError, SettingsCard, SplitLayout, Toggle, hotkeyIsUsable, hotkeyParts } from "./AssistantUi";
import { MiniMarkdown } from "./MiniMarkdown";
import "./DictationMeeting.css";

interface Props {
  status: AssistantStatus;
  onSaveConfig: (patch: Partial<AssistantConfig>) => Promise<void>;
}

const AI_DOCS = [
  { file: "resumo.md", label: "Resumo" },
  { file: "ata.md", label: "Ata" },
  { file: "transcricao-revisada.md", label: "Revisada" },
] as const;

const STATE_LABEL: Record<MeetingState, string> = {
  recording: "Gravando",
  finishing: "Finalizando",
  unfinished: "Interrompida",
  transcribed: "Transcrita",
  summarizing: "Gerando IA…",
  summarized: "Com resumo e ata",
};

function formatDuration(secs: number): string {
  const s = Math.max(0, Math.floor(secs));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const r = s % 60;
  if (h > 0) return `${h}h ${String(m).padStart(2, "0")}m`;
  if (m > 0) return `${m}m ${String(r).padStart(2, "0")}s`;
  return `${r}s`;
}

function formatDate(ms: number): string {
  if (!Number.isFinite(ms) || ms <= 0) return "—";
  return new Date(ms).toLocaleString("pt-BR", {
    day: "2-digit",
    month: "2-digit",
    year: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

export function MeetingPanel({ status, onSaveConfig }: Props) {
  const { os } = usePlatform();
  const meetCfg: MeetingConfig = {
    ...DEFAULT_MEETING_CONFIG,
    ...(status.config.meeting ?? {}),
    hotkey: status.config.meeting?.hotkey ?? DEFAULT_MEETING_CONFIG.hotkey!,
  };
  const meetingHotkey: HotkeyConfig = meetCfg.hotkey ?? DEFAULT_MEETING_CONFIG.hotkey!;
  const [live, setLive] = useState<MeetingStatus>({
    phase: "idle",
    name: null,
    elapsedSecs: 0,
    micLevel: 0,
    systemLevel: 0,
    lines: 0,
    detectedCall: null,
    inviteDismissed: false,
    lastError: null,
  });
  const isRecording = live.phase === "recording" || live.phase === "stopmenu";
  const isLiveBusy = isRecording || live.phase === "finishing" || live.phase === "summarizing";
  const [meetings, setMeetings] = useState<MeetingInfo[]>([]);
  const [meetingsError, setMeetingsError] = useState<string | null>(null);
  const [statusError, setStatusError] = useState<string | null>(null);
  const [catalogError, setCatalogError] = useState<string | null>(null);
  const [participantsDraft, setParticipantsDraft] = useState("");
  const [cardParticipants, setCardParticipants] = useState<Record<string, string>>({});
  const [error, setError] = useState<string | null>(null);
  const [copiedName, setCopiedName] = useState<string | null>(null);
  const [viewer, setViewer] = useState<{ title: string; content: string } | null>(null);
  const [modelDraft, setModelDraft] = useState(meetCfg.summaryModel);
  const [catalogIds, setCatalogIds] = useState<string[]>([]);

  useEffect(() => {
    setModelDraft(meetCfg.summaryModel);
  }, [meetCfg.summaryModel]);

  const loadModels = useCallback(() => {
    void assistantApi
      .listModels()
      .then(cat => {
        setCatalogIds((cat.models ?? []).map(m => m.id).slice(0, 120));
        setCatalogError(null);
      })
      .catch(err => setCatalogError(errorText(err, "Não foi possível listar os modelos do OpenRouter.")));
  }, []);

  useEffect(() => {
    loadModels();
  }, [loadModels]);

  const loadMeetings = useCallback(async () => {
    try {
      const list = await assistantApi.meetingList();
      setMeetings(Array.isArray(list) ? list : []);
      setMeetingsError(null);
    } catch (err) {
      setMeetingsError(errorText(err, "Não foi possível carregar o histórico de reuniões."));
    }
  }, []);

  const loadStatus = useCallback(() => {
    void assistantApi
      .meetingStatus()
      .then(s => {
        setLive(s);
        setStatusError(null);
      })
      .catch(err => setStatusError(errorText(err, "Não foi possível ler o estado da gravação.")));
  }, []);

  useEffect(() => {
    loadStatus();
    void loadMeetings();

    let unState: (() => void) | null = null;
    let unChanged: (() => void) | null = null;
    let alive = true;
    void listen<MeetingStatus>(MEETING_STATE_EVENT, ev => {
      if (alive && ev.payload) setLive(ev.payload);
    }).then(fn => {
      if (alive) unState = fn;
      else fn();
    });
    void listen(MEETINGS_CHANGED_EVENT, () => {
      if (alive) void loadMeetings();
    }).then(fn => {
      if (alive) unChanged = fn;
      else fn();
    });
    return () => {
      alive = false;
      unState?.();
      unChanged?.();
    };
  }, [loadMeetings, loadStatus]);

  // Atualiza cronômetro visual durante a gravação.
  useEffect(() => {
    if (live.phase !== "recording") return;
    const id = window.setInterval(() => {
      setLive(prev =>
        prev.phase === "recording" ? { ...prev, elapsedSecs: prev.elapsedSecs + 1 } : prev,
      );
    }, 1000);
    return () => window.clearInterval(id);
  }, [live.phase]);

  const patchMeeting = (patch: Partial<MeetingConfig>) => {
    void onSaveConfig({ meeting: { ...meetCfg, ...patch } });
  };

  const hotkeysEqual = (a: HotkeyConfig, b: HotkeyConfig) =>
    a.ctrl === b.ctrl && a.alt === b.alt && a.shift === b.shift && a.win === b.win && a.key === b.key;

  const patchMeetingHotkey = (patch: Partial<HotkeyConfig>) => {
    const next = { ...meetingHotkey, ...patch };
    if (!hotkeyIsUsable(next)) return;
    const dictCfg = status.config.dictation ?? DEFAULT_DICTATION_CONFIG;
    if (hotkeysEqual(next, status.config.hotkey)) {
      setError("O atalho de reunião não pode ser igual ao atalho do Assistente.");
      return;
    }
    if (dictCfg.enabled && hotkeysEqual(next, dictCfg.hotkey)) {
      setError("O atalho de reunião não pode ser igual ao atalho do Ditado.");
      return;
    }
    setError(null);
    patchMeeting({ hotkey: next });
  };

  const handleStart = async () => {
    setError(null);
    try {
      const next = await assistantApi.meetingStart();
      setLive(next);
      setParticipantsDraft("");
    } catch (err) {
      setError(errorText(err, "Não foi possível iniciar a gravação da reunião."));
    }
  };

  const handleStop = async (action: MeetingStopAction) => {
    setError(null);
    try {
      const next = await assistantApi.meetingStop(action, participantsDraft.trim() || null);
      setLive(next);
      await loadMeetings();
    } catch (err) {
      setError(errorText(err, "Não foi possível encerrar a reunião."));
    }
  };

  const openInlineDoc = async (name: string, file: string, label: string) => {
    setError(null);
    try {
      const content = await assistantApi.meetingReadFile(name, file);
      setViewer({ title: `${label} · ${name}`, content });
    } catch (err) {
      setError(errorText(err, `Não foi possível abrir ${file}.`));
    }
  };

  const copyTranscript = async (name: string) => {
    setError(null);
    try {
      const text = await assistantApi.meetingTranscript(name);
      await navigator.clipboard.writeText(text);
      setCopiedName(name);
      setTimeout(() => setCopiedName(prev => (prev === name ? null : prev)), 1800);
    } catch (err) {
      setError(errorText(err, "Não foi possível copiar a transcrição."));
    }
  };

  const summarize = async (name: string, redo: boolean) => {
    setError(null);
    try {
      if (redo) {
        await assistantApi.meetingDeleteAiFiles(name);
      }
      const raw = cardParticipants[name];
      await assistantApi.meetingSummarize(name, raw != null ? raw : null);
      await loadMeetings();
    } catch (err) {
      setError(errorText(err, "Não foi possível gerar resumo e ata."));
    }
  };

  const finalize = async (name: string) => {
    setError(null);
    try {
      await assistantApi.meetingFinalize(name);
      await loadMeetings();
    } catch (err) {
      setError(errorText(err, "Não foi possível finalizar a reunião."));
    }
  };

  const remove = async (name: string) => {
    setError(null);
    try {
      await assistantApi.meetingDelete(name);
      await loadMeetings();
    } catch (err) {
      setError(errorText(err, "Não foi possível excluir a reunião."));
    }
  };

  const superKey = os === "linux";

  const main = (
    <div className="dm-stack">
      {live.phase === "idle" && live.detectedCall && !live.inviteDismissed && (
        <section className="dm-card dm-invite-banner" role="status">
          <div>
            <strong>Chamada detectada em {live.detectedCall}</strong>
            <p className="dm-muted">
              Grave microfone e áudio do sistema localmente com transcrição em tempo real.
            </p>
          </div>
          <div className="dm-actions">
            <button
              type="button"
              className="dm-btn dm-btn-primary"
              disabled={!status.listeningReady}
              onClick={() => void handleStart()}
            >
              Gravar reunião
            </button>
            <button
              type="button"
              className="dm-btn"
              onClick={() => void assistantApi.meetingDismissInvite()}
            >
              Dispensar
            </button>
          </div>
        </section>
      )}

      <section className="dm-card dm-live-card" aria-label="Controle de reunião">
        <div className="dm-card-head">
          <div>
            <h4>Gravar reunião</h4>
            <p className="dm-muted">
              Grava o microfone e o áudio do sistema, transcreve neste computador e, se quiser, gera transcrição
              revisada, resumo e ata pelo OpenRouter.
            </p>
          </div>
          <div className="dm-actions">
            {!isLiveBusy && (
              <button
                type="button"
                className="dm-btn dm-btn-primary"
                disabled={!status.listeningReady}
                onClick={() => void handleStart()}
              >
                Iniciar gravação
              </button>
            )}
            <button
              type="button"
              className="dm-btn"
              onClick={() => void assistantApi.meetingOpenRootFolder()}
            >
              Abrir pasta
            </button>
          </div>
        </div>

        {!isLiveBusy && (
          <p className="ah-shortcut-line">
            {meetCfg.hotkeyEnabled ? (
              <>
                Atalho: <Keycaps keys={hotkeyParts(meetingHotkey, superKey)} /> inicia a gravação ou abre o menu de
                encerrar.
              </>
            ) : (
              "Atalho global desligado — ligue em Configuração para gravar sem abrir o Pulse."
            )}
          </p>
        )}

        {!status.listeningReady && (
          <p className="dm-warn" role="status">
            Baixe um modelo de reconhecimento de voz (ex.: Parakeet Ultra) na aba Assistente para transcrever reuniões.
          </p>
        )}

        {isLiveBusy && (
          <div className="dm-recording-box">
            <div className="dm-row-between">
              <div className="dm-meta">
                <span className="dm-pill dm-pill-listening">
                  {live.phase === "finishing"
                    ? "Finalizando gravação…"
                    : live.phase === "summarizing"
                      ? "Gerando resumo e ata…"
                      : `Gravando · ${formatDuration(live.elapsedSecs)}`}
                </span>
                <span>{live.lines} falas transcritas</span>
              </div>
            </div>

            <div className="dm-dual-meters">
              <div className="dm-meter-labeled">
                <span>Eu (microfone)</span>
                <div className="dm-meter">
                  <div
                    className="dm-meter-fill"
                    style={{ width: `${Math.min(100, Math.round(live.micLevel * 100))}%` }}
                  />
                </div>
              </div>
              <div className="dm-meter-labeled">
                <span>Outros (sistema)</span>
                <div className="dm-meter">
                  <div
                    className="dm-meter-fill dm-meter-alt"
                    style={{ width: `${Math.min(100, Math.round(live.systemLevel * 100))}%` }}
                  />
                </div>
              </div>
            </div>

            {isRecording && (
              <>
                <label className="dm-field">
                  <span>Participantes (opcional — seu nome primeiro, separados por vírgula)</span>
                  <input
                    type="text"
                    className="dm-input"
                    placeholder="Ex.: Lucas, Ana, Carlos"
                    value={participantsDraft}
                    onChange={e => setParticipantsDraft(e.target.value)}
                  />
                </label>
                <div className="dm-actions">
                  <button
                    type="button"
                    className="dm-btn dm-btn-primary"
                    onClick={() => void handleStop(status.keyConfigured ? "summarize" : "transcribe")}
                  >
                    {status.keyConfigured ? "Encerrar + Resumo e Ata (IA)" : "Encerrar e finalizar"}
                  </button>
                  {status.keyConfigured && (
                    <button
                      type="button"
                      className="dm-btn"
                      onClick={() => void handleStop("transcribe")}
                    >
                      Só encerrar (sem IA)
                    </button>
                  )}
                  <button
                    type="button"
                    className="dm-btn"
                    onClick={() => void handleStop("nothing")}
                  >
                    Salvar áudio sem finalizar
                  </button>
                </div>
              </>
            )}
          </div>
        )}

        {(error || live.lastError) && (
          <p className="dm-error" role="alert">
            {error ?? live.lastError}
          </p>
        )}
        {statusError && <LoadError message={statusError} onRetry={loadStatus} />}
      </section>

      {viewer && (
        <section className="dm-card dm-viewer" aria-label="Visualização do documento">
          <div className="dm-row-between">
            <h4>{viewer.title}</h4>
            <button type="button" className="dm-btn dm-btn-sm" onClick={() => setViewer(null)}>
              Fechar
            </button>
          </div>
          <div className="dm-viewer-body">
            <MiniMarkdown text={viewer.content} />
          </div>
        </section>
      )}

      <section className="dm-card" aria-label="Histórico de reuniões">
        <h4>{meetingsError ? "Histórico de reuniões" : `Histórico de reuniões (${meetings.length})`}</h4>

        {meetingsError ? (
          <LoadError message={meetingsError} onRetry={() => void loadMeetings()} />
        ) : meetings.length === 0 ? (
          <p className="dm-muted">Nenhuma reunião gravada ainda.</p>
        ) : (
          <div className="dm-history-list">
            {meetings.map(m => {
              const has = (f: string) => m.files.includes(f);
              const busy =
                m.state === "recording" || m.state === "finishing" || m.state === "summarizing";
              const aiDone = has("resumo.md") || has("ata.md");
              const partValue =
                cardParticipants[m.name] ?? m.participants.join(", ");

              return (
                <article key={m.name} className="dm-history-item">
                  <div className="dm-row-between">
                    <div className="dm-meta">
                      <strong>{formatDate(m.timestampMs)}</strong>
                      <span>· {formatDuration(m.durationSecs)}</span>
                      {m.speakers.length > 0 && <span>· {m.speakers.join(", ")}</span>}
                      <span>· {m.lines} falas</span>
                    </div>
                    <div className="dm-actions">
                      <button
                        type="button"
                        className="dm-btn dm-btn-sm"
                        onClick={() => void copyTranscript(m.name)}
                      >
                        {copiedName === m.name ? "Copiado" : "Copiar"}
                      </button>
                      {(() => {
                        const audio = m.files
                          .filter(f => f.toLowerCase().endsWith(".wav"))
                          .sort((a, b) => a.localeCompare(b))[0];
                        return audio ? (
                          <button
                            type="button"
                            className="dm-btn dm-btn-sm"
                            title={`Abrir a gravação de áudio (${audio})`}
                            onClick={() => void assistantApi.meetingOpenFile(m.name, audio)}
                          >
                            Áudio
                          </button>
                        ) : null;
                      })()}
                      <button
                        type="button"
                        className="dm-btn dm-btn-sm"
                        onClick={() => void assistantApi.meetingOpenFolder(m.name)}
                      >
                        Pasta
                      </button>
                      <button
                        type="button"
                        className="dm-btn dm-btn-sm"
                        disabled={busy}
                        onClick={() => void remove(m.name)}
                      >
                        Excluir
                      </button>
                    </div>
                  </div>

                  <div className="dm-badges">
                    <span className={`dm-pill dm-pill-${m.state === "summarized" ? "done" : m.state === "unfinished" ? "error" : "idle"}`}>
                      {STATE_LABEL[m.state]}
                    </span>
                    {AI_DOCS.map(doc => (
                      <span
                        key={doc.file}
                        className={has(doc.file) ? "dm-badge-ok" : "dm-badge-muted"}
                      >
                        {doc.label}
                      </span>
                    ))}
                  </div>

                  {m.preview && <p className="dm-history-raw">{m.preview}</p>}

                  <div className="dm-doc-row">
                    {AI_DOCS.filter(d => has(d.file)).map(doc => (
                      <button
                        key={doc.file}
                        type="button"
                        className="dm-btn dm-btn-sm"
                        onClick={() => void openInlineDoc(m.name, doc.file, doc.label)}
                      >
                        Ver {doc.label}
                      </button>
                    ))}
                    {has("transcript-final.md") && (
                      <button
                        type="button"
                        className="dm-btn dm-btn-sm"
                        onClick={() =>
                          void openInlineDoc(m.name, "transcript-final.md", "Transcrição")
                        }
                      >
                        Ver Transcrição
                      </button>
                    )}
                    {has("transcript.srt") && (
                      <button
                        type="button"
                        className="dm-btn dm-btn-sm"
                        onClick={() => void assistantApi.meetingOpenFile(m.name, "transcript.srt")}
                      >
                        Abrir .SRT
                      </button>
                    )}
                  </div>

                  {m.state === "unfinished" && (
                    <div className="dm-actions">
                      <button
                        type="button"
                        className="dm-btn dm-btn-primary dm-btn-sm"
                        onClick={() => void finalize(m.name)}
                      >
                        Finalizar transcrição
                      </button>
                    </div>
                  )}

                  {(m.state === "transcribed" || m.state === "summarized") && (
                    <div className="dm-inline-form">
                      <input
                        type="text"
                        className="dm-input"
                        placeholder="Participantes (seu nome primeiro, ex.: Lucas, Ana)"
                        value={partValue}
                        onChange={e =>
                          setCardParticipants(prev => ({ ...prev, [m.name]: e.target.value }))
                        }
                      />
                      <button
                        type="button"
                        className="dm-btn dm-btn-primary dm-btn-sm"
                        disabled={!status.keyConfigured || busy}
                        onClick={() => void summarize(m.name, aiDone)}
                      >
                        {aiDone ? "Refazer IA" : "Gerar resumo e ata"}
                      </button>
                    </div>
                  )}
                </article>
              );
            })}
          </div>
        )}
      </section>
    </div>
  );

  const aside = (
    <>
      <SettingsCard
        icon={<Keyboard size={16} />}
        title="Atalho de reunião"
        description="Inicia a gravação de qualquer lugar; durante a reunião, abre o menu de encerrar."
        action={
          <Toggle
            label="Atalho global de reunião"
            checked={Boolean(meetCfg.hotkeyEnabled)}
            onChange={v => patchMeeting({ hotkeyEnabled: v })}
          />
        }
      >
        <HotkeyEditor
          value={meetingHotkey}
          superKey={superKey}
          keyLabel="Tecla do atalho de reunião"
          onChange={patchMeetingHotkey}
        />
        {status.meetingHotkeyError && (
          <p className="dm-error" role="alert">
            {status.meetingHotkeyError}
          </p>
        )}
      </SettingsCard>

      <SettingsCard
        icon={<PhoneCall size={16} />}
        title="Detecção de chamadas"
        description="Percebe chamadas no Meet, Teams, Zoom, Webex, Discord e Slack e oferece gravar."
        action={
          <Toggle
            label="Detecção automática de chamadas"
            checked={meetCfg.autoDetectCalls}
            onChange={v => patchMeeting({ autoDetectCalls: v })}
          />
        }
      />

      <SettingsCard
        icon={<BookOpenCheck size={16} />}
        title="Palavras aprendidas"
        description="A mesma lista do ditado: aprende também com as reuniões gravadas e corrige as falas ao vivo e a revisão da IA. A lista e o botão Aprender agora ficam em Ditado → Vocabulário."
        action={
          <Toggle
            label="Palavras aprendidas nas reuniões"
            checked={Boolean(status.config.dictation?.learnedWordsEnabled)}
            onChange={v =>
              void onSaveConfig({
                dictation: { ...(status.config.dictation ?? DEFAULT_DICTATION_CONFIG), learnedWordsEnabled: v },
              })
            }
          />
        }
      />

      <SettingsCard
        icon={<Sparkles size={16} />}
        title="IA do resumo e da ata"
        description="Modelo do OpenRouter que revisa a transcrição e escreve resumo e ata."
      >
        <div className="dm-field">
          <span>Modelo</span>
          <div className="dm-inline-form">
            <input
              type="text"
              list="meeting-openrouter-models"
              className="dm-input"
              aria-label="Modelo OpenRouter do resumo e da ata"
              placeholder={`Padrão do Assistente (${status.config.model})`}
              value={modelDraft}
              onChange={e => setModelDraft(e.target.value)}
              onBlur={() => {
                const trimmed = modelDraft.trim();
                if (trimmed !== meetCfg.summaryModel) {
                  patchMeeting({ summaryModel: trimmed });
                }
              }}
            />
            <datalist id="meeting-openrouter-models">
              {catalogIds.map(id => (
                <option key={id} value={id} />
              ))}
            </datalist>
            {meetCfg.summaryModel && (
              <button
                type="button"
                className="dm-btn dm-btn-sm"
                onClick={() => {
                  setModelDraft("");
                  patchMeeting({ summaryModel: "" });
                }}
              >
                Usar padrão
              </button>
            )}
          </div>
          {catalogError && <LoadError message={catalogError} onRetry={loadModels} />}
        </div>
      </SettingsCard>
    </>
  );

  return <SplitLayout main={main} aside={aside} asideLabel="Configuração de reuniões" />;
}
