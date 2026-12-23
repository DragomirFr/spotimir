//! Settings for how the app looks beyond its colours, and for Pulse.

use super::*;
use crate::app::looks::LooksAction;
use crate::app::pulse::PulseAction;
use crate::looks::{Behind, Corners, DIM, GREETING_CHARS, Greeting};
use crate::pulse::Colours;

/// The sections the search matches; whether any was shown.
pub(super) fn show(app: &mut App, ui: &mut egui::Ui, needle: &str, changed: &mut bool) -> bool {
    let shown = make_it_yours(app, ui, needle, changed);
    pulse(app, ui, needle, changed) || shown
}

/// One of a few choices from a list; whether it changed.
fn pick<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    locale: crate::i18n::Locale,
    id: &str,
    value: &mut T,
    choices: &[(T, &'static str)],
) -> bool {
    let current = choices.iter().find(|(choice, _)| choice == value);
    let shown = current.map_or("", |(_, name)| name);
    let mut changed = false;
    egui::ComboBox::from_id_salt(id)
        .selected_text(gettext(locale, shown))
        .width(200.0)
        .show_ui(ui, |ui| {
            for (choice, name) in choices {
                changed |= ui
                    .selectable_value(value, *choice, gettext(locale, name).as_ref())
                    .changed();
            }
        });
    changed
}

fn percent(
    ui: &mut egui::Ui,
    palette: &Palette,
    value: &mut u8,
    range: std::ops::RangeInclusive<u8>,
) -> bool {
    let before = *value;
    setting_slider(
        ui,
        palette,
        value,
        range,
        |slider| slider,
        |value| value.suffix(" %"),
    );
    *value != before
}

fn make_it_yours(app: &mut App, ui: &mut egui::Ui, needle: &str, changed: &mut bool) -> bool {
    let palette = app.palette;
    let locale = app.locale;
    let title = gettext(locale, "Make it yours");
    let looks = &app.settings.looks;
    let behind = looks.behind;
    let rows = [
        RowText::new(
            gettext(locale, "Ready-made themes"),
            gettext(
                locale,
                "Thirty to choose from, light and dark, each with its own feel.",
            ),
        ),
        RowText::new(
            gettext(locale, "Corners"),
            gettext(locale, "How round covers, cards and buttons are."),
        ),
        RowText::new(
            gettext(locale, "Background"),
            gettext(
                locale,
                "What shows behind the app: the playing song's cover, a picture of yours, or the visualizer.",
            ),
        ),
        RowText::new(
            gettext(locale, "Your picture"),
            gettext(locale, "Spotimir keeps its own copy, on this computer only."),
        )
        .when(behind == Behind::Picture),
        RowText::new(
            gettext(locale, "Softness"),
            gettext(locale, "Blurs your picture."),
        )
        .when(behind == Behind::Picture),
        RowText::new(
            gettext(locale, "Fade"),
            gettext(
                locale,
                "Higher keeps words easier to read, lower shows more of the background.",
            ),
        )
        .when(behind != Behind::Nothing),
        RowText::new(
            gettext(locale, "Glass panels"),
            gettext(
                locale,
                "Let the background through the sidebar, side panels and player bar.",
            ),
        )
        .when(behind != Behind::Nothing),
        RowText::new(
            gettext(locale, "Player bar buttons"),
            gettext(
                locale,
                "Click one to put it away or bring it back. Their keyboard shortcuts keep working.",
            ),
        ),
        RowText::new(
            gettext(locale, "Home greeting"),
            gettext(locale, "What Home says at the top."),
        ),
        RowText::new(gettext(locale, "Your greeting"), "").when(looks.greeting == Greeting::Own),
        RowText::new(
            gettext(locale, "Screensaver clock"),
            gettext(locale, "Whether it shows, and how it counts."),
        ),
    ];
    if !section_matches(needle, &title, &rows) {
        return false;
    }
    section(ui, &palette, &title, |ui| {
        filtered_row(ui, &palette, needle, &title, &rows[0], |ui| {
            let label = gettext(locale, "Open the gallery");
            if theme::soft_button(ui, &palette, Some(Icon::Palette), &label, false).clicked() {
                app.actions
                    .push(Action::ShowDialog(crate::model::Dialog::ThemeGallery));
            }
        });
        filtered_row(ui, &palette, needle, &title, &rows[1], |ui| {
            let corners = &mut app.settings.looks.corners;
            *changed |= pick(ui, locale, "corners", corners, &Corners::ALL);
        });
        filtered_row(ui, &palette, needle, &title, &rows[2], |ui| {
            let behind = &mut app.settings.looks.behind;
            if pick(ui, locale, "behind", behind, &Behind::ALL) {
                *changed = true;
                if *behind == Behind::Picture && app.settings.looks.picture.is_none() {
                    app.actions.push(Action::Looks(LooksAction::ChoosePicture));
                }
            }
        });
        filtered_row(ui, &palette, needle, &title, &rows[3], |ui| {
            let label = gettext(locale, "Choose a picture");
            if theme::soft_button(ui, &palette, Some(Icon::Pencil), &label, false).clicked() {
                app.actions.push(Action::Looks(LooksAction::ChoosePicture));
            }
        });
        filtered_row(ui, &palette, needle, &title, &rows[4], |ui| {
            *changed |= percent(ui, &palette, &mut app.settings.looks.blur, 0..=100);
        });
        filtered_row(ui, &palette, needle, &title, &rows[5], |ui| {
            *changed |= percent(ui, &palette, &mut app.settings.looks.dim, DIM);
        });
        filtered_row(ui, &palette, needle, &title, &rows[6], |ui| {
            let glass = &mut app.settings.looks.glass;
            *changed |= widgets::switch(ui, &palette, &rows[6].title, glass).changed();
        });
        filtered_row_sized(ui, &palette, needle, &title, &rows[7], BUTTONS_WIDTH, |ui| {
            let buttons = &mut app.settings.looks.buttons;
            let mut all = [
                (Icon::Users, "Listening activity", &mut buttons.friends),
                (Icon::BoomBox, "Jam", &mut buttons.jam),
                (Icon::Mic, "Lyrics", &mut buttons.lyrics),
                (Icon::ListVideo, "Queue", &mut buttons.queue),
                (Icon::Speaker, "Devices", &mut buttons.devices),
                (Icon::Expand, "Full screen lyrics", &mut buttons.full_screen),
            ];
            if ui.layout().main_dir() == egui::Direction::RightToLeft {
                all.reverse();
            }
            ui.spacing_mut().item_spacing.x = 4.0;
            for (icon, name, shown) in all {
                let colour = if *shown { palette.accent } else { palette.dim };
                let name = gettext(locale, name);
                let state = if *shown {
                    gettext(locale, "shown")
                } else {
                    gettext(locale, "put away")
                };
                let tip = format!("{name}: {state}");
                if theme::icon_button(ui, icon, 18.0, colour, palette.text, &tip).clicked() {
                    *shown = !*shown;
                    *changed = true;
                }
            }
        });
        filtered_row(ui, &palette, needle, &title, &rows[8], |ui| {
            let greeting = &mut app.settings.looks.greeting;
            *changed |= pick(ui, locale, "greeting", greeting, &Greeting::ALL);
        });
        filtered_row(ui, &palette, needle, &title, &rows[9], |ui| {
            let words = &mut app.settings.looks.greeting_words;
            let field = Frame::new()
                .fill(palette.surface)
                .corner_radius(CornerRadius::same(theme::radius_small()))
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    widgets::text_edit(
                        ui,
                        locale,
                        egui::TextEdit::singleline(words)
                            .hint_text(gettext(locale, "Turn it up"))
                            .char_limit(GREETING_CHARS)
                            .font(theme::regular(14.0))
                            .frame(Frame::NONE)
                            .desired_width(200.0),
                    )
                });
            *changed |= field.inner.changed();
        });
        filtered_row(ui, &palette, needle, &title, &rows[10], |ui| {
            let looks = &mut app.settings.looks;
            let mut clock = looks.clock.then_some(looks.clock_twelve);
            let choices = [
                (Some(false), "24 hours"),
                (Some(true), "12 hours"),
                (None, "No clock"),
            ];
            if pick(ui, locale, "clock", &mut clock, &choices) {
                looks.clock = clock.is_some();
                looks.clock_twelve = clock.unwrap_or(looks.clock_twelve);
                *changed = true;
            }
        });
    });
    true
}

