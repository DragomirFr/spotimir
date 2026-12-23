//! The ready-made themes, each shown as a small window in its colours.

use egui::{Align2, CornerRadius, Rect, Sense, Stroke, StrokeKind, pos2, vec2};

use crate::app::App;
use crate::i18n::gettext;
use crate::looks::Corners;
use crate::model::Action;
use crate::ready_themes::READY;
use crate::theme::{self, Palette};

const COLUMNS: usize = 4;
const GAP: f32 = 12.0;
pub(super) const WIDTH: f32 = 680.0;

pub(super) fn body(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let locale = app.locale;
    theme::text(
        ui,
        gettext(locale, "Ready-made themes"),
        theme::bold(20.0),
        palette.text,
    );
    ui.add_space(4.0);
    theme::text(
        ui,
        gettext(
            locale,
            "Click one to wear it. Change any of them with Edit theme.",
        ),
        theme::regular(13.0),
        palette.secondary,
    );
    ui.add_space(14.0);
    let height = (ui.ctx().content_rect().height() - 260.0).clamp(200.0, 560.0);
    egui::ScrollArea::vertical()
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            let width = (ui.available_width() - 10.0 - GAP * (COLUMNS - 1) as f32) / COLUMNS as f32;
            ui.spacing_mut().item_spacing = vec2(GAP, GAP);
            for (row, themes) in READY.chunks(COLUMNS).enumerate() {
                ui.horizontal(|ui| {
                    for (column, ready) in themes.iter().enumerate() {
                        let index = row * COLUMNS + column;
                        let worn = app.settings.custom_theme.as_deref() == Some(&*ready.file());
                        // One changed since then shows as it is now.
                        let look = app
                            .custom_themes
                            .find(&ready.file())
                            .map_or_else(|| ready.palette(), |theme| theme.palette);
                        if card(ui, &palette, &look, ready.corners, ready.name, ready.about, worn, width)
                        {
                            app.actions.push(Action::WearReadyTheme(index));
                        }
                    }
                });
            }
        });
}

#[allow(clippy::too_many_arguments)]
fn card(
    ui: &mut egui::Ui,
    palette: &Palette,
    look: &Palette,
    corners: Corners,
    name: &str,
    about: &str,
    worn: bool,
    width: f32,
) -> bool {
    let picture = width * 0.62;
    let (rect, response) = ui.allocate_exact_size(vec2(width, picture + 24.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, worn, name));
    let response = response.on_hover_text(about);
    if ui.is_rect_visible(rect) {
        let shown = Rect::from_min_size(rect.min, vec2(width, picture));
        let round = |full: f32| CornerRadius::same((full * corners.percent() as f32 / 100.0) as u8);
        let painter = ui.painter();
        painter.rect_filled(shown, 8, look.window);
        // The sidebar, two cards with a line of text each, and the bar.
        let side = Rect::from_min_max(shown.min, pos2(shown.left() + width * 0.26, shown.bottom()));
        painter.rect_filled(
            side,
            CornerRadius {
                nw: 8,
                sw: 8,
                ..Default::default()
            },
            look.panel,
        );
        for line in 0..4 {
            let top = side.top() + 12.0 + line as f32 * 11.0;
            painter.rect_filled(
                Rect::from_min_size(
                    pos2(side.left() + 8.0, top),
                    vec2(side.width() * (0.62 - 0.1 * (line % 2) as f32), 4.0),
                ),
                2,
                if line == 0 { look.text } else { look.dim },
            );
        }
        let bar = Rect::from_min_max(pos2(shown.left(), shown.bottom() - 18.0), shown.max);
        let cards = (width * 0.74 - 30.0) / 2.0;
        for index in 0..2 {
            let left = side.right() + 10.0 + index as f32 * (cards + 10.0);
            let card = Rect::from_min_max(
                pos2(left, shown.top() + 12.0),
                pos2(left + cards, bar.top() - 9.0),
            );
            painter.rect_filled(card, round(6.0), look.surface);
            let foot = card.bottom() - 9.0;
            for (at, share, colour) in [(foot - 7.0, 0.7, look.text), (foot, 0.45, look.secondary)]
            {
                painter.rect_filled(
                    Rect::from_min_size(
                        pos2(card.left() + 6.0, at),
                        vec2((cards - 12.0) * share, 3.5),
                    ),
                    2,
                    colour,
                );
            }
        }
        painter.rect_filled(
            bar,
            CornerRadius {
                sw: 8,
                se: 8,
                ..Default::default()
            },
            look.panel,
        );
        painter.circle_filled(bar.center(), 5.0, look.accent);
        let track = Rect::from_center_size(
            pos2(bar.right() - width * 0.17, bar.center().y),
            vec2(width * 0.2, 3.0),
        );
        painter.rect_filled(track, 2, look.surface_active);
        painter.rect_filled(
            Rect::from_min_size(track.min, vec2(track.width() * 0.6, 3.0)),
            2,
            look.accent,
        );
        let (edge, colour) = if worn {
            (2.0, palette.accent)
        } else if response.hovered() || response.has_focus() {
            (2.0, palette.secondary)
        } else {
            (1.0, palette.outline)
        };
        painter.rect_stroke(shown, 8, Stroke::new(edge, colour), StrokeKind::Outside);
        painter.text(
            pos2(rect.left() + 2.0, rect.bottom()),
            Align2::LEFT_BOTTOM,
            name,
            theme::medium(13.0),
            if worn { palette.accent } else { palette.text },
        );
    }
    response.clicked()
}
