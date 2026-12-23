//! Pulse over the whole window, and its controls while the pointer moves.

use egui::{Align, Align2, Color32, Layout, Rect, Sense, UiBuilder, pos2, vec2};

use crate::app::App;
use crate::app::pulse::PulseAction;
use crate::i18n::gettext;
use crate::model::Action;
use crate::pulse::SCENES;
use crate::theme::{self, Icon};

/// How long the controls stay after the pointer last moved.
const SHOWN_FOR: f64 = 2.6;
/// How long a scene's or a song's name shows by itself.
const NAMED_FOR: f64 = 3.5;

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let rect = ctx.viewport_rect();
    ui.painter().rect_filled(rect, 0.0, Color32::BLACK);
    match app.pulse_shape(&ctx, rect, 1.0) {
        Some(shape) => {
            ui.painter().add(shape);
        }
        None => {
            // Twice: the second says why it can't open.
            app.actions.push(Action::Pulse(PulseAction::Toggle));
            app.actions.push(Action::Pulse(PulseAction::Toggle));
        }
    }
    let now = app.now_playing();
    let sounding = app.visualizer_sounding(now.as_ref()) || cfg!(test);
    // With nothing to hear it idles a while, then rests.
    let resting = app.pulse.quiet_for() > 45.0;
    if sounding || !resting {
        theme::visualiser_frame(&ctx, app.visualiser_fps());
    }

    let time = ctx.input(|input| input.time);
    if ctx.input(|input| input.pointer.delta() != egui::Vec2::ZERO || input.pointer.any_down()) {
        app.pulse.controls_until = time + SHOWN_FOR;
    }
    let wanted = app.dialog.is_some() || app.show_devices || time < app.pulse.controls_until;
    let seen = ctx.animate_bool_with_time(
        egui::Id::unique("pulse-controls"),
        wanted,
        crate::motion::seconds(&ctx, 0.22),
    );
    if wanted {
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
    } else {
        ctx.set_cursor_icon(egui::CursorIcon::None);
    }
    names(app, ui, rect, time, seen);
    if seen <= 0.01 {
        clicks(app, ui, rect);
        return;
    }
    if wanted {
        super::player_bar::show(app, ui);
    }
    // Under the bar at the top, so its buttons come first.
    clicks(app, ui, ui.max_rect());
    header(app, ui, rect, seen);
}

/// A double click fills the screen.
fn clicks(app: &mut App, ui: &egui::Ui, rect: Rect) {
    if ui
        .interact(rect, ui.scope_id().with("pulse"), Sense::click())
        .double_clicked()
    {
        app.actions.push(Action::Pulse(PulseAction::Fill));
    }
}

fn header(app: &mut App, ui: &mut egui::Ui, rect: Rect, seen: f32) {
    let locale = app.locale;
    let inset = theme::titlebar_inset(ui.ctx());
    let bar = Rect::from_min_size(rect.min, vec2(rect.width(), 64.0 + inset));
    ui.painter().add(super::widgets::vertical_gradient(
        bar,
        Color32::from_black_alpha((170.0 * seen) as u8),
        Color32::TRANSPARENT,
    ));
    let row = Rect::from_min_max(
        pos2(rect.left() + 20.0, rect.top() + inset + 12.0),
        pos2(rect.right() - 20.0, rect.top() + inset + 48.0),
    );
    let mut content = ui.new_child(
        UiBuilder::new()
            .max_rect(row)
            .layout(Layout::right_to_left(Align::Center)),
    );
    let ui = &mut content;
    ui.set_opacity(seen);
    ui.spacing_mut().item_spacing.x = 8.0;
    let held = app.settings.pulse.hold;
    let white = Color32::WHITE;
    let quiet = Color32::from_gray(205);
    let accent = theme::Palette::dark().accent;
    let mut button = |ui: &mut egui::Ui, icon, on: bool, tip: &str, action| {
        let colour = if on { accent } else { quiet };
        if theme::icon_button(ui, icon, 19.0, colour, white, tip).clicked() {
            app.actions.push(Action::Pulse(action));
        }
    };
    button(
        ui,
        Icon::X,
        false,
        &gettext(locale, "Close (Esc)"),
        PulseAction::Toggle,
    );
    let filled = app.pulse.filled;
    button(
        ui,
        if filled { Icon::Shrink } else { Icon::Expand },
        false,
        &gettext(locale, "Full screen (F)"),
        PulseAction::Fill,
    );
    let colours = gettext(locale, app.settings.pulse.colours.name());
    button(
        ui,
        Icon::Palette,
        false,
        &format!("{} (C): {colours}", gettext(locale, "Colours")),
        PulseAction::Colours,
    );
    button(
        ui,
        Icon::Lock,
        held,
        &gettext(locale, "Keep this scene (H)"),
        PulseAction::Hold,
    );
    button(
        ui,
        Icon::ChevronRight,
        false,
        &gettext(locale, "Next scene (N)"),
        PulseAction::Step(1),
    );
    button(
        ui,
        Icon::ChevronLeft,
        false,
        &gettext(locale, "Previous scene (P)"),
        PulseAction::Step(-1),
    );
}

