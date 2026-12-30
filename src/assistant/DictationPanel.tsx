import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useState } from "react";
import {
  assistantApi,
  DEFAULT_DICTATION_CONFIG,
  DICTATION_CHANGED_EVENT,
  DICTATION_STATE_EVENT,
  errorText,
  type AssistantConfig,
  type AssistantStatus,
  type DictationClipboardHandling,
  type DictationConfig,
  type DictationEntry,
  type DictationPasteMode,
  type DictationPasteSupport,
  type DictationPrompt,
  type DictationState,
  type HotkeyConfig,
} from "./assistantApi";
import { BookOpenCheck, ClipboardPaste, Keyboard, Sparkles } from "lucide-react";
import { usePlatform } from "../platform";
import { HotkeyEditor, Keycaps, LoadError, SettingsCard, SplitLayout, Toggle, hotkeyIsUsable, hotkeyParts } from "./AssistantUi";
import { LearnedWords } from "./LearnedWords";
import "./DictationMeeting.css";

interface Props {
  status: AssistantStatus;
  onSaveConfig: (patch: Partial<AssistantConfig>) => Promise<void>;
}

const PHASE_LABEL: Record<DictationState["phase"], string> = {
  idle: "Pronto para ditar",
  listening: "Ouvindo… fale agora",
  transcribing: "Transcrevendo localmente…",
  polishing: "Polindo com OpenRouter…",
  done: "Texto entregue",
  error: "Aviso no ditado",
};

function formatDateTime(ms: number): string {
  if (!Number.isFinite(ms) || ms <= 0) return "—";
  return new Date(ms).toLocaleString("pt-BR", {
    day: "2-digit",
    month: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  });
}

