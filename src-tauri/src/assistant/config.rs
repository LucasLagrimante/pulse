//! Preferências do Pulse Assistente (`%LOCALAPPDATA%\Pulse\assistant-preferences.json`).
//!
//! Segredos (chave OpenRouter, chave Brave) ficam só no chaveiro do sistema;
//! este arquivo guarda apenas escolhas do usuário.

use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf, sync::Mutex, sync::OnceLock};

/// Padrão escolhido em 2026-11 pelo custo-benefício (tools + visão, US$ 0,10/0,50
/// por milhão de tokens). O usuário troca na aba "Modelo e privacidade".
pub const DEFAULT_MODEL: &str = "anthropic/claude-haiku-5.5";
pub const MAX_PROVIDERS: usize = 24;
pub const DEFAULT_VOICE: &str = "supertonic-3";
pub const DEFAULT_WAKE_NAME: &str = "Pulse";
/// Idiomas aceitos para forçar a transcrição ("" = detectar).
pub const SPEECH_LANGUAGES: &[&str] = &["", "pt", "en", "es", "fr", "de", "it"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct PrivacyConfig {
    /// Só providers com retenção zero de dados (`provider.zdr`).
    pub zero_data_retention: bool,
    /// Recusa providers que usam dados para treino (`data_collection: "deny"`).
    pub deny_data_collection: bool,
    /// Lista de providers permitidos (vazio = qualquer um que passe nos filtros).
    pub allowed_providers: Vec<String>,
    /// Providers bloqueados.
    pub blocked_providers: Vec<String>,
    /// Permite cair para outro provider se o primeiro falhar.
    pub allow_fallbacks: bool,
}

impl Default for PrivacyConfig {
    fn default() -> Self {
        Self {
            zero_data_retention: true,
            deny_data_collection: true,
            allowed_providers: Vec::new(),
            blocked_providers: Vec::new(),
            allow_fallbacks: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct HotkeyConfig {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    /// Código virtual da tecla (padrão: espaço, 0x20).
    pub key: u32,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            ctrl: true,
            alt: true,
            shift: false,
            win: false,
            key: 0x20,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct VaultConfig {
    /// Pasta raiz do vault Obsidian (vazio = não configurado).
    pub path: String,
    /// Pasta (relativa ao vault) onde o assistente cria notas.
    pub output_folder: String,
    /// Pastas (relativas) que não entram no índice.
    pub excluded_folders: Vec<String>,
}

impl Default for VaultConfig {
    fn default() -> Self {
        Self {
            path: String::new(),
            output_folder: "Pulse".to_owned(),
            excluded_folders: Vec::new(),
        }
    }
}

/// Prompt de pós-processamento para o Ditado (Speech-to-Text).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct DictationPrompt {
    pub id: String,
    pub name: String,
    pub prompt: String,
}

impl Default for DictationPrompt {
    fn default() -> Self {
        Self {
            id: "clean".to_owned(),
            name: "Limpar e pontuar".to_owned(),
            prompt: default_dictation_prompts()[0].prompt.clone(),
        }
    }
}

pub fn default_dictation_prompts() -> Vec<DictationPrompt> {
    vec![
        DictationPrompt {
            id: "clean".to_owned(),
            name: "Limpar e pontuar".to_owned(),
            prompt: "Corrija pontuação, capitalização e ortografia da transcrição ditada, removendo vícios de linguagem e repetições sem alterar o sentido nem adicionar informações. Devolva apenas o texto final pronto para colar.".to_owned(),
        },
        DictationPrompt {
            id: "professional".to_owned(),
            name: "Tom profissional".to_owned(),
            prompt: "Reescreva a transcrição ditada em português claro, objetivo e profissional (ideal para e-mail ou Slack), preservando todos os fatos e sem inventar detalhes. Devolva apenas o texto final.".to_owned(),
        },
        DictationPrompt {
            id: "bullets".to_owned(),
            name: "Tópicos objetivos".to_owned(),
            prompt: "Organize a transcrição ditada em tópicos concisos em Markdown (- item), mantendo fielmente tudo o que foi dito sem inventar informações. Devolva apenas os tópicos.".to_owned(),
        },
    ]
}

/// Preferências do módulo de Ditado (Speech-to-Text estilo Handy).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct DictationConfig {
    /// Ativa o atalho global de ditado.
    pub enabled: bool,
    /// Atalho global de ditado (padrão: Ctrl + Shift + D).
    pub hotkey: HotkeyConfig,
    /// Passa o texto transcrito pelo modelo OpenRouter configurado antes de colar.
    pub post_process_enabled: bool,
    /// Modelo OpenRouter para pós-processamento (vazio = mesmo modelo do Assistente).
    pub post_process_model: String,
    /// ID do prompt ativo em `post_process_prompts`.
    pub post_process_prompt_id: String,
    /// Prompts disponíveis para pós-processamento.
    pub post_process_prompts: Vec<DictationPrompt>,
    /// Vocabulário personalizado (nomes próprios, jargões técnicos) corrigido na transcrição.
    pub custom_words: Vec<String>,
    /// Método de colagem: `"ctrl_v"` | `"ctrl_shift_v"` | `"shift_insert"` | `"direct"` | `"none"`.
    pub paste_mode: String,
    /// Comportamento da área de transferência: `"dont_modify"` | `"copy_to_clipboard"`.
    pub clipboard_handling: String,
    /// Envia Enter automaticamente após colar.
    pub auto_submit: bool,
    /// Remove vícios de linguagem comuns ("é...", "hã...", "uh", "um") localmente.
    pub remove_filler_words: bool,
    /// Palavras aprendidas: guarda o áudio dos últimos ditados para um modelo
    /// mais preciso reler e aplica o que foi aprendido, com ou sem polimento.
    pub learned_words_enabled: bool,
}

impl Default for DictationConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            hotkey: HotkeyConfig {
                ctrl: true,
                alt: false,
                shift: true,
                win: false,
                key: 0x44, // D
            },
            post_process_enabled: false,
            post_process_model: String::new(),
            post_process_prompt_id: "clean".to_owned(),
            post_process_prompts: default_dictation_prompts(),
            custom_words: Vec::new(),
            paste_mode: "ctrl_v".to_owned(),
            clipboard_handling: "dont_modify".to_owned(),
            auto_submit: false,
            remove_filler_words: true,
            learned_words_enabled: false,
        }
    }
}

