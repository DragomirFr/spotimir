//! What shows behind the whole window: the cover, the listener's picture or
//! the visualizer.

use egui::Color32;

use super::lyrics;
use crate::app::App;
use crate::looks::Behind;
use crate::theme;

/// How much of a see-through panel's own colour stays.
const GLASS: f32 = 0.58;

/// The colour of a panel that is `solid` with nothing behind it.
pub(super) fn pane(app: &App, solid: Color32) -> Color32 {
    if app.backdrop && app.settings.looks.glass {
        solid.gamma_multiply(GLASS)
    } else {
        solid
    }
}

/// The colour of the pages.
pub(super) fn page(app: &App) -> Color32 {
    if app.backdrop {
        Color32::TRANSPARENT
    } else {
        app.palette.window
    }
}

/// Paints it, and notes whether anything shows.
pub(super) fn paint(app: &mut App, ui: &egui::Ui) {
    let rect = ui.max_rect();
    let behind = app.settings.looks.behind;
    let shows = 1.0 - f32::from(app.settings.looks.dim) / 100.0;
    if behind != Behind::Picture {
        app.wallpaper.forget();
    }
    let window = app.palette.window;
    let painter = ui.painter().with_clip_rect(rect);
    app.backdrop = match behind {
        Behind::Nothing => false,
        Behind::Cover => {
            painter.rect_filled(rect, 0.0, window);
            lyrics::page_backdrop(app, ui, rect, shows);
            true
        }
        Behind::Picture => {
            let folder = app.backgrounds_folder();
            let blur = app.settings.looks.blur;
            let texture = app.settings.looks.picture.clone().and_then(|file| {
                let texture = app.wallpaper.texture(ui.ctx(), &folder, &file, blur)?;
                Some((texture.id(), texture.resolution_vec2()))
            });
            if let Some((texture, size)) = texture {
                painter.rect_filled(rect, 0.0, window);
                painter.image(
                    texture,
                    rect,
                    lyrics::cover_uv(rect.size(), size),
                    faded(shows),
                );
            }
            texture.is_some()
        }
        Behind::Pulse => match app.pulse_backdrop(ui.ctx(), rect) {
            Some(shape) => {
                painter.rect_filled(rect, 0.0, Color32::BLACK);
                painter.add(shape);
                painter.rect_filled(rect, 0.0, window.gamma_multiply(1.0 - shows));
                if app.now_playing().is_some_and(|now| now.playing) {
                    theme::visualiser_frame(ui.ctx(), app.visualiser_fps());
                }
                true
            }
            None => false,
        },
    };
}

fn faded(shows: f32) -> Color32 {
    Color32::from_white_alpha((255.0 * shows).round() as u8)
}
