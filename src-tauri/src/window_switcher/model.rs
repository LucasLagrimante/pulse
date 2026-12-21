//! Lógica pura do Pulse Alt+Tab: ordem de uso recente, navegação, teclas e
//! geometria do painel. Sem X11 nem Tauri, para ser testada em qualquer SO.

/// Ordem MRU: primeiro as janelas do histórico de ativação (mais recente
/// antes), depois as que nunca foram vistas ativas, do topo da pilha para
/// baixo, e por fim qualquer outra janela presente na ordem recebida.
pub fn mru_order(present: &[u64], history: &[u64], stacking_bottom_to_top: &[u64]) -> Vec<u64> {
    let mut order: Vec<u64> = Vec::with_capacity(present.len());
    let push = |id: u64, order: &mut Vec<u64>| {
        if present.contains(&id) && !order.contains(&id) {
            order.push(id);
        }
    };
    for id in history {
        push(*id, &mut order);
    }
    for id in stacking_bottom_to_top.iter().rev() {
        push(*id, &mut order);
    }
    for id in present {
        push(*id, &mut order);
    }
    order
}

/// Registra `id` como a janela ativa mais recente (sem duplicar, com teto).
pub fn note_active(history: &mut Vec<u64>, id: u64, cap: usize) {
    if id == 0 {
        return;
    }
    history.retain(|known| *known != id);
    history.insert(0, id);
    history.truncate(cap);
}

/// Seleção inicial: a janela anterior (índice 1), como o Alt+Tab do sistema;
/// com Shift, a última. Lista de uma janela só seleciona ela mesma.
pub fn initial_selection(len: usize, reverse: bool) -> usize {
    match len {
        0 | 1 => 0,
        _ if reverse => len - 1,
        _ => 1,
    }
}

/// Avança `delta` posições com volta ao início/fim.
pub fn step(selected: usize, len: usize, delta: i64) -> usize {
    if len == 0 {
        return 0;
    }
    let len_i = len as i64;
    (((selected as i64 + delta) % len_i + len_i) % len_i) as usize
}

/// Move uma linha na grade (setas para cima/baixo), sem dar a volta: fora da
/// grade fica onde está.
pub fn step_row(selected: usize, len: usize, columns: usize, down: bool) -> usize {
    if len == 0 || columns == 0 {
        return 0;
    }
    if down {
        let next = selected + columns;
        if next < len {
            next
        } else {
            selected
        }
    } else {
        selected.checked_sub(columns).unwrap_or(selected)
    }
}

/// O que uma tecla faz com o painel aberto e o Alt ainda pressionado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    Next,
    Prev,
    RowDown,
    RowUp,
    Commit,
    Cancel,
    CloseSelected,
    Search,
    Ignore,
}

// Keysyms de <X11/keysymdef.h>.
pub const XK_TAB: u64 = 0xff09;
pub const XK_ISO_LEFT_TAB: u64 = 0xfe20;
const XK_LEFT: u64 = 0xff51;
const XK_UP: u64 = 0xff52;
const XK_RIGHT: u64 = 0xff53;
const XK_DOWN: u64 = 0xff54;
const XK_ESCAPE: u64 = 0xff1b;
const XK_RETURN: u64 = 0xff0d;
const XK_KP_ENTER: u64 = 0xff8d;
const XK_DELETE: u64 = 0xffff;
const XK_SPACE: u64 = 0x0020;
const XK_SLASH: u64 = 0x002f;
const XK_Q_UPPER: u64 = 0x0051;
const XK_Q_LOWER: u64 = 0x0071;
const XK_META_L: u64 = 0xffe7;
const XK_META_R: u64 = 0xffe8;
const XK_ALT_L: u64 = 0xffe9;
const XK_ALT_R: u64 = 0xffea;

pub fn key_action(keysym: u64, shift: bool) -> KeyAction {
    match keysym {
        XK_TAB if shift => KeyAction::Prev,
        XK_TAB => KeyAction::Next,
        XK_ISO_LEFT_TAB => KeyAction::Prev,
        XK_RIGHT => KeyAction::Next,
        XK_LEFT => KeyAction::Prev,
        XK_DOWN => KeyAction::RowDown,
        XK_UP => KeyAction::RowUp,
        XK_RETURN | XK_KP_ENTER => KeyAction::Commit,
        XK_ESCAPE => KeyAction::Cancel,
        XK_Q_LOWER | XK_Q_UPPER | XK_DELETE => KeyAction::CloseSelected,
        XK_SPACE | XK_SLASH => KeyAction::Search,
        _ => KeyAction::Ignore,
    }
}