/// Preferências do módulo de Reuniões (detecção de chamadas + gravação + ata via OpenRouter).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct MeetingConfig {
    /// Detecta chamadas ativas (Meet, Teams, Zoom, Webex, Discord...) e oferece gravar.
    pub auto_detect_calls: bool,
    /// Modelo OpenRouter para revisão, resumo e ata (vazio = mesmo modelo do Assistente).
    pub summary_model: String,
    /// Ativa o atalho global de reunião (iniciar ou abrir menu de encerrar).
    pub hotkey_enabled: bool,
    /// Atalho global de reunião (padrão: Ctrl + Shift + M).
    pub hotkey: HotkeyConfig,
}

impl Default for MeetingConfig {
    fn default() -> Self {
        Self {
            auto_detect_calls: true,
            summary_model: String::new(),
            hotkey_enabled: false,
            hotkey: HotkeyConfig {
                ctrl: true,
                alt: false,
                shift: true,
                win: false,
                key: 0x4D, // M
            },
        }
    }
}

/// Uma gravação do treino do nome.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct WakeSample {
    /// O que o reconhecimento escreveu (só texto).
    pub text: String,
    /// Apelido que essa gravação ensina (letras normalizadas), se ensinar.
    pub alias: Option<String>,
    /// Ligação com a impressão acústica desta gravação (comparação da voz).
    pub id: Option<String>,
}

