//! Decisões geométricas puras da Dock (banda, hot corner, leave) — ver `mod.rs`.

use super::*;

/// Cursor nas últimas `edge_px` linhas do monitor (e dentro da largura dele).
pub(in crate::custom_dock::dock_window) fn at_bottom_edge(
    cursor: POINT,
    monitor: RECT,
    edge_px: i32,
) -> bool {
    cursor.y >= monitor.bottom - edge_px.max(1)
        && cursor.x >= monitor.left
        && cursor.x < monitor.right
}

/// Cursor no hot corner: última linha do monitor **e** dentro da faixa
/// horizontal da Dock (`band_left..band_right`, já com folga).
///
/// A borda inferior inteira não pode revelar: a permanência é medida por
/// `cursor_over_dock_band`, limitada à largura da Dock. Com o cursor parado na
/// última linha fora dessa faixa, o tick de entrada mostrava a Dock e o
/// seguinte (ela aberta, fora da banda) escondia — piscando sem parar.
pub(in crate::custom_dock::dock_window) fn at_hot_corner(
    cursor: POINT,
    monitor: RECT,
    edge_px: i32,
    band_left: i32,
    band_right: i32,
) -> bool {
    at_bottom_edge(cursor, monitor, edge_px) && cursor.x >= band_left && cursor.x < band_right
}

/// Rect contém o ponto (rect vazio — `right <= left` — nunca contém).
pub(in crate::custom_dock::dock_window) fn rect_contains(rect: D2D_RECT_F, x: f32, y: f32) -> bool {
    rect.right > rect.left
        && rect.bottom > rect.top
        && x >= rect.left
        && x <= rect.right
        && y >= rect.top
        && y <= rect.bottom
}

/// Ponto sobre a parte **pintada** da Dock (pílula ou painel de prévia). Só ali
/// a layered window recebe hit-test; o resto — área reservada, folga lateral e o
/// vão entre painel e pílula — é alpha 0 e não recebe mouse.
pub(in crate::custom_dock::dock_window) fn point_over_painted_part(
    x: f32,
    y: f32,
    pill: D2D_RECT_F,
    preview: D2D_RECT_F,
) -> bool {
    rect_contains(pill, x, y) || rect_contains(preview, x, y)
}

/// O que fazer com um `WM_MOUSELEAVE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::custom_dock::dock_window) enum LeaveAction {
    /// Leave sintético (layered window movida/redimensionada) com o cursor ainda
    /// sobre a parte pintada: reassina o `TME_LEAVE` uma vez.
    Rearm,
    /// Cursor no vão transparente entre painel e pílula: engole o leave **sem**
    /// reassinar. Reassinar sobre alpha 0 devolve `WM_MOUSELEAVE` na hora (laço);
    /// a prévia fica aberta no trajeto e o tracking volta no primeiro
    /// `WM_MOUSEMOVE` sobre a parte pintada. Se o cursor sair de vez, quem fecha
    /// a prévia é o tick de visibilidade.
    SwallowGap,
    /// Cursor fora da parte visível: leave de verdade (fecha a prévia).
    Close,
}

/// Decide o `WM_MOUSELEAVE` só pela geometria. `over_painted` é o que autoriza
/// reassinar; `in_band` inclui o vão e serve para não fechar a prévia no trajeto.
pub(in crate::custom_dock::dock_window) fn leave_action(
    has_preview: bool,
    over_painted: bool,
    in_band: bool,
) -> LeaveAction {
    if !has_preview {
        return LeaveAction::Close;
    }
    if over_painted {
        LeaveAction::Rearm
    } else if in_band {
        LeaveAction::SwallowGap
    } else {
        LeaveAction::Close
    }
}

/// Ponto sobre a parte VISÍVEL da Dock, em coordenadas de janela: pílula, painel
/// de prévia (`vazio` = painel fechado) e o vão entre os dois.
///
/// A área reservada para o painel é alpha 0 e transparente ao hit-test: contá-la
/// como "dentro" transforma a guarda de `WM_MOUSELEAVE` em laço, porque o Windows
/// posta o leave imediatamente a cada `TrackMouseEvent` feito com o cursor ali.
pub(in crate::custom_dock::dock_window) fn point_in_visible_part(
    x: f32,
    y: f32,
    pill: D2D_RECT_F,
    preview: D2D_RECT_F,
) -> bool {
    if point_over_painted_part(x, y, pill, preview) {
        return true;
    }
    // Vão entre o painel e a pílula: o cursor atravessa essa faixa indo do painel
    // para o ícone, e o painel continua aberto durante o trajeto.
    preview.right > preview.left
        && preview.bottom > preview.top
        && x >= preview.left
        && x <= preview.right
        && y > preview.bottom
        && y < pill.top
}

/// Decide se a Dock deve ficar oculta pelo auto-hide neste tick.
///
/// Em tela cheia (jogo) a Dock fica **sempre** oculta e o cursor não a revela: a
/// faixa dela é o rodapé centralizado da tela, onde o mouse fica em muitos jogos.
/// Quem revela nesse caso é só `forced_visible` (tecla Windows, launcher, Iniciar),
/// avaliado antes desta conta pelo chamador. Fora de tela cheia, fechada reabre
/// pelo hot corner e aberta permanece enquanto o cursor estiver na faixa.
pub(in crate::custom_dock::dock_window) fn auto_hide_after_tick(
    fullscreen: bool,
    hidden_by_autohide: bool,
    leaves_hot_corner: bool,
    over_dock_band: bool,
) -> bool {
    if fullscreen {
        return true;
    }
    if hidden_by_autohide {
        leaves_hot_corner
    } else {
        !over_dock_band
    }
}