/// Soltar o Alt confirma a escolha.
pub fn is_alt_key(keysym: u64) -> bool {
    matches!(keysym, XK_ALT_L | XK_ALT_R | XK_META_L | XK_META_R)
}

/// Ponte entre a captura de teclado da plataforma (thread do X no Linux,
/// hook `WH_KEYBOARD_LL` no Windows) e a sessão do alternador.
pub trait Handler: Send + Sync + 'static {
    /// Alt+Tab apertado sem sessão aberta. `true` = sessão aberta, segurar o teclado.
    fn begin(&self, reverse: bool) -> bool;
    fn key(&self, action: KeyAction);
    /// Alt solto: confirma a janela selecionada.
    fn alt_released(&self);
    /// Janela ativa mudou (histórico MRU).
    fn active_changed(&self, id: u64);
    /// A sessão ainda quer o teclado (falso depois de commit/cancel/busca).
    fn wants_keyboard(&self) -> bool;
}

// Códigos de tecla virtual do Windows (`VK_*`), para o hook de teclado.
pub const VK_TAB: u32 = 0x09;
const VK_RETURN: u32 = 0x0D;
const VK_SHIFT: u32 = 0x10;
const VK_CONTROL: u32 = 0x11;
const VK_MENU: u32 = 0x12;
const VK_ESCAPE: u32 = 0x1B;
const VK_SPACE: u32 = 0x20;
const VK_LEFT: u32 = 0x25;
const VK_UP: u32 = 0x26;
const VK_RIGHT: u32 = 0x27;
const VK_DOWN: u32 = 0x28;
const VK_DELETE: u32 = 0x2E;
const VK_Q: u32 = 0x51;
const VK_LWIN: u32 = 0x5B;
const VK_RWIN: u32 = 0x5C;
const VK_LSHIFT: u32 = 0xA0;
const VK_RSHIFT: u32 = 0xA1;
const VK_LCONTROL: u32 = 0xA2;
const VK_RCONTROL: u32 = 0xA3;
const VK_LMENU: u32 = 0xA4;
const VK_RMENU: u32 = 0xA5;
const VK_OEM_2: u32 = 0xBF;
/// Tecla sem função atribuída: injetada antes de soltar o Alt para o app em
/// foco não abrir a barra de menu (Alt "sozinho" depois do Tab engolido).
pub const VK_DUMMY: u32 = 0xE8;

pub fn key_action_vk(vk: u32, shift: bool) -> KeyAction {
    match vk {
        VK_TAB if shift => KeyAction::Prev,
        VK_TAB | VK_RIGHT => KeyAction::Next,
        VK_LEFT => KeyAction::Prev,
        VK_DOWN => KeyAction::RowDown,
        VK_UP => KeyAction::RowUp,
        VK_RETURN => KeyAction::Commit,
        VK_ESCAPE => KeyAction::Cancel,
        VK_Q | VK_DELETE => KeyAction::CloseSelected,
        VK_SPACE | VK_OEM_2 => KeyAction::Search,
        _ => KeyAction::Ignore,
    }
}

/// O que o hook faz com o evento de teclado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookDecision {
    Pass,
    Swallow,
    /// Injeta [`VK_DUMMY`] e deixa o evento (soltura do Alt) seguir.
    PassAfterDummy,
}

/// O que o hook avisa à sessão (fora do callback).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookEvent {
    Begin { reverse: bool },
    Action(KeyAction),
    AltReleased,
}

/// Estado do hook `WH_KEYBOARD_LL` do Windows: modificadores físicos e as
/// teclas cujo keydown foi engolido (o keyup delas também é).
#[derive(Debug, Clone, Copy, Default)]
pub struct AltTabKeys {
    alt: bool,
    shift: bool,
    ctrl: bool,
    win: bool,
    /// Algo foi engolido com este Alt pressionado: a soltura leva a tecla neutra.
    combo: bool,
    swallowed: [u64; 4],
}

impl AltTabKeys {
    fn mark(&mut self, vk: u32, on: bool) {
        if vk >= 256 {
            return;
        }
        let bit = 1u64 << (vk % 64);
        let slot = &mut self.swallowed[vk as usize / 64];
        if on {
            *slot |= bit;
        } else {
            *slot &= !bit;
        }
    }

    fn was_swallowed(&self, vk: u32) -> bool {
        vk < 256 && self.swallowed[vk as usize / 64] & (1u64 << (vk % 64)) != 0
    }

