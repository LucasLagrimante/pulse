//! Ícones vetoriais Direct2D para os marcadores da Barra Superior (Windows).
//!
//! Seguem a geometria e o peso visual dos ícones Lucide usados na Barra Superior
//! do Linux (`ShellTopBar.tsx`), mantendo a mesma identidade visual nos dois SOs.

use windows::Win32::Graphics::Direct2D::{
    Common::{D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D_RECT_F},
    ID2D1DCRenderTarget, ID2D1Factory, ID2D1SolidColorBrush, ID2D1StrokeStyle,
    D2D1_CAP_STYLE_ROUND, D2D1_ELLIPSE, D2D1_LINE_JOIN_ROUND, D2D1_QUADRATIC_BEZIER_SEGMENT,
    D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES,
};
use windows_numerics::Vector2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VectorIcon {
    Cpu,
    Ram,
    Gpu,
    Network,
    Quotas,
    Media,
}

/// Cria o estilo de traço arredondado compatível com o padrão Lucide
/// (`stroke-linecap="round"`, `stroke-linejoin="round"`).
pub fn create_round_stroke_style(factory: &ID2D1Factory) -> Option<ID2D1StrokeStyle> {
    let props = D2D1_STROKE_STYLE_PROPERTIES {
        startCap: D2D1_CAP_STYLE_ROUND,
        endCap: D2D1_CAP_STYLE_ROUND,
        lineJoin: D2D1_LINE_JOIN_ROUND,
        ..Default::default()
    };
    unsafe { factory.CreateStrokeStyle(&props, None).ok() }
}