export function DictationPanel({ status, onSaveConfig }: Props) {
  const { os } = usePlatform();
  const dictCfg: DictationConfig = status.config.dictation ?? DEFAULT_DICTATION_CONFIG;
  const [state, setState] = useState<DictationState>({
    phase: "idle",
    partial: "",
    level: 0,
    lastText: "",
    lastError: null,
    postProcessed: false,
  });
  const [history, setHistory] = useState<DictationEntry[]>([]);
  const [historyError, setHistoryError] = useState<string | null>(null);
  const [statusError, setStatusError] = useState<string | null>(null);
  const [catalogError, setCatalogError] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [copiedId, setCopiedId] = useState<number | null>(null);
  const [reprocessingId, setReprocessingId] = useState<number | null>(null);
  const [wordInput, setWordInput] = useState("");
  const [newPromptName, setNewPromptName] = useState("");
  const [newPromptBody, setNewPromptBody] = useState("");
  const [showNewPrompt, setShowNewPrompt] = useState(false);
  const [modelDraft, setModelDraft] = useState(dictCfg.postProcessModel);
  const [catalogIds, setCatalogIds] = useState<string[]>([]);
  const [pasteSupport, setPasteSupport] = useState<DictationPasteSupport | null>(null);
  const [installCopied, setInstallCopied] = useState(false);

  const checkPasteSupport = useCallback(() => {
    void assistantApi
      .dictationPasteSupport()
      .then(s => setPasteSupport(s ?? null))
      .catch(() => setPasteSupport(null));
  }, []);

  useEffect(() => {
    checkPasteSupport();
  }, [checkPasteSupport]);

  const copyInstallCommand = async (command: string) => {
    try {
      await navigator.clipboard.writeText(command);
      setInstallCopied(true);
      window.setTimeout(() => setInstallCopied(false), 1800);
    } catch {
      setError("Não foi possível copiar o comando.");
    }
  };

  useEffect(() => {
    setModelDraft(dictCfg.postProcessModel);
  }, [dictCfg.postProcessModel]);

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

  const loadHistory = useCallback(async () => {
    try {
      const items = await assistantApi.dictationHistory(50);
      setHistory(Array.isArray(items) ? items : []);
      setHistoryError(null);
    } catch (err) {
      setHistoryError(errorText(err, "Não foi possível carregar o histórico de ditados."));
    }
  }, []);

  const loadState = useCallback(() => {
    void assistantApi
      .dictationState()
      .then(s => {
        setState(s);
        setStatusError(null);
      })
      .catch(err => setStatusError(errorText(err, "Não foi possível ler o estado do ditado.")));
  }, []);

  useEffect(() => {
    loadState();
    void loadHistory();

    let unState: (() => void) | null = null;
    let unChanged: (() => void) | null = null;
    let alive = true;
    void listen<DictationState>(DICTATION_STATE_EVENT, ev => {
      if (alive && ev.payload) setState(ev.payload);
    }).then(fn => {
      if (alive) unState = fn;
      else fn();
    });
    void listen(DICTATION_CHANGED_EVENT, () => {
      if (alive) void loadHistory();
    }).then(fn => {
      if (alive) unChanged = fn;
      else fn();
    });
    return () => {
      alive = false;
      unState?.();
      unChanged?.();
    };
  }, [loadHistory, loadState]);

  const patchDictation = (patch: Partial<DictationConfig>) => {
    void onSaveConfig({ dictation: { ...dictCfg, ...patch } });
  };

  const hotkeysEqual = (a: HotkeyConfig, b: HotkeyConfig) =>
    a.ctrl === b.ctrl && a.alt === b.alt && a.shift === b.shift && a.win === b.win && a.key === b.key;

  const patchHotkey = (patch: Partial<HotkeyConfig>) => {
    const next = { ...dictCfg.hotkey, ...patch };
    if (!hotkeyIsUsable(next)) return;
    if (hotkeysEqual(next, status.config.hotkey)) {
      setError("O atalho do ditado não pode ser igual ao atalho do Assistente.");
      return;
    }
    setError(null);
    patchDictation({ hotkey: next });
  };

  const handleToggle = async () => {
    setError(null);
    try {
      const next = await assistantApi.dictationToggle();
      setState(next);
    } catch (err) {
      setError(errorText(err, "Não foi possível iniciar o ditado."));
    }
  };

  const handleCancel = async () => {
    setError(null);
    try {
      await assistantApi.dictationCancel();
    } catch (err) {
      setError(errorText(err, "Não foi possível cancelar o ditado."));
    }
  };

  const addCustomWord = () => {
    const word = wordInput.trim();
    if (!word) return;
    if (dictCfg.customWords.some(w => w.toLowerCase() === word.toLowerCase())) {
      setWordInput("");
      return;
    }
    patchDictation({ customWords: [...dictCfg.customWords, word] });
    setWordInput("");
  };

  const removeCustomWord = (word: string) => {
    patchDictation({ customWords: dictCfg.customWords.filter(w => w !== word) });
  };

  const addPrompt = () => {
    const name = newPromptName.trim();
    const prompt = newPromptBody.trim();
    if (!name || !prompt) return;
    const id = `custom-${Date.now()}`;
    const next: DictationPrompt[] = [...dictCfg.postProcessPrompts, { id, name, prompt }];
    patchDictation({ postProcessPrompts: next, postProcessPromptId: id });
    setNewPromptName("");
    setNewPromptBody("");
    setShowNewPrompt(false);
  };

  const removePrompt = (id: string) => {
    if (dictCfg.postProcessPrompts.length <= 1) return;
    const next = dictCfg.postProcessPrompts.filter(p => p.id !== id);
    const nextSelected =
      dictCfg.postProcessPromptId === id ? next[0].id : dictCfg.postProcessPromptId;
    patchDictation({ postProcessPrompts: next, postProcessPromptId: nextSelected });
  };

  const copyText = async (id: number, text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedId(id);
      setTimeout(() => setCopiedId(prev => (prev === id ? null : prev)), 1800);
    } catch {
      setError("Não foi possível copiar para a área de transferência.");
    }
  };

  const reprocess = async (id: number) => {
    setError(null);
    setReprocessingId(id);
    try {
      await assistantApi.dictationReprocessEntry(id);
      await loadHistory();
    } catch (err) {
      setError(errorText(err, "Falha ao reprocessar com OpenRouter."));
    } finally {
      setReprocessingId(null);
    }
  };

  const activePrompt =
    dictCfg.postProcessPrompts.find(p => p.id === dictCfg.postProcessPromptId) ??
    dictCfg.postProcessPrompts[0];
  const isBusy = state.phase === "listening" || state.phase === "transcribing" || state.phase === "polishing";

  const superKey = os === "linux";

  const main = (
    <div className="dm-stack">
      <section className="dm-card dm-live-card" aria-label="Controle de ditado">
        <div className="dm-card-head">
          <div>
            <h4>Ditar</h4>
            <p className="dm-muted">
              Fale e o texto aparece onde o cursor estiver. A transcrição roda neste computador.
            </p>
          </div>
          <div className="dm-actions">
            {state.phase === "listening" ? (
              <>
                <button type="button" className="dm-btn dm-btn-primary" onClick={() => void handleToggle()}>
                  Concluir e colar
                </button>
                <button type="button" className="dm-btn" onClick={() => void handleCancel()}>
                  Cancelar
                </button>
              </>
            ) : (
              <button
                type="button"
                className="dm-btn dm-btn-primary"
                disabled={!status.listeningReady || isBusy}
                onClick={() => void handleToggle()}
              >
                {isBusy ? PHASE_LABEL[state.phase] : "Ditar agora"}
              </button>
            )}
          </div>
        </div>

        <p className="ah-shortcut-line">
          {dictCfg.enabled ? (
            <>
              Atalho: <Keycaps keys={hotkeyParts(dictCfg.hotkey, superKey)} /> começa a ouvir; de novo, transcreve e
              cola.
            </>
          ) : (
            "Atalho global desligado — ligue em Configuração para ditar em qualquer programa."
          )}
        </p>

        {!status.listeningReady && (
          <p className="dm-warn" role="status">
            Baixe um modelo de reconhecimento de voz (ex.: Parakeet Ultra) na aba Assistente para usar o ditado.
          </p>
        )}

        {pasteSupport && !pasteSupport.autoPaste && pasteSupport.missing.length > 0 && (
          <div className="dm-warn dm-paste-warn" role="status">
            <p>
              <strong>Colagem automática desativada.</strong>{" "}
              {pasteSupport.clipboard
                ? "O texto ditado vai para a área de transferência e você cola com Ctrl+V."
                : "Sem ferramenta de área de transferência, o texto ditado fica só no histórico abaixo."}{" "}
              Para colar sozinho no cursor, instale <code>{pasteSupport.missing.join(", ")}</code>
              {pasteSupport.session === "wayland" ? " (sessão Wayland)." : " (sessão X11)."}
            </p>
            <div className="dm-actions">
              {pasteSupport.installCommand && (
                <>
                  <code className="dm-cmd">{pasteSupport.installCommand}</code>
                  <button
                    type="button"
                    className="dm-btn"
                    onClick={() => void copyInstallCommand(pasteSupport.installCommand!)}
                  >
                    {installCopied ? "Copiado" : "Copiar comando"}
                  </button>
                </>
              )}
              <button type="button" className="dm-btn" onClick={checkPasteSupport}>
                Verificar de novo
              </button>
            </div>
          </div>
        )}

        <div className="dm-status-row">
          <span className={`dm-pill dm-pill-${state.phase}`}>{PHASE_LABEL[state.phase]}</span>
          {state.phase === "listening" && (
            <div className="dm-meter" aria-label="Nível do microfone">
              <div
                className="dm-meter-fill"
                style={{ width: `${Math.min(100, Math.round(state.level * 100))}%` }}
              />
            </div>
          )}
        </div>

        {state.partial && <p className="dm-partial">{state.partial}</p>}
        {(error || state.lastError) && (
          <p className="dm-error" role="alert">
            {error ?? state.lastError}
          </p>
        )}
        {statusError && <LoadError message={statusError} onRetry={loadState} />}
      </section>

      <section className="dm-card" aria-label="Vocabulário">
        <div className="dm-card-head">
          <div>
            <h4>Vocabulário</h4>
            <p className="dm-muted">
              Nomes próprios, marcas e termos técnicos que o ditado e a reunião escrevem do seu jeito. Os seus valem
              sempre; os aprendidos (de ditados e reuniões) valem nos dois, para o modelo de voz que errou.
            </p>
          </div>
        </div>
        <h5 className="dm-subtitle">Seus termos</h5>
        <div className="dm-inline-form">
          <input
            type="text"
            className="dm-input"
            placeholder="Ex.: OpenRouter, Tauri, Kubernetes…"
            value={wordInput}
            onChange={e => setWordInput(e.target.value)}
            onKeyDown={e => {
              if (e.key === "Enter") {
                e.preventDefault();
                addCustomWord();
              }
            }}
          />
          <button type="button" className="dm-btn dm-btn-sm" onClick={addCustomWord}>
            Adicionar
          </button>
        </div>
        {dictCfg.customWords.length > 0 && (
          <div className="dm-tags">
            {dictCfg.customWords.map(word => (
              <span key={word} className="dm-tag">
                {word}
                <button
                  type="button"
                  aria-label={`Remover ${word}`}
                  onClick={() => removeCustomWord(word)}
                >
                  ×
                </button>
              </span>
            ))}
          </div>
        )}
        <h5 className="dm-subtitle">Palavras aprendidas</h5>
        {dictCfg.learnedWordsEnabled ? (
          <LearnedWords status={status} />
        ) : (
          <div className="dm-row-between">
            <p className="dm-muted">
              Desligadas. Ligue para o Pulse descobrir, com um modelo de voz mais preciso, as palavras que o seu
              modelo erra nos ditados e nas reuniões e corrigi-las sozinho nos dois, com ou sem polimento com IA.
            </p>
            <button
              type="button"
              className="dm-btn dm-btn-sm"
              onClick={() => patchDictation({ learnedWordsEnabled: true })}
            >
              Ativar
            </button>
          </div>
        )}
      </section>
      <section className="dm-card" aria-label="Histórico de ditados">
        <div className="dm-row-between">
          <h4>{historyError ? "Histórico" : `Histórico (${history.length})`}</h4>
          <div className="dm-actions">
            <button
              type="button"
              className="dm-btn dm-btn-sm"
              onClick={() => void assistantApi.dictationOpenFolder()}
            >
              Abrir pasta
            </button>
            {history.length > 0 && (
              <button
                type="button"
                className="dm-btn dm-btn-sm"
                onClick={() => void assistantApi.dictationClearHistory().then(loadHistory)}
              >
                Limpar histórico
              </button>
            )}
          </div>
        </div>

        {historyError ? (
          <LoadError message={historyError} onRetry={() => void loadHistory()} />
        ) : history.length === 0 ? (
          <p className="dm-muted">Nenhum ditado registrado ainda.</p>
        ) : (
          <div className="dm-history-list">
            {history.map(item => (
              <article key={item.id} className="dm-history-item">
                <div className="dm-row-between">
                  <div className="dm-meta">
                    <span>{formatDateTime(item.createdAtMs)}</span>
                    <span>· {(item.audioMs / 1000).toFixed(1)} s</span>
                    {item.postProcessed && item.promptName && (
                      <span className="dm-badge-accent">{item.promptName}</span>
                    )}
                    {item.pasted && <span className="dm-badge-ok">Colado</span>}
                  </div>
                  <div className="dm-actions">
                    <button
                      type="button"
                      className="dm-btn dm-btn-sm"
                      onClick={() => void copyText(item.id, item.finalText)}
                    >
                      {copiedId === item.id ? "Copiado" : "Copiar"}
                    </button>
                    {item.hasAudio && (
                      <>
                        <button
                          type="button"
                          className="dm-btn dm-btn-sm"
                          title="Abrir a gravação de áudio original"
                          onClick={() => void assistantApi.dictationOpenAudio(item.id)}
                        >
                          Abrir áudio
                        </button>
                        <button
                          type="button"
                          className="dm-btn dm-btn-sm"
                          title="Mostrar o arquivo de áudio deste ditado na pasta"
                          onClick={() => void assistantApi.dictationOpenFolder(item.id)}
                        >
                          Abrir pasta
                        </button>
                      </>
                    )}
                    {status.keyConfigured && (
                      <button
                        type="button"
                        className="dm-btn dm-btn-sm"
                        disabled={reprocessingId === item.id}
                        onClick={() => void reprocess(item.id)}
                      >
                        {reprocessingId === item.id ? "Polindo…" : "Polir com IA"}
                      </button>
                    )}
                    <button
                      type="button"
                      className="dm-btn dm-btn-sm"
                      onClick={() => void assistantApi.dictationDeleteEntry(item.id).then(loadHistory)}
                    >
                      Excluir
                    </button>
                  </div>
                </div>
                <p className="dm-history-text">{item.finalText}</p>
                {item.postProcessed && item.rawText !== item.finalText && (
                  <p className="dm-history-raw">Original: {item.rawText}</p>
                )}
              </article>
            ))}
          </div>
        )}
      </section>
    </div>
  );

  const aside = (
    <>
      <SettingsCard
        icon={<Keyboard size={16} />}
        title="Atalho de ditado"
        description="Aperte uma vez para falar e outra para transcrever e colar, em qualquer programa."
        action={
          <Toggle
            label="Atalho global de ditado"
            checked={dictCfg.enabled}
            onChange={v => patchDictation({ enabled: v })}
          />
        }
      >
        <HotkeyEditor
          value={dictCfg.hotkey}
          superKey={superKey}
          keyLabel="Tecla do atalho de ditado"
          onChange={patchHotkey}
        />
        {dictCfg.enabled && status.dictationHotkeyError && (
          <p className="dm-error" role="alert">
            {status.dictationHotkeyError}
          </p>
        )}

      </SettingsCard>

      <SettingsCard
        icon={<ClipboardPaste size={16} />}
        title="Entrega do texto"
        description="Como o texto chega ao programa em que você está."
      >
        <div className="dm-sub-stack">
          <label className="dm-field">
            <span>Método de colagem</span>
            <select
              className="dm-select"
              value={dictCfg.pasteMode}
              onChange={e => patchDictation({ pasteMode: e.target.value as DictationPasteMode })}
            >
              <option value="ctrl_v">Área de transferência (Ctrl+V)</option>
              <option value="ctrl_shift_v">Área de transferência (Ctrl+Shift+V)</option>
              <option value="shift_insert">Área de transferência (Shift+Insert)</option>
              <option value="direct">Digitação direta</option>
              <option value="none">Nenhum (não colar automaticamente)</option>
            </select>
          </label>

          <label className="dm-field">
            <span>Comportamento do clipboard</span>
            <select
              className="dm-select"
              value={dictCfg.clipboardHandling ?? "dont_modify"}
              onChange={e =>
                patchDictation({
                  clipboardHandling: e.target.value as DictationClipboardHandling,
                })
              }
            >
              <option value="dont_modify">Não modificar a área de transferência</option>
              <option value="copy_to_clipboard">Manter copiado na área de transferência</option>
            </select>
          </label>
        </div>

        <div className="dm-toggles-col">
          <label className="dm-inline-check">
            <input
              type="checkbox"
              checked={dictCfg.autoSubmit}
              disabled={dictCfg.pasteMode === "none"}
              onChange={e => patchDictation({ autoSubmit: e.target.checked })}
            />
            <span>Enviar Enter automaticamente após colar</span>
          </label>
          <label className="dm-inline-check">
            <input
              type="checkbox"
              checked={dictCfg.removeFillerWords}
              onChange={e => patchDictation({ removeFillerWords: e.target.checked })}
            />
            <span>Remover vícios de linguagem (&ldquo;uh&rdquo;, &ldquo;hã&rdquo;, &ldquo;hmm&rdquo;)</span>
          </label>
        </div>
      </SettingsCard>

      <SettingsCard
        icon={<BookOpenCheck size={16} />}
        title="Palavras aprendidas"
        description="Aprende com os ditados e as reuniões gravadas e corrige sozinho, nos dois, o que o seu modelo costuma errar. Guarda neste computador o áudio dos últimos 40 ditados para um modelo de voz mais preciso reler (a reunião já guarda o dela). Não precisa do polimento: só o aprendizado usa a IA, e manda apenas texto."
        action={
          <Toggle
            label="Palavras aprendidas"
            checked={!!dictCfg.learnedWordsEnabled}
            onChange={v => patchDictation({ learnedWordsEnabled: v })}
          />
        }
      />

      <SettingsCard
        icon={<Sparkles size={16} />}
        title="Polimento com IA"
        description="Antes de colar, manda só o texto ao OpenRouter para pontuar ou reescrever, com as suas regras de privacidade."
        action={
          <Toggle
            label="Polimento com IA"
            checked={dictCfg.postProcessEnabled}
            onChange={v => patchDictation({ postProcessEnabled: v })}
          />
        }
      >
        {!status.keyConfigured && dictCfg.postProcessEnabled && (
          <p className="dm-warn" role="status">
            Configure sua chave do OpenRouter na aba Assistente para habilitar o pós-processamento.
          </p>
        )}

        <div className="dm-sub-stack">
          <div className="dm-field">
            <span>Modelo</span>
            <div className="dm-inline-form">
              <input
                type="text"
                list="dictation-openrouter-models"
                className="dm-input"
                aria-label="Modelo OpenRouter do polimento"
                placeholder={`Padrão do Assistente (${status.config.model})`}
                value={modelDraft}
                onChange={e => setModelDraft(e.target.value)}
                onBlur={() => {
                  const trimmed = modelDraft.trim();
                  if (trimmed !== dictCfg.postProcessModel) {
                    patchDictation({ postProcessModel: trimmed });
                  }
                }}
              />
              <datalist id="dictation-openrouter-models">
                {catalogIds.map(id => (
                  <option key={id} value={id} />
                ))}
              </datalist>
              {dictCfg.postProcessModel && (
                <button
                  type="button"
                  className="dm-btn dm-btn-sm"
                  onClick={() => {
                    setModelDraft("");
                    patchDictation({ postProcessModel: "" });
                  }}
                >
                  Usar padrão
                </button>
              )}
            </div>
            {catalogError && <LoadError message={catalogError} onRetry={loadModels} />}
          </div>

          <div className="dm-field">
            <div className="dm-row-between">
              <span>Instrução</span>
              <button
                type="button"
                className="dm-btn dm-btn-sm"
                onClick={() => setShowNewPrompt(v => !v)}
              >
                {showNewPrompt ? "Fechar" : "+ Novo prompt"}
              </button>
            </div>
            <div className="dm-prompt-pills">
              {dictCfg.postProcessPrompts.map(p => (
                <div key={p.id} className="dm-prompt-chip-wrap">
                  <button
                    type="button"
                    className={`dm-chip ${p.id === dictCfg.postProcessPromptId ? "is-active" : ""}`}
                    onClick={() => patchDictation({ postProcessPromptId: p.id })}
                  >
                    {p.name}
                  </button>
                  {dictCfg.postProcessPrompts.length > 1 && (
                    <button
                      type="button"
                      className="dm-chip-del"
                      title={`Remover ${p.name}`}
                      onClick={() => removePrompt(p.id)}
                    >
                      ×
                    </button>
                  )}
                </div>
              ))}
            </div>
            {activePrompt && <p className="dm-prompt-preview">{activePrompt.prompt}</p>}
          </div>

          {showNewPrompt && (
            <div className="dm-new-prompt">
              <input
                type="text"
                className="dm-input"
                placeholder="Nome do prompt (ex.: Traduzir para inglês)"
                value={newPromptName}
                onChange={e => setNewPromptName(e.target.value)}
              />
              <textarea
                className="dm-textarea"
                rows={3}
                placeholder="Instrução para o modelo OpenRouter…"
                value={newPromptBody}
                onChange={e => setNewPromptBody(e.target.value)}
              />
              <button type="button" className="dm-btn dm-btn-primary dm-btn-sm" onClick={addPrompt}>
                Salvar prompt
              </button>
            </div>
          )}
        </div>
      </SettingsCard>
    </>
  );

  return <SplitLayout main={main} aside={aside} asideLabel="Configuração do ditado" />;
}