impl AssistantConfig {
    /// Apelidos aprendidos (únicos) para casar com o nome de chamada.
    pub fn wake_aliases(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for alias in self.wake_samples.iter().filter_map(|s| s.alias.clone()) {
            if !out.contains(&alias) {
                out.push(alias);
            }
        }
        out
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AssistantConfig {
    pub hotkey: HotkeyConfig,
    /// Escuta contínua de "Pulse" (transcrição local de toda fala detectada).
    pub wake_word: bool,
    /// Nome de chamada ("Pulse", "Clipper"…), reconhecido com tolerância
    /// a pequenas variações da transcrição.
    pub wake_name: String,
    /// Gravações do treino do nome: o texto literal transcrito e o apelido
    /// que ele ensina (nunca o áudio). Removíveis uma a uma.
    pub wake_samples: Vec<WakeSample>,
    /// Responde também em voz (TTS local).
    pub speak_answers: bool,
    /// Depois de falar a resposta, reabre o microfone por alguns segundos
    /// para continuar a mesma conversa sem o atalho.
    pub follow_up: bool,
    /// Velocidade da fala (0.6..=1.6).
    pub speech_rate: f32,
    /// Voz local preferida (ID do catálogo em `models.rs`).
    pub voice: String,
    /// Locutor dentro do modelo de voz (-1 = padrão do modelo).
    pub voice_sid: i32,
    /// Modelo de fala→texto preferido (vazio = o melhor instalado).
    pub stt_model: String,
    /// Idioma da fala forçado na transcrição ("pt", "en"…; vazio = detectar).
    /// Só o Whisper aceita; o Parakeet sempre detecta sozinho.
    pub speech_language: String,
    /// ID do modelo OpenRouter para conversa e tools.
    pub model: String,
    /// Modelo para perguntas com print (vazio = o mesmo de `model`).
    pub vision_model: String,
    pub privacy: PrivacyConfig,
    /// Motor de busca: `"openrouter"` (plugin web) ou `"brave"` (chave própria).
    pub web_search: String,
    /// Orçamento diário em USD (0 = sem limite).
    pub daily_budget_usd: f64,
    /// Orçamento mensal em USD (0 = sem limite).
    pub monthly_budget_usd: f64,
    pub vault: VaultConfig,
    /// Segundos até o cartão sumir depois da resposta.
    pub card_seconds: u32,
    /// Minutos sem falar até a próxima pergunta abrir conversa nova
    /// (0 = nunca: continua até o teto de contexto).
    pub conversation_idle_minutes: u32,
    /// Ao encher o contexto: `true` resume as trocas antigas e continua;
    /// `false` começa conversa nova sem gastar com o resumo.
    pub compact_context: bool,
    /// Usa a memória do usuário (`memory.json`) nas respostas e oferece a
    /// tool de guardar fatos quando ele pede.
    pub memory_enabled: bool,
    /// Curadoria automática quando a conversa esfria (uma chamada curta ao
    /// modelo configurado, só se houve trocas novas).
    pub memory_auto_curate: bool,
    /// Configurações do Ditado (Speech-to-Text + pós-processamento OpenRouter).
    pub dictation: DictationConfig,
    /// Configurações do Gerenciamento de Reuniões.
    pub meeting: MeetingConfig,
}

impl Default for AssistantConfig {
    fn default() -> Self {
        Self {
            hotkey: HotkeyConfig::default(),
            wake_word: false,
            wake_name: DEFAULT_WAKE_NAME.to_owned(),
            wake_samples: Vec::new(),
            speak_answers: true,
            follow_up: true,
            speech_rate: 1.05,
            voice: DEFAULT_VOICE.to_owned(),
            voice_sid: -1,
            stt_model: String::new(),
            speech_language: "pt".to_owned(),
            model: DEFAULT_MODEL.to_owned(),
            vision_model: String::new(),
            privacy: PrivacyConfig::default(),
            web_search: "openrouter".to_owned(),
            daily_budget_usd: 0.5,
            monthly_budget_usd: 5.0,
            vault: VaultConfig::default(),
            card_seconds: 8,
            conversation_idle_minutes: 10,
            compact_context: true,
            memory_enabled: true,
            memory_auto_curate: true,
            dictation: DictationConfig::default(),
            meeting: MeetingConfig::default(),
        }
    }
}

fn clean_list(items: Vec<String>, lower: bool, max: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in items {
        let mut item = raw.trim().to_owned();
        if lower {
            item = item.to_ascii_lowercase();
        }
        if item.is_empty() || out.iter().any(|e| e.eq_ignore_ascii_case(&item)) {
            continue;
        }
        out.push(item);
        if out.len() >= max {
            break;
        }
    }
    out
}

/// Aceita só IDs no formato `autor/modelo[:variante]` sem espaços.
pub fn is_valid_model_id(id: &str) -> bool {
    let id = id.trim();
    !id.is_empty()
        && id.len() <= 120
        && id.contains('/')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.' | ':'))
}

/// Combinações de modificadores que nunca podem virar atalho global.
fn hotkey_is_usable(h: &HotkeyConfig) -> bool {
    let modifiers = [h.ctrl, h.alt, h.shift, h.win]
        .iter()
        .filter(|m| **m)
        .count();
    // Exige ao menos um modificador além de Shift: atalho de tecla solta
    // atrapalharia jogos e digitação.
    modifiers >= 1 && (h.ctrl || h.alt || h.win) && (0x08..=0xFE).contains(&h.key)
}

/// Nome de chamada aceito: 2 a 20 letras (espaço e hífen no meio).
pub fn clean_wake_name(raw: &str) -> Option<String> {
    let name = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let letters = name.chars().filter(|c| c.is_alphabetic()).count();
    let valid = (2..=20).contains(&letters)
        && name.chars().count() <= 24
        && name
            .chars()
            .all(|c| c.is_alphabetic() || c == ' ' || c == '-');
    valid.then_some(name)
}

impl AssistantConfig {
    pub fn sanitized(mut self) -> Self {
        self.wake_name =
            clean_wake_name(&self.wake_name).unwrap_or_else(|| DEFAULT_WAKE_NAME.to_owned());
        let mut samples: Vec<WakeSample> = Vec::new();
        for sample in std::mem::take(&mut self.wake_samples) {
            let text: String = sample.text.trim().chars().take(80).collect();
            if text.is_empty() || samples.len() >= super::intent::MAX_WAKE_ALIASES {
                continue;
            }
            let alias = sample.alias.and_then(|a| super::intent::clean_alias(&a));
            let id = sample.id.filter(|id| {
                (4..=40).contains(&id.len())
                    && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            });
            samples.push(WakeSample { text, alias, id });
        }
        self.wake_samples = samples;
        if !hotkey_is_usable(&self.hotkey) {
            self.hotkey = HotkeyConfig::default();
        }
        self.speech_rate = if self.speech_rate.is_finite() {
            self.speech_rate.clamp(0.6, 1.6)
        } else {
            1.0
        };
        let voice_ok = super::models::find(&self.voice)
            .is_some_and(|m| m.kind == super::models::ModelKind::Tts);
        if !voice_ok {
            self.voice = DEFAULT_VOICE.to_owned();
        }
        self.voice_sid = self.voice_sid.clamp(-1, 60);
        let lang = self.speech_language.trim().to_ascii_lowercase();
        self.speech_language = if SPEECH_LANGUAGES.contains(&lang.as_str()) {
            lang
        } else {
            "pt".to_owned()
        };
        let stt_ok = super::models::find(&self.stt_model)
            .is_some_and(|m| m.kind == super::models::ModelKind::Stt);
        if !stt_ok {
            self.stt_model.clear();
        }
        if !is_valid_model_id(&self.model) {
            self.model = DEFAULT_MODEL.to_owned();
        }
        self.model = self.model.trim().to_owned();
        self.vision_model = if is_valid_model_id(&self.vision_model) {
            self.vision_model.trim().to_owned()
        } else {
            String::new()
        };
        self.privacy.allowed_providers =
            clean_list(self.privacy.allowed_providers, true, MAX_PROVIDERS);
        self.privacy.blocked_providers =
            clean_list(self.privacy.blocked_providers, true, MAX_PROVIDERS);
        if self.web_search != "brave" {
            self.web_search = "openrouter".to_owned();
        }
        for budget in [&mut self.daily_budget_usd, &mut self.monthly_budget_usd] {
            if !budget.is_finite() || *budget < 0.0 {
                *budget = 0.0;
            }
            *budget = budget.min(10_000.0);
        }
        self.vault.path = self.vault.path.trim().to_owned();
        let folder = self
            .vault
            .output_folder
            .trim()
            .trim_matches(|c| c == '/' || c == '\\')
            .to_owned();
        self.vault.output_folder = if folder.is_empty() || folder.contains("..") {
            "Pulse".to_owned()
        } else {
            folder
        };
        self.vault.excluded_folders = clean_list(self.vault.excluded_folders, false, 64)
            .into_iter()
            .filter(|f| !f.contains(".."))
            .collect();
        self.card_seconds = self.card_seconds.clamp(3, 60);
        self.conversation_idle_minutes = self.conversation_idle_minutes.min(240);
        if !hotkey_is_usable(&self.dictation.hotkey) {
            self.dictation.hotkey = DictationConfig::default().hotkey;
        }
        self.dictation.post_process_model = if is_valid_model_id(&self.dictation.post_process_model)
        {
            self.dictation.post_process_model.trim().to_owned()
        } else {
            String::new()
        };
        if self.dictation.post_process_prompts.is_empty() {
            self.dictation.post_process_prompts = default_dictation_prompts();
        } else {
            self.dictation.post_process_prompts.truncate(16);
            for p in &mut self.dictation.post_process_prompts {
                p.id = p.id.trim().chars().take(40).collect();
                p.name = p.name.trim().chars().take(60).collect();
                p.prompt = p.prompt.trim().chars().take(2000).collect();
            }
            self.dictation
                .post_process_prompts
                .retain(|p| !p.id.is_empty() && !p.name.is_empty() && !p.prompt.is_empty());
            if self.dictation.post_process_prompts.is_empty() {
                self.dictation.post_process_prompts = default_dictation_prompts();
            }
        }
        if !self
            .dictation
            .post_process_prompts
            .iter()
            .any(|p| p.id == self.dictation.post_process_prompt_id)
        {
            self.dictation.post_process_prompt_id =
                self.dictation.post_process_prompts[0].id.clone();
        }
        self.dictation.custom_words = clean_list(self.dictation.custom_words, false, 120);
        // Compatibilidade com configs antigas que salvavam `"clipboard"`.
        if self.dictation.paste_mode == "clipboard" {
            self.dictation.paste_mode = "none".to_owned();
            self.dictation.clipboard_handling = "copy_to_clipboard".to_owned();
        }
        if !matches!(
            self.dictation.paste_mode.as_str(),
            "ctrl_v" | "ctrl_shift_v" | "shift_insert" | "direct" | "none"
        ) {
            self.dictation.paste_mode = "ctrl_v".to_owned();
        }
        if !matches!(
            self.dictation.clipboard_handling.as_str(),
            "dont_modify" | "copy_to_clipboard"
        ) {
            self.dictation.clipboard_handling = "dont_modify".to_owned();
        }
        self.meeting.summary_model = if is_valid_model_id(&self.meeting.summary_model) {
            self.meeting.summary_model.trim().to_owned()
        } else {
            String::new()
        };
        self
    }

    /// Modelo efetivo para pós-processamento de ditado.
    pub fn dictation_model_or_default(&self) -> &str {
        if self.dictation.post_process_model.is_empty() {
            &self.model
        } else {
            &self.dictation.post_process_model
        }
    }

    /// Modelo efetivo para revisão/resumo/ata de reuniões.
    pub fn meeting_model_or_default(&self) -> &str {
        if self.meeting.summary_model.is_empty() {
            &self.model
        } else {
            &self.meeting.summary_model
        }
    }

    /// Modelo efetivo para pedidos com imagem.
    pub fn vision_model_or_default(&self) -> &str {
        if self.vision_model.is_empty() {
            &self.model
        } else {
            &self.vision_model
        }
    }
}

static LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn lock() -> &'static Mutex<()> {
    LOCK.get_or_init(|| Mutex::new(()))
}

fn config_file() -> PathBuf {
    crate::storage::paths::pulse_local_dir().join("assistant-preferences.json")
}

pub fn load() -> AssistantConfig {
    let _guard = lock().lock().unwrap_or_else(|e| e.into_inner());
    load_unlocked()
}

fn load_unlocked() -> AssistantConfig {
    fs::read_to_string(config_file())
        .ok()
        .and_then(|content| serde_json::from_str::<AssistantConfig>(&content).ok())
        .unwrap_or_default()
        .sanitized()
}

pub fn save(config: AssistantConfig) -> Result<AssistantConfig, String> {
    let _guard = lock().lock().unwrap_or_else(|e| e.into_inner());
    let clean = config.sanitized();
    let file = config_file();
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let content = serde_json::to_string_pretty(&clean).map_err(|e| e.to_string())?;
    // Escrita atômica: arquivo temporário + rename.
    let tmp = file.with_extension("json.tmp");
    fs::write(&tmp, content).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &file).map_err(|e| e.to_string())?;
    Ok(clean)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_private_and_budgeted() {
        let cfg = AssistantConfig::default();
        assert!(cfg.privacy.zero_data_retention);
        assert!(cfg.privacy.deny_data_collection);
        assert!(!cfg.wake_word);
        assert!(cfg.daily_budget_usd > 0.0);
        assert_eq!(cfg.web_search, "openrouter");
    }