/// The scene's name and the tempo at the top, the song's at the foot, each
/// for a moment when it is new.
fn names(app: &mut App, ui: &egui::Ui, rect: Rect, time: f64, seen: f32) {
    #[derive(Clone, Default)]
    struct Shown {
        scene: Option<usize>,
        scene_at: f64,
        song: String,
        song_at: f64,
    }
    let id = egui::Id::unique("pulse-names");
    let mut shown: Shown = ui.ctx().data(|data| data.get_temp(id)).unwrap_or_default();
    let scene = app.pulse.scene();
    if shown.scene != Some(scene) {
        shown.scene = Some(scene);
        shown.scene_at = time;
    }
    let now = app.now_playing();
    let song = now.as_ref().map(|now| now.uri.clone()).unwrap_or_default();
    if shown.song != song {
        shown.song = song;
        shown.song_at = time;
    }
    let fade = |since: f64| {
        let age = time - since;
        let up = (age / 0.4).clamp(0.0, 1.0);
        let down = ((NAMED_FOR - age) / 0.8).clamp(0.0, 1.0);
        up.min(down) as f32
    };
    let scene_seen = fade(shown.scene_at).max(seen);
    let song_seen = fade(shown.song_at) * (1.0 - seen);
    ui.ctx().data_mut(|data| data.insert_temp(id, shown));

    let words = |at, align, text: String, font: egui::FontId, light: f32| {
        // A soft shadow, as anything may be behind it.
        for offset in [vec2(0.0, 1.0), vec2(1.0, 2.0)] {
            ui.painter().text(
                at + offset,
                align,
                &text,
                font.clone(),
                Color32::from_black_alpha((120.0 * light) as u8),
            );
        }
        ui.painter()
            .text(at, align, text, font, Color32::WHITE.gamma_multiply(light))
    };
    if scene_seen > 0.01 {
        let top = rect.top() + theme::titlebar_inset(ui.ctx()) + 14.0;
        let name = gettext(app.locale, SCENES[scene].name).into_owned();
        let at = pos2(rect.left() + 24.0, top);
        let drawn = words(at, Align2::LEFT_TOP, name, theme::semibold(20.0), scene_seen);
        let moment = app.pulse.moment;
        if moment.sure > 0.25 {
            // A dot that beats with it says better than words that it does.
            let dot = drawn.left_bottom() + vec2(6.0, 12.0);
            let beat = 1.0 - moment.beat.fract() as f32;
            ui.painter().circle_filled(
                dot,
                2.5 + 2.5 * beat * beat,
                theme::Palette::dark().accent.gamma_multiply(scene_seen),
            );
            words(
                dot + vec2(12.0, 0.0),
                Align2::LEFT_CENTER,
                format!("{:.0} BPM", moment.bpm),
                theme::medium(12.5),
                scene_seen * 0.8,
            );
        }
    }
    if song_seen > 0.01
        && let Some(now) = now
    {
        let at = pos2(rect.left() + 32.0, rect.bottom() - 34.0);
        let below = words(
            at,
            Align2::LEFT_BOTTOM,
            now.subtitle,
            theme::medium(16.0),
            song_seen * 0.85,
        );
        words(
            below.left_top() - vec2(0.0, 4.0),
            Align2::LEFT_BOTTOM,
            now.title,
            theme::bold(30.0),
            song_seen,
        );
    }
}
