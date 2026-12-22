//! The sung line in a see-through window that floats over every other app.

use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, ViewportCommand, ViewportId, pos2, vec2};

use crate::app::App;
use crate::i18n::gettext;
use crate::model::Loadable;
use crate::theme::{self, Icon};

const SIZE: egui::Vec2 = vec2(820.0, 104.0);
/// The gap a new window leaves at the foot of the screen, for the taskbar.
const FOOT: f32 = 90.0;
/// Shown while the music plays on without words.
const BREAK: &str = "♪";

/// What the window says: the sung line, the one after it, and how long
/// until the next change.
#[derive(Debug, PartialEq, Eq)]
struct Words {
    line: String,
    next: String,
    change_in_ms: Option<u32>,
}

fn words(lyrics: Option<&crate::lyrics::Lyrics>, position_ms: u32, song: &str) -> Words {
    let Some(lyrics) = lyrics.filter(|lyrics| lyrics.synced && !lyrics.lines.is_empty()) else {
        // Nothing to follow: the song's name.
        return Words {
            line: song.to_owned(),
            next: String::new(),
            change_in_ms: None,
        };
    };
    let active = lyrics.active_line(position_ms);
    let following = active.map_or(0, |line| line + 1);
    let text = |index: usize| {
        lyrics
            .lines
            .get(index)
            .map(|line| line.text.trim())
            .unwrap_or_default()
            .to_owned()
    };
    let line = match active {
        Some(index) => Some(text(index))
            .filter(|line| !line.is_empty())
            .unwrap_or_else(|| BREAK.to_owned()),
        None => song.to_owned(),
    };
    Words {
        line,
        next: text(following),
        change_in_ms: lyrics
            .lines
            .get(following)
            .and_then(|line| line.at_ms)
            .map(|at| at.saturating_sub(position_ms)),
    }
}