/// Six 18-point icon buttons and the space between them.
const BUTTONS_WIDTH: f32 = 230.0;

fn pulse(app: &mut App, ui: &mut egui::Ui, needle: &str, changed: &mut bool) -> bool {
    let palette = app.palette;
    let locale = app.locale;
    let title = gettext(locale, "Pulse");
    let rows = [
        RowText::new(
            gettext(locale, "Pulse visualizer"),
            gettext(
                locale,
                "Fourteen worlds that find the song's beat and move with it, for music that plays here. G opens it anywhere.",
            ),
        ),
        RowText::new(
            gettext(locale, "Visualizer colours"),
            gettext(locale, "For Pulse. C changes them while it is open."),
        ),
        RowText::new(
            gettext(locale, "Player bar visualizer colours"),
            gettext(locale, "For the visualizer behind the player bar."),
        ),
        RowText::new(
            gettext(locale, "Change scene"),
            gettext(
                locale,
                "Always on the first beat of a bar, or when the song drops.",
            ),
        ),
        RowText::new(
            gettext(locale, "Wildness"),
            gettext(locale, "How hard everything moves and flashes with the beat."),
        ),
        RowText::new(
            gettext(locale, "Detail"),
            gettext(
                locale,
                "Automatic finds the most this computer draws smoothly.",
            ),
        ),
        RowText::new(
            gettext(locale, "Pulse behind full screen lyrics"),
            gettext(locale, "The words float over the visualizer, not the cover."),
        ),
        RowText::new(
            gettext(locale, "Pulse as the screensaver"),
            gettext(locale, "In place of the bars under the cover and the clock."),
        )
        .when(cfg!(windows)),
    ];
    if !app.visualizers_available() || !section_matches(needle, &title, &rows) {
        return false;
    }
    section(ui, &palette, &title, |ui| {
        filtered_row(ui, &palette, needle, &title, &rows[0], |ui| {
            let label = gettext(locale, "Open Pulse");
            if theme::soft_button(ui, &palette, Some(Icon::Pulse), &label, false).clicked() {
                app.actions.push(Action::Pulse(PulseAction::Toggle));
            }
        });
        let colours = Colours::ALL.map(|colours| (colours, colours.name()));
        filtered_row(ui, &palette, needle, &title, &rows[1], |ui| {
            let mine = &mut app.settings.pulse.colours;
            *changed |= pick(ui, locale, "pulse-colours", mine, &colours);
        });
        filtered_row(ui, &palette, needle, &title, &rows[2], |ui| {
            let mine = &mut app.settings.player_bar_vis_colours;
            *changed |= pick(ui, locale, "bar-colours", mine, &colours);
        });
        filtered_row(ui, &palette, needle, &title, &rows[3], |ui| {
            let pulse = &mut app.settings.pulse;
            let mut bars = (!pulse.hold).then_some(pulse.bars);
            let choices = [
                (Some(4), "Every 4 bars"),
                (Some(8), "Every 8 bars"),
                (Some(16), "Every 16 bars"),
                (Some(32), "Every 32 bars"),
                (None, "Never"),
            ];
            if pick(ui, locale, "pulse-bars", &mut bars, &choices) {
                pulse.hold = bars.is_none();
                pulse.bars = bars.unwrap_or(pulse.bars);
                *changed = true;
            }
        });
        filtered_row(ui, &palette, needle, &title, &rows[4], |ui| {
            *changed |= percent(ui, &palette, &mut app.settings.pulse.wild, 0..=200);
        });
        filtered_row(ui, &palette, needle, &title, &rows[5], |ui| {
            let choices = [
                (0, "Automatic"),
                (35, "Low"),
                (50, "Medium"),
                (75, "High"),
                (100, "Everything"),
            ];
            let detail = &mut app.settings.pulse.detail;
            *changed |= pick(ui, locale, "pulse-detail", detail, &choices);
        });
        filtered_row(ui, &palette, needle, &title, &rows[6], |ui| {
            let on = &mut app.settings.pulse.behind_lyrics;
            *changed |= widgets::switch(ui, &palette, &rows[6].title, on).changed();
        });
        filtered_row(ui, &palette, needle, &title, &rows[7], |ui| {
            let on = &mut app.settings.pulse.screensaver;
            *changed |= widgets::switch(ui, &palette, &rows[7].title, on).changed();
        });
    });
    true
}