    /// Decide um evento físico. `holding` = há sessão segurando o teclado
    /// (painel aberto com o Alt pressionado).
    pub fn key(
        &mut self,
        vk: u32,
        down: bool,
        injected: bool,
        holding: bool,
    ) -> (HookDecision, Option<HookEvent>) {
        if injected {
            return (HookDecision::Pass, None);
        }
        match vk {
            VK_MENU | VK_LMENU | VK_RMENU => {
                if down {
                    if !self.alt {
                        self.combo = false;
                    }
                    self.alt = true;
                    return (HookDecision::Pass, None);
                }
                self.alt = false;
                let combo = std::mem::take(&mut self.combo);
                return match (holding, combo) {
                    (true, _) => (HookDecision::PassAfterDummy, Some(HookEvent::AltReleased)),
                    (false, true) => (HookDecision::PassAfterDummy, None),
                    _ => (HookDecision::Pass, None),
                };
            }
            VK_SHIFT | VK_LSHIFT | VK_RSHIFT => {
                self.shift = down;
                return (HookDecision::Pass, None);
            }
            VK_CONTROL | VK_LCONTROL | VK_RCONTROL => {
                self.ctrl = down;
                return (HookDecision::Pass, None);
            }
            VK_LWIN | VK_RWIN => {
                self.win = down;
                return (HookDecision::Pass, None);
            }
            _ => {}
        }

        if !down {
            if self.was_swallowed(vk) {
                self.mark(vk, false);
                return (HookDecision::Swallow, None);
            }
            return (HookDecision::Pass, None);
        }

        // Ctrl+Alt (AltGr em teclados ABNT/internacionais) e Win ficam com o sistema.
        let alt_tab = vk == VK_TAB && self.alt && !self.ctrl && !self.win;
        if alt_tab && !holding {
            self.combo = true;
            self.mark(vk, true);
            return (
                HookDecision::Swallow,
                Some(HookEvent::Begin {
                    reverse: self.shift,
                }),
            );
        }
        if holding && self.alt {
            self.combo = true;
            self.mark(vk, true);
            let action = key_action_vk(vk, self.shift);
            return (
                HookDecision::Swallow,
                (action != KeyAction::Ignore).then_some(HookEvent::Action(action)),
            );
        }
        (HookDecision::Pass, None)
    }
}

/// Folga da sombra do painel em volta dele, por lado, quando a janela é
/// transparente (Linux). No Windows a janela é opaca e do tamanho do painel.
pub const SHADOW_MARGIN: u32 = 8;

/// Geometria do painel em pixels lógicos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub columns: usize,
    pub visible_rows: usize,
    pub width: u32,
    pub height: u32,
}

pub const CARD_WIDTH: u32 = 224;
pub const CARD_HEIGHT: u32 = 196;
pub const CARD_GAP: u32 = 14;
/// Por lado: folga da sombra do painel na janela transparente (8px) + padding
/// do painel que reserva a sombra `raised-sm` dos cartões (22px; AGENTS.md
/// 4.5) + borda de 1px + 1px de arredondamento. Igual ao `WindowSwitcher.css`.
pub const PANEL_PADDING: u32 = 32;
/// Cabeçalho (título + contagem) e rodapé (atalhos).
pub const PANEL_CHROME: u32 = 104;
const MAX_COLUMNS: usize = 6;
const MIN_WIDTH: u32 = 560;

/// Colunas e tamanho do painel para `count` janelas cabendo em
/// `max_width`×`max_height` (área útil do monitor, lógica).
pub fn layout_for(count: usize, max_width: u32, max_height: u32) -> Layout {
    let inner = |n: u32, size: u32| n * size + n.saturating_sub(1) * CARD_GAP;
    let fit_columns =
        ((max_width.saturating_sub(2 * PANEL_PADDING) + CARD_GAP) / (CARD_WIDTH + CARD_GAP)).max(1);
    let columns = count.clamp(1, MAX_COLUMNS).min(fit_columns as usize);
    let rows = count.max(1).div_ceil(columns);
    let fit_rows = ((max_height.saturating_sub(2 * PANEL_PADDING + PANEL_CHROME) + CARD_GAP)
        / (CARD_HEIGHT + CARD_GAP))
        .max(1) as usize;
    let visible_rows = rows.min(fit_rows);
    let width = (inner(columns as u32, CARD_WIDTH) + 2 * PANEL_PADDING)
        .max(MIN_WIDTH)
        .min(max_width.max(MIN_WIDTH));
    let height = (inner(visible_rows as u32, CARD_HEIGHT) + 2 * PANEL_PADDING + PANEL_CHROME)
        .min(max_height.max(1));
    Layout {
        columns,
        visible_rows,
        width,
        height,
    }
}