/// Shows the window while the setting is on and a song is there to follow.
pub fn show(app: &mut App, ctx: &egui::Context) {
    if !app.settings.desktop_lyrics {
        app.desktop_lyrics_opened = None;
        return;
    }
    let Some(now) = app.now_playing().filter(|now| !now.is_episode) else {
        app.desktop_lyrics_opened = None;
        return;
    };
    let artists = now
        .artists
        .iter()
        .map(|artist| artist.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let song = if artists.is_empty() {
        now.title.clone()
    } else {
        format!("{} · {artists}", now.title)
    };
    // The lyrics held may still be the last song's.
    let lyrics = match &app.lyrics {
        Loadable::Loaded(Some(lyrics)) if app.lyrics_are_for(&now.uri) => Some(lyrics),
        _ => None,
    };
    let words = words(lyrics, app.lyrics_position(&now), &song);
    if now.playing
        && let Some(wait) = words.change_in_ms
    {
        ctx.request_repaint_after(std::time::Duration::from_millis(u64::from(wait) + 5));
    }

    // The place it opened at stays in the builder: naming a new one while it
    // is dragged would pull it back under the pointer.
    let opened = *app.desktop_lyrics_opened.get_or_insert_with(|| {
        app.settings.desktop_lyrics_position.unwrap_or_else(|| {
            let screen = ctx
                .input(|input| input.viewport().monitor_size)
                .unwrap_or(vec2(1280.0, 720.0));
            [
                ((screen.x - SIZE.x) / 2.0).max(0.0),
                (screen.y - SIZE.y - FOOT).max(0.0),
            ]
        })
    });
    let locked = app.settings.desktop_lyrics_locked;
    let builder = egui::ViewportBuilder::default()
        .with_title(gettext(app.locale, "Desktop lyrics").into_owned())
        .with_decorations(false)
        .with_transparent(true)
        .with_has_shadow(false)
        .with_resizable(false)
        .with_taskbar(false)
        .with_active(false)
        .with_always_on_top()
        .with_mouse_passthrough(locked)
        .with_inner_size(SIZE)
        .with_position(opened);
    let accent = app.palette.accent;
    let close_label = gettext(app.locale, "Close");
    let mut close = false;
    let mut moved = None;
    ctx.show_viewport_immediate(
        ViewportId::from_hash_of("desktop-lyrics"),
        builder,
        |ui, _class| {
            let child = ui.ctx().clone();
            let (outer, closing) = child.input(|input| {
                let viewport = input.viewport();
                (viewport.outer_rect, viewport.close_requested())
            });
            close |= closing;
            moved = outer.map(|rect| [rect.min.x, rect.min.y]);
            let rect = ui.max_rect();
            if !locked {
                let drag = ui.interact(
                    rect,
                    egui::Id::unique("desktop-lyrics-drag"),
                    Sense::click_and_drag(),
                );
                if drag.drag_started() {
                    child.send_viewport_cmd(ViewportCommand::StartDrag);
                }
                // A plate and a close button while the pointer is over it,
                // so it is plain where to take hold.
                if ui.rect_contains_pointer(rect) {
                    ui.painter()
                        .rect_filled(rect, 14.0, Color32::from_black_alpha(150));
                    let button = Rect::from_min_size(
                        pos2(rect.right() - 34.0, rect.top() + 6.0),
                        vec2(28.0, 28.0),
                    );
                    let mut corner = ui.new_child(egui::UiBuilder::new().max_rect(button));
                    close |= theme::icon_button(
                        &mut corner,
                        Icon::X,
                        16.0,
                        Color32::from_gray(190),
                        Color32::WHITE,
                        &close_label,
                    )
                    .clicked();
                }
            }
            let width = rect.width() - 80.0;
            outlined(
                ui,
                pos2(rect.center().x, rect.top() + 40.0),
                &words.line,
                theme::bold(30.0),
                width,
                super::blend(accent, Color32::WHITE, 0.25),
            );
            outlined(
                ui,
                pos2(rect.center().x, rect.top() + 80.0),
                &words.next,
                theme::medium(17.0),
                width,
                Color32::from_gray(225),
            );
        },
    );
    if close {
        app.settings.desktop_lyrics = false;
        app.desktop_lyrics_opened = None;
        app.mark_settings_dirty();
    } else if let Some(place) = moved
        && place != opened
        && app.settings.desktop_lyrics_position != Some(place)
    {
        app.settings.desktop_lyrics_position = Some(place);
        app.mark_settings_dirty();
    }
}

/// One line centred on `center`, shrunk to fit `width`, with a dark edge so
/// it reads over any window behind it.
fn outlined(
    ui: &egui::Ui,
    center: Pos2,
    text: &str,
    mut font: FontId,
    width: f32,
    colour: Color32,
) {
    if text.is_empty() {
        return;
    }
    let painter = ui.painter();
    let natural = painter
        .layout_no_wrap(text.to_owned(), font.clone(), colour)
        .size()
        .x;
    if natural > width {
        // Whole sizes, so long songs don't fill the font atlas.
        font.size = (font.size * width / natural).floor().max(11.0);
    }
    for (x, y) in [
        (-1.5, 0.0),
        (1.5, 0.0),
        (0.0, -1.5),
        (0.0, 1.5),
        (-1.0, -1.0),
        (1.0, 1.0),
        (-1.0, 1.0),
        (1.0, -1.0),
    ] {
        painter.text(
            center + vec2(x, y),
            Align2::CENTER_CENTER,
            text,
            font.clone(),
            Color32::from_black_alpha(170),
        );
    }
    painter.text(center, Align2::CENTER_CENTER, text, font, colour);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::{Line, Lyrics};

    #[test]
    fn it_follows_the_song_line_by_line() {
        let line = |at, text: &str| Line {
            at_ms: Some(at),
            text: text.to_owned(),
        };
        let mut lyrics = Lyrics {
            lines: vec![line(1000, "One"), line(3000, ""), line(5000, "Two")],
            synced: true,
            instrumental: false,
        };
        let at = |lyrics: &Lyrics, position| {
            let words = words(Some(lyrics), position, "Song");
            (words.line, words.next, words.change_in_ms)
        };
        assert_eq!(at(&lyrics, 0), ("Song".into(), "One".into(), Some(1000)));
        assert_eq!(at(&lyrics, 1500), ("One".into(), "".into(), Some(1500)));
        // A break in the singing.
        assert_eq!(at(&lyrics, 3000), (BREAK.into(), "Two".into(), Some(2000)));
        assert_eq!(at(&lyrics, 9000), ("Two".into(), "".into(), None));
        // Words without timing can't be followed.
        lyrics.synced = false;
        assert_eq!(at(&lyrics, 1500), ("Song".into(), "".into(), None));
    }
}
