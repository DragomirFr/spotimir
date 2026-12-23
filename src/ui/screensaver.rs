//! The screensaver: the playing cover, a clock and the visualizer, full
//! screen until somebody touches the computer.

use std::time::{Duration, Instant};

use egui::{Align, Align2, Color32, Rect, ViewportId, pos2, vec2};

use crate::app::App;
use crate::i18n::gettext;
use crate::theme;

/// How long after it starts a touch still belongs to the click that
/// started it.
const GRACE: Duration = Duration::from_millis(1200);

/// Whether somebody touched the computer since the screensaver began.
fn touched(running: Duration, idle: Duration) -> bool {
    running > GRACE && idle < running - GRACE
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    let Some(started) = app.screensaver else {
        return;
    };
    let running = started.elapsed();
    if crate::idle::time().is_none_or(|idle| touched(running, idle)) {
        app.screensaver = None;
        return;
    }
    // It opens on the display Spotimir is on and fills it from the next
    // frame: a place given with full screen would move the filled window.
    let id = egui::Id::unique("screensaver-place");
    let opened: Option<(Instant, Option<egui::Pos2>)> = ctx.data(|data| data.get_temp(id));
    let (place, placed) = match opened {
        Some((of, place)) if of == started => (place, true),
        _ => {
            let place = ctx.input(|input| input.viewport().outer_rect.map(|rect| rect.center()));
            ctx.data_mut(|data| data.insert_temp(id, (started, place)));
            (place, false)
        }
    };
    let mut builder = egui::ViewportBuilder::default()
        .with_title(gettext(app.locale, "Screensaver").into_owned())
        .with_decorations(false)
        .with_taskbar(false)
        .with_always_on_top()
        .with_fullscreen(placed);
    if let Some(place) = place {
        builder = builder.with_position(place);
    }
    let mut close = false;
    ctx.show_viewport_immediate(
        ViewportId::from_hash_of("screensaver"),
        builder,
        |ui, _class| {
            close = ui.input(|input| input.viewport().close_requested());
            ui.ctx().set_cursor_icon(egui::CursorIcon::None);
            view(app, ui, running.as_secs_f32());
        },
    );
    if close {
        app.screensaver = None;
    }
    let moving = app.now_playing().is_some_and(|now| now.playing);
    if moving && app.settings.pulse.screensaver {
        theme::visualiser_frame(ctx, app.visualiser_fps());
    }
    ctx.request_repaint_after(Duration::from_millis(if moving { 33 } else { 100 }));
}

fn view(app: &mut App, ui: &mut egui::Ui, seconds: f32) {
    let rect = ui.max_rect();
    ui.painter().rect_filled(rect, 0.0, Color32::BLACK);
    let now = app.now_playing();
    let pulse = (app.settings.pulse.screensaver && app.visualizers_available())
        .then(|| app.pulse_shape(ui.ctx(), rect, 0.85))
        .flatten();
    let dim = if pulse.is_some() { 50 } else { 110 };
    let own_picture = pulse.is_some();
    match pulse {
        Some(shape) => {
            ui.painter().add(shape);
        }
        None => super::lyrics::background(app, ui, rect),
    }
    ui.painter()
        .rect_filled(rect, 0.0, Color32::from_black_alpha(dim));
    let foot = Rect::from_min_max(
        pos2(rect.left(), rect.bottom() - rect.height() * 0.24),
        rect.max,
    );
    if !own_picture {
        super::player_bar::screensaver_visualizer(app, ui, foot, now.as_ref());
    }

    // Everything drifts slowly, so nothing burns into the screen.
    let drift = vec2((seconds / 23.0).sin() * 28.0, (seconds / 31.0).cos() * 16.0);
    let middle = pos2(rect.center().x, rect.top() + rect.height() * 0.42) + drift;
    let side = (rect.height() * 0.42).min(rect.width() * 0.32);
    let clock_size = (side * 0.42).clamp(48.0, 190.0);
    let time = jiff::Zoned::now();
    let looks = &app.settings.looks;
    let shows_clock = looks.clock || now.is_none();
    let format = if looks.clock_twelve { "%-I:%M" } else { "%H:%M" };
    let clock = time.strftime(format).to_string();
    let date = if app.locale.tag().starts_with("en") {
        time.strftime("%A, %-d %B").to_string()
    } else {
        time.strftime("%Y-%m-%d").to_string()
    };
    let (place, align) = if now.is_some() {
        let gap = side * 0.22;
        let beside = if shows_clock { gap + clock_size * 2.6 } else { 0.0 };
        let left = middle.x - (side + beside) / 2.0;
        let column = Rect::from_min_size(
            pos2(left, middle.y - (side + 90.0) / 2.0),
            vec2(side, side + 90.0),
        );
        super::lyrics::big_cover(app, ui, column, Align::Min);
        (
            pos2(column.right() + gap, column.top() + side / 2.0),
            Align2::LEFT_CENTER,
        )
    } else {
        (middle, Align2::CENTER_CENTER)
    };
    if !shows_clock {
        return;
    }
    let drawn = ui.painter().text(
        place,
        align,
        clock,
        theme::bold(clock_size.round()),
        Color32::WHITE,
    );
    let below = match align {
        Align2::LEFT_CENTER => (drawn.left_bottom() + vec2(6.0, 0.0), Align2::LEFT_TOP),
        _ => (drawn.center_bottom(), Align2::CENTER_TOP),
    };
    ui.painter().text(
        below.0,
        below.1,
        date,
        theme::medium((clock_size * 0.19).round().max(16.0)),
        Color32::from_gray(210),
    );
}

impl App {
    /// Starts the screensaver once nobody has touched the computer for the
    /// chosen time, while music plays in the window in front. With another
    /// app in front it stays away: that may be a film.
    pub fn watch_idle(&mut self, ctx: &egui::Context) {
        let limit = Duration::from_secs(u64::from(self.settings.screensaver_minutes) * 60);
        if limit.is_zero()
            || self.screensaver.is_some()
            || !self.now_playing().is_some_and(|now| now.playing)
            || !ctx.input(|input| {
                let window = input.viewport();
                window.focused.unwrap_or(false) && !window.minimized.unwrap_or(false)
            })
        {
            return;
        }
        let Some(idle) = crate::idle::time() else {
            return;
        };
        if idle >= limit {
            self.screensaver = Some(Instant::now());
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after((limit - idle).max(Duration::from_millis(500)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_later_touch_ends_it() {
        let ms = Duration::from_millis;
        // The click that started it.
        assert!(!touched(ms(500), ms(500)));
        assert!(!touched(ms(5_000), ms(5_000)));
        // Away for minutes before it began.
        assert!(!touched(ms(2_000), ms(300_000)));
        assert!(touched(ms(5_000), ms(20)));
    }
}