/// Ação do KDE que precisa ser liberada (`Alt+Tab`/`Alt+Shift+Backtab`).
pub const KWIN_ACTIONS: [&str; 2] = ["Walk Through Windows", "Walk Through Windows (Reverse)"];

/// Encontra o id completo (`[componente, ação, nome do componente, nome da
/// ação]`) de uma ação na lista do `allActionsForComponent`; o kglobalaccel
/// só responde com os quatro campos preenchidos.
pub fn find_action_id(all: &[Vec<String>], action: &str) -> Option<Vec<String>> {
    all.iter()
        .find(|id| id.get(1).map(String::as_str) == Some(action))
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LMENU: u32 = 0xA4;
    const LSHIFT: u32 = 0xA0;
    const LCTRL: u32 = 0xA2;

    #[test]
    fn hook_alt_tab_begins_and_swallows_tab_pair() {
        let mut keys = AltTabKeys::default();
        assert_eq!(
            keys.key(LMENU, true, false, false),
            (HookDecision::Pass, None)
        );
        assert_eq!(
            keys.key(VK_TAB, true, false, false),
            (
                HookDecision::Swallow,
                Some(HookEvent::Begin { reverse: false })
            )
        );
        // Sessão aberta: o keyup do Tab também some, e o próximo Tab avança.
        assert_eq!(
            keys.key(VK_TAB, false, false, true),
            (HookDecision::Swallow, None)
        );
        assert_eq!(
            keys.key(VK_TAB, true, false, true),
            (
                HookDecision::Swallow,
                Some(HookEvent::Action(KeyAction::Next))
            )
        );
        assert_eq!(
            keys.key(VK_TAB, false, false, true),
            (HookDecision::Swallow, None)
        );
        // Soltar o Alt confirma e leva a tecla neutra (sem menu no app).
        assert_eq!(
            keys.key(LMENU, false, false, true),
            (HookDecision::PassAfterDummy, Some(HookEvent::AltReleased))
        );
    }

    #[test]
    fn hook_keys_in_session_become_actions() {
        let mut keys = AltTabKeys::default();
        keys.key(LMENU, true, false, false);
        keys.key(VK_TAB, true, false, false);
        assert_eq!(
            keys.key(LSHIFT, true, false, true),
            (HookDecision::Pass, None)
        );
        assert_eq!(
            keys.key(VK_TAB, true, false, true).1,
            Some(HookEvent::Action(KeyAction::Prev))
        );
        assert_eq!(
            keys.key(VK_Q, true, false, true).1,
            Some(HookEvent::Action(KeyAction::CloseSelected))
        );
        // Tecla sem função: engolida, sem evento (não vaza para o app).
        assert_eq!(
            keys.key(0x41, true, false, true),
            (HookDecision::Swallow, None)
        );
        // Esc com sessão: cancela.
        assert_eq!(
            keys.key(VK_ESCAPE, true, false, true).1,
            Some(HookEvent::Action(KeyAction::Cancel))
        );
    }

    #[test]
    fn hook_leaves_other_shortcuts_alone() {
        let mut keys = AltTabKeys::default();
        // Tab sem Alt.
        assert_eq!(
            keys.key(VK_TAB, true, false, false),
            (HookDecision::Pass, None)
        );
        assert_eq!(
            keys.key(VK_TAB, false, false, false),
            (HookDecision::Pass, None)
        );
        // AltGr (Ctrl+Alt) + Tab fica com o sistema.
        keys.key(LCTRL, true, false, false);
        keys.key(LMENU, true, false, false);
        assert_eq!(
            keys.key(VK_TAB, true, false, false),
            (HookDecision::Pass, None)
        );
        keys.key(LCTRL, false, false, false);
        // Alt+F4 sem sessão passa; o Alt solto sem nada engolido também.
        assert_eq!(
            keys.key(0x73, true, false, false),
            (HookDecision::Pass, None)
        );
        assert_eq!(
            keys.key(LMENU, false, false, false),
            (HookDecision::Pass, None)
        );
        // Eventos injetados (inclusive a tecla neutra) nunca são tocados.
        assert_eq!(
            keys.key(VK_DUMMY, true, true, true),
            (HookDecision::Pass, None)
        );
    }

    #[test]
    fn hook_alt_release_after_search_still_gets_dummy() {
        let mut keys = AltTabKeys::default();
        keys.key(LMENU, true, false, false);
        keys.key(VK_TAB, true, false, false);
        // Espaço abriu a busca: a sessão larga o teclado.
        keys.key(VK_SPACE, true, false, true);
        assert_eq!(
            keys.key(VK_SPACE, false, false, false),
            (HookDecision::Swallow, None)
        );
        assert_eq!(
            keys.key(LMENU, false, false, false),
            (HookDecision::PassAfterDummy, None)
        );
    }

    #[test]
    fn mru_prefers_history_then_stacking_then_rest() {
        let present = [10, 20, 30, 40];
        // 30 ativada por último, depois 10; 99 já fechou.
        let history = [30, 99, 10];
        // Pilha de baixo para cima: 40 está no topo entre as não vistas.
        let stacking = [20, 10, 40, 30];
        assert_eq!(
            mru_order(&present, &history, &stacking),
            vec![30, 10, 40, 20]
        );
        // Sem histórico nem pilha: ordem recebida.
        assert_eq!(mru_order(&present, &[], &[]), vec![10, 20, 30, 40]);
    }

    #[test]
    fn note_active_moves_to_front_without_duplicates() {
        let mut history = vec![1, 2, 3];
        note_active(&mut history, 3, 8);
        assert_eq!(history, vec![3, 1, 2]);
        note_active(&mut history, 0, 8);
        assert_eq!(history, vec![3, 1, 2]);
        note_active(&mut history, 4, 3);
        assert_eq!(history, vec![4, 3, 1]);
    }

    #[test]
    fn selection_starts_on_previous_window() {
        assert_eq!(initial_selection(0, false), 0);
        assert_eq!(initial_selection(1, false), 0);
        assert_eq!(initial_selection(5, false), 1);
        assert_eq!(initial_selection(5, true), 4);
    }

    #[test]
    fn step_wraps_both_ways() {
        assert_eq!(step(4, 5, 1), 0);
        assert_eq!(step(0, 5, -1), 4);
        assert_eq!(step(2, 5, 7), 4);
        assert_eq!(step(0, 0, 1), 0);
    }

    #[test]
    fn row_steps_stay_inside_grid() {
        assert_eq!(step_row(1, 10, 4, true), 5);
        assert_eq!(step_row(7, 10, 4, true), 7);
        assert_eq!(step_row(5, 10, 4, false), 1);
        assert_eq!(step_row(2, 10, 4, false), 2);
    }

    #[test]
    fn keys_map_to_actions() {
        assert_eq!(key_action(XK_TAB, false), KeyAction::Next);
        assert_eq!(key_action(XK_TAB, true), KeyAction::Prev);
        assert_eq!(key_action(XK_ISO_LEFT_TAB, true), KeyAction::Prev);
        assert_eq!(key_action(0xff1b, false), KeyAction::Cancel);
        assert_eq!(key_action(0x71, false), KeyAction::CloseSelected);
        assert_eq!(key_action(0x20, false), KeyAction::Search);
        assert_eq!(key_action(0x61, false), KeyAction::Ignore);
        assert!(is_alt_key(0xffe9) && is_alt_key(0xffea));
        assert!(!is_alt_key(XK_TAB));
    }

    #[test]
    fn layout_grows_with_windows_and_respects_screen() {
        let one = layout_for(1, 1920, 1040);
        assert_eq!(one.columns, 1);
        assert_eq!(one.width, MIN_WIDTH);
        let many = layout_for(14, 1920, 1040);
        assert_eq!(many.columns, 6);
        assert_eq!(many.visible_rows, 3);
        assert!(many.width <= 1920 && many.height <= 1040);
        // Tela estreita: menos colunas, mais linhas (com rolagem).
        let narrow = layout_for(14, 800, 600);
        assert_eq!(narrow.columns, 3);
        assert_eq!(narrow.visible_rows, 2);
        assert!(narrow.width <= 800);
    }

    #[test]
    fn kwin_action_id_is_found_with_all_fields() {
        let all = vec![
            vec![
                "kwin".into(),
                "ShowDesktopGrid".into(),
                "KWin".into(),
                "Grade".into(),
            ],
            vec![
                "kwin".into(),
                "Walk Through Windows".into(),
                "KWin".into(),
                "Passear pelas janelas".into(),
            ],
        ];
        let id = find_action_id(&all, KWIN_ACTIONS[0]).expect("ação encontrada");
        assert_eq!(id.len(), 4);
        assert_eq!(id[3], "Passear pelas janelas");
        assert!(find_action_id(&all, KWIN_ACTIONS[1]).is_none());
    }
}