/// Desenha um ícone vetorial dentro de `rect` (caixa quadrada) usando a
/// grade 24×24 do Lucide e herdando a cor do `brush` (normal ou alerta).
pub fn draw_vector_icon(
    rt: &ID2D1DCRenderTarget,
    factory: &ID2D1Factory,
    stroke_style: Option<&ID2D1StrokeStyle>,
    icon: VectorIcon,
    rect: D2D_RECT_F,
    brush: &ID2D1SolidColorBrush,
) {
    let x = rect.left;
    let y = rect.top;
    let size = (rect.right - rect.left).min(rect.bottom - rect.top);
    let u = size / 24.0;
    let sw = (1.9 * u).max(1.1);
    let pt = |gx: f32, gy: f32| Vector2 {
        X: x + gx * u,
        Y: y + gy * u,
    };
    unsafe {
        let line = |x1: f32, y1: f32, x2: f32, y2: f32| {
            rt.DrawLine(pt(x1, y1), pt(x2, y2), brush, sw, stroke_style);
        };
        let rrect = |l: f32, t: f32, r: f32, b: f32, rad: f32| {
            let rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: x + l * u,
                    top: y + t * u,
                    right: x + r * u,
                    bottom: y + b * u,
                },
                radiusX: rad * u,
                radiusY: rad * u,
            };
            rt.DrawRoundedRectangle(&rr, brush, sw, stroke_style);
        };

        match icon {
            VectorIcon::Cpu => {
                // Corpo do processador e núcleo interno
                rrect(4.5, 4.5, 19.5, 19.5, 2.0);
                rrect(9.0, 9.0, 15.0, 15.0, 1.0);
                // Pinos superior, inferior, esquerdo e direito
                line(9.0, 2.0, 9.0, 4.5);
                line(15.0, 2.0, 15.0, 4.5);
                line(9.0, 19.5, 9.0, 22.0);
                line(15.0, 19.5, 15.0, 22.0);
                line(2.0, 9.0, 4.5, 9.0);
                line(2.0, 15.0, 4.5, 15.0);
                line(19.5, 9.0, 22.0, 9.0);
                line(19.5, 15.0, 22.0, 15.0);
            }
            VectorIcon::Ram => {
                // Pente de memória + módulos internos + contatos inferiores
                rrect(2.0, 6.0, 22.0, 16.0, 2.0);
                rrect(6.0, 9.5, 10.0, 12.5, 0.5);
                rrect(14.0, 9.5, 18.0, 12.5, 0.5);
                line(6.0, 16.0, 6.0, 19.5);
                line(10.0, 16.0, 10.0, 19.5);
                line(14.0, 16.0, 14.0, 19.5);
                line(18.0, 16.0, 18.0, 19.5);
            }
            VectorIcon::Gpu => {
                // Bracket lateral + placa + 2 ventoinhas + conector PCIe
                line(2.0, 4.0, 2.0, 20.0);
                rrect(2.0, 6.0, 22.0, 17.0, 2.0);
                let left_fan = D2D1_ELLIPSE {
                    point: pt(8.5, 11.5),
                    radiusX: 2.6 * u,
                    radiusY: 2.6 * u,
                };
                let right_fan = D2D1_ELLIPSE {
                    point: pt(16.0, 11.5),
                    radiusX: 2.6 * u,
                    radiusY: 2.6 * u,
                };
                rt.DrawEllipse(&left_fan, brush, sw, stroke_style);
                rt.DrawEllipse(&right_fan, brush, sw, stroke_style);
                line(6.0, 17.0, 6.0, 19.5);
                line(10.0, 17.0, 10.0, 19.5);
                line(14.0, 17.0, 14.0, 19.5);
            }
            VectorIcon::Network => {
                // Seta para baixo à esquerda (download)
                line(7.0, 4.0, 7.0, 20.0);
                line(3.5, 16.5, 7.0, 20.0);
                line(10.5, 16.5, 7.0, 20.0);
                // Seta para cima à direita (upload)
                line(17.0, 20.0, 17.0, 4.0);
                line(13.5, 7.5, 17.0, 4.0);
                line(20.5, 7.5, 17.0, 4.0);
            }
            VectorIcon::Quotas => {
                // Estrela de 4 pontas estilo Lucide Sparkles
                if let Ok(geom) = factory.CreatePathGeometry() {
                    if let Ok(sink) = geom.Open() {
                        sink.BeginFigure(pt(10.0, 3.0), D2D1_FIGURE_BEGIN_HOLLOW);
                        sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                            point1: pt(10.6, 11.9),
                            point2: pt(18.5, 12.5),
                        });
                        sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                            point1: pt(10.6, 13.1),
                            point2: pt(10.0, 21.5),
                        });
                        sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                            point1: pt(9.4, 13.1),
                            point2: pt(1.5, 12.5),
                        });
                        sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                            point1: pt(9.4, 11.9),
                            point2: pt(10.0, 3.0),
                        });
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        if sink.Close().is_ok() {
                            rt.DrawGeometry(&geom, brush, sw, stroke_style);
                        }
                    }
                }
                // Estrelinha auxiliar superior direita
                line(19.0, 3.5, 19.0, 8.5);
                line(16.5, 6.0, 21.5, 6.0);
                // Brilho inferior direito
                line(19.0, 17.5, 19.0, 20.5);
                line(17.5, 19.0, 20.5, 19.0);
            }
            VectorIcon::Media => {
                // Nota musical dupla estilo Lucide Music
                line(9.0, 18.0, 9.0, 5.0);
                line(9.0, 5.0, 21.0, 3.0);
                line(21.0, 3.0, 21.0, 16.0);
                let left_head = D2D1_ELLIPSE {
                    point: pt(6.5, 18.0),
                    radiusX: 2.5 * u,
                    radiusY: 2.5 * u,
                };
                let right_head = D2D1_ELLIPSE {
                    point: pt(18.5, 16.0),
                    radiusX: 2.5 * u,
                    radiusY: 2.5 * u,
                };
                rt.DrawEllipse(&left_head, brush, sw, stroke_style);
                rt.DrawEllipse(&right_head, brush, sw, stroke_style);
            }
        }
    }
}