    #[test]
    fn wake_name_is_validated() {
        assert_eq!(clean_wake_name("  Clipper ").as_deref(), Some("Clipper"));
        assert_eq!(clean_wake_name("Rei  Clip").as_deref(), Some("Rei Clip"));
        assert_eq!(clean_wake_name("x"), None);
        assert_eq!(clean_wake_name("abre; rm"), None);
        assert_eq!(clean_wake_name("123"), None);
        let cfg = AssistantConfig {
            wake_name: "!".into(),
            ..AssistantConfig::default()
        }
        .sanitized();
        assert_eq!(cfg.wake_name, DEFAULT_WAKE_NAME);
    }

    #[test]
    fn sanitize_rejects_bad_values() {
        let cfg = AssistantConfig {
            hotkey: HotkeyConfig {
                ctrl: false,
                alt: false,
                shift: true,
                win: false,
                key: 0x41,
            },
            speech_rate: f32::NAN,
            model: "não é id".into(),
            vision_model: "openai/gpt-x".into(),
            web_search: "google".into(),
            daily_budget_usd: -3.0,
            monthly_budget_usd: f64::INFINITY,
            privacy: PrivacyConfig {
                allowed_providers: vec![" OpenAI ".into(), "openai".into(), "".into()],
                ..PrivacyConfig::default()
            },
            vault: VaultConfig {
                path: "  C:\\Vault  ".into(),
                output_folder: "../fora".into(),
                excluded_folders: vec!["Diário".into(), "../x".into(), "diário".into()],
            },
            card_seconds: 0,
            voice: "silero-vad".into(),
            ..AssistantConfig::default()
        }
        .sanitized();
        assert_eq!(cfg.voice, DEFAULT_VOICE);
        assert_eq!(cfg.hotkey, HotkeyConfig::default());
        assert_eq!(cfg.speech_rate, 1.0);
        assert_eq!(cfg.model, DEFAULT_MODEL);
        assert_eq!(cfg.vision_model, "openai/gpt-x");
        assert_eq!(cfg.web_search, "openrouter");
        assert_eq!(cfg.daily_budget_usd, 0.0);
        assert_eq!(cfg.monthly_budget_usd, 0.0);
        assert_eq!(cfg.privacy.allowed_providers, vec!["openai".to_owned()]);
        assert_eq!(cfg.vault.path, "C:\\Vault");
        assert_eq!(cfg.vault.output_folder, "Pulse");
        assert_eq!(cfg.vault.excluded_folders, vec!["Diário".to_owned()]);
        assert_eq!(cfg.card_seconds, 3);
    }

    #[test]
    fn model_id_validation() {
        assert!(is_valid_model_id("anthropic/claude-haiku-5.5"));
        assert!(is_valid_model_id("openai/gpt-5-mini:online"));
        assert!(!is_valid_model_id("semautor"));
        assert!(!is_valid_model_id("a/b c"));
        assert!(!is_valid_model_id(""));
    }

    #[test]
    fn vision_model_falls_back_to_main_model() {
        let cfg = AssistantConfig::default();
        assert_eq!(cfg.vision_model_or_default(), DEFAULT_MODEL);
    }
}
