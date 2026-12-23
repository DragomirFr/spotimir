//! What is said in the jam: messages, songs shown with them, and the field
//! to write in.

use super::*;
use crate::jam::{MESSAGE_UNITS, Said};

/// Messages by one person this close together share a heading.
const TOGETHER_MS: i64 = 3 * 60_000;
const FACE: f32 = 26.0;
/// The most emoji a message of nothing else shows large.
const LARGE_EMOJI: usize = 4;

/// The field to write in, below the messages.
pub(super) fn input(app: &mut App, ui: &mut egui::Ui, room: &Room) {
    let palette = app.palette;
    let locale = app.locale;
    let id = egui::Id::unique("jam-chat");
    egui::Panel::bottom("jam-chat-input")
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::new().inner_margin(Margin {
            left: 0,
            right: 0,
            top: 8,
            bottom: 8,
        }))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let width = (ui.available_width() - 2.0 * 34.0 - 24.0 - FIELD_SLACK).max(60.0);
                let field = field_frame(&palette)
                    .show(ui, |ui| {
                        widgets::text_edit(
                            ui,
                            locale,
                            egui::TextEdit::singleline(&mut app.jam.social.draft)
                                .id(id)
                                .char_limit(MESSAGE_UNITS)
                                .hint_text(
                                    egui::RichText::new(gettext(locale, "Say something"))
                                        .color(palette.dim),
                                )
                                .font(theme::regular(14.0))
                                .text_color(palette.text)
                                .frame(Frame::NONE)
                                .desired_width(width),
                        )
                    })
                    .inner;
                label_field(ui, &field, &gettext(locale, "Message"));
                let entered =
                    field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                let ready = !app.jam.social.draft.trim().is_empty();
                let button = |ui: &mut egui::Ui, icon, colour, tip: &str| {
                    theme::icon_button(ui, icon, 18.0, colour, palette.text, tip).clicked()
                };
                let playing = room.play.is_some();
                if ui
                    .add_enabled_ui(playing, |ui| {
                        let tip = gettext(locale, "Show the song playing");
                        button(ui, Icon::Music, palette.secondary, &tip)
                    })
                    .inner
                {
                    app.actions.push(Action::Jam(JamAction::SaySong));
                }
                let colour = if ready { palette.accent } else { palette.dim };
                let sent = button(ui, Icon::Send, colour, &gettext(locale, "Send"));
                if (sent || entered) && ready {
                    let text = std::mem::take(&mut app.jam.social.draft);
                    app.actions.push(Action::Jam(JamAction::Say(text)));
                }
                if sent || entered {
                    // Ready for the next one.
                    ui.memory_mut(|memory| memory.request_focus(id));
                }
            });
        });
}

pub(super) fn messages(app: &mut App, ui: &mut egui::Ui, room: &Room, now: i64) {
    let palette = app.palette;
    let locale = app.locale;
    let mut said: Vec<(&String, &Said)> = room.chat.iter().collect();
    said.sort_by_key(|(place, said)| (said.at, *place));
    app.chat_read(said.last().map_or(0, |(_, said)| said.at));
    if said.is_empty() {
        ui.add_space(48.0);
        ui.vertical_centered(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::hover());
            theme::paint_icon(ui, Icon::Message, rect, 30.0, palette.dim);
            ui.add_space(8.0);
            theme::text(
                ui,
                gettext(locale, "Nobody has said anything yet"),
                theme::semibold(14.0),
                palette.text,
            );
            ui.add_space(2.0);
            theme::text(
                ui,
                gettext(locale, "Messages go when the Jam ends."),
                theme::regular(12.5),
                palette.secondary,
            );
        });
        return;
    }
    let host = core::may(room, &app.jam.me).manage;
    let mut before: Option<&Said> = None;
    ui.spacing_mut().item_spacing.y = 3.0;
    for (place, said) in said {
        let mine = said.by == app.jam.me;
        let follows = before
            .is_some_and(|before| before.by == said.by && said.at - before.at < TOGETHER_MS);
        if !follows {
            ui.add_space(8.0);
            heading_of(app, ui, room, said, mine, now);
        }
        if let Some(action) = message(app, ui, place, said, mine, mine || host) {
            app.actions.push(Action::Jam(action));
        }
        before = Some(said);
    }
    ui.add_space(4.0);
}

/// Who says it, and when.
fn heading_of(app: &App, ui: &mut egui::Ui, room: &Room, said: &Said, mine: bool, now: i64) {
    let palette = app.palette;
    let name = room
        .members
        .get(&said.by)
        .map_or(said.name.as_str(), |member| member.name.as_str());
    let when = when(app.locale, said.at, now);
    let layout = if mine {
        egui::Layout::right_to_left(egui::Align::Center)
    } else {
        egui::Layout::left_to_right(egui::Align::Center)
    };
    ui.allocate_ui_with_layout(vec2(ui.available_width(), FACE), layout, |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if mine {
            theme::text(
                ui,
                gettext(app.locale, "You"),
                theme::semibold(12.5),
                palette.text,
            );
        } else {
            ui.add(fastframe_ui::Avatar::new().name(name).diameter(FACE));
            let shown: String = name.chars().take(24).collect();
            theme::text(ui, shown, theme::semibold(12.5), palette.text);
        }
        theme::text(ui, when, theme::regular(11.5), palette.dim);
    });
}

/// The time of day by this computer's clock, or how long ago lately.
fn when(locale: Locale, at: i64, now: i64) -> String {
    match (now - at).max(0) / 60_000 {
        0 => gettext(locale, "Just now").into_owned(),
        minutes @ 1..=59 => {
            gettext(locale, "{count} min ago").replace("{count}", &minutes.to_string())
        }
        _ => jiff::Timestamp::from_millisecond(at)
            .map(|at| at.to_zoned(jiff::tz::TimeZone::system()))
            .map(|at| at.strftime("%H:%M").to_string())
            .unwrap_or_default(),
    }
}

/// Whether it is a few emoji and nothing else, which show large.
fn only_emoji(text: &str) -> bool {
    let mut shown = 0;
    let mut joined = false;
    for letter in text.chars() {
        match letter {
            ' ' | '\u{fe0f}' | '\u{1f3fb}'..='\u{1f3ff}' => {}
            '\u{200d}' => {
                joined = true;
                continue;
            }
            '\u{2600}'..='\u{27bf}' | '\u{1f000}'..='\u{1faff}' => shown += usize::from(!joined),
            _ => return false,
        }
        joined = false;
    }
    (1..=LARGE_EMOJI).contains(&shown)
}

fn message(
    app: &App,
    ui: &mut egui::Ui,
    place: &str,
    said: &Said,
    mine: bool,
    removable: bool,
) -> Option<JamAction> {
    let palette = app.palette;
    let locale = app.locale;
    let id = egui::Id::unique("jam-said").with((place, said.at));
    let mut action = None;
    let width = ui.available_width();
    let indent = if mine { 0.0 } else { FACE + 8.0 };
    let most = (width - indent - 34.0).max(80.0);
    let layout = if mine {
        egui::Layout::right_to_left(egui::Align::Min)
    } else {
        egui::Layout::left_to_right(egui::Align::Min)
    };
    let row = ui.with_layout(layout, |ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if !mine {
            ui.add_space(indent);
        }
        let body = ui
            .allocate_ui_with_layout(
                vec2(most, 0.0),
                egui::Layout::top_down(if mine {
                    egui::Align::Max
                } else {
                    egui::Align::Min
                }),
                |ui| {
                    if !said.text.is_empty() {
                        bubble(ui, &palette, &said.text, mine, most);
                    }
                    if let Some(song) = &said.song
                        && song_card(app, ui, id.with("song"), song, most.min(260.0))
                    {
                        action = Some(JamAction::AddSong(song.clone()));
                    }
                },
            )
            .response;
        body.rect
    });
    if removable {
        let rect = row.inner;
        let left = if mine {
            rect.left() - 30.0
        } else {
            rect.right() + 4.0
        };
        let cell = Rect::from_min_size(pos2(left, rect.top()), Vec2::splat(26.0));
        let remove = id.with("remove");
        let over = Rect::from_x_y_ranges(ui.max_rect().x_range(), rect.y_range().expand(1.5));
        let shown = ui.rect_contains_pointer(over)
            || ui.memory(|memory| memory.has_focus(remove));
        let name = gettext(locale, "Remove this message");
        if theme::icon_button_in_cell(
            ui,
            remove,
            cell,
            Icon::X,
            14.0,
            palette.secondary,
            palette.text,
            !shown,
            &name,
        )
        .clicked()
        {
            action = Some(JamAction::Unsay(place.to_owned()));
        }
    }
    action
}

fn bubble(ui: &mut egui::Ui, palette: &Palette, text: &str, mine: bool, most: f32) {
    if only_emoji(text) {
        ui.add(
            egui::Label::new(egui::RichText::new(text).font(theme::regular(34.0)))
                .selectable(false),
        );
        return;
    }
    let (fill, ink) = if mine {
        (palette.accent, palette.on_accent)
    } else {
        (palette.surface_hover, palette.text)
    };
    let galley = crate::bidi::layout(
        ui.painter(),
        text,
        theme::regular(13.5),
        ink,
        most - 24.0,
        usize::MAX,
        None,
    );
    Frame::new()
        .fill(fill)
        .corner_radius(CornerRadius::same(theme::corner(12)))
        .inner_margin(Margin::symmetric(12, 7))
        .show(ui, |ui| {
            ui.add(egui::Label::new(galley).selectable(true));
        });
}

/// A song somebody shows, and a button that adds it to the queue; whether
/// that was clicked.
fn song_card(app: &App, ui: &mut egui::Ui, id: egui::Id, song: &Song, width: f32) -> bool {
    let palette = app.palette;
    let (rect, _) = ui.allocate_exact_size(vec2(width, 54.0), Sense::hover());
    let round = CornerRadius::same(theme::corner(CARD_RADIUS));
    ui.painter().rect_filled(rect, round, palette.surface);
    let cover = Rect::from_min_size(rect.min + Vec2::splat(6.0), Vec2::splat(42.0));
    widgets::paint_cover(
        ui,
        &palette,
        song.art.as_deref(),
        cover,
        6.0,
        Icon::Music,
        Some(app.backend.art()),
    );
    let cell = Rect::from_center_size(
        pos2(rect.right() - 21.0, rect.center().y),
        Vec2::splat(30.0),
    );
    let words = Rect::from_min_max(
        pos2(cover.right() + 10.0, rect.top() + 9.0),
        pos2(cell.left() - 4.0, rect.bottom() - 6.0),
    );
    let mut text = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(id.with("words"))
            .max_rect(words)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    text.spacing_mut().item_spacing.y = 1.0;
    text.spacing_mut().interact_size.y = 0.0;
    theme::text(&mut text, &song.title, theme::medium(13.5), palette.text);
    theme::text(
        &mut text,
        &song.artists,
        theme::regular(12.0),
        palette.secondary,
    );
    let name = gettext(app.locale, "Add {song} to the queue").replace("{song}", &song.title);
    theme::icon_button_in_cell(
        ui,
        id.with("add"),
        cell,
        Icon::Plus,
        18.0,
        palette.secondary,
        palette.text,
        false,
        &name,
    )
    .clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_few_emoji_alone_are_large() {
        for text in ["🔥", "❤️", "👋🏽 🎉", "👩‍🚀👩‍🚀", "😂😂😂😂"] {
            assert!(only_emoji(text), "{text}");
        }
        for text in ["", " ", "🔥 yes", "😂😂😂😂😂", "5"] {
            assert!(!only_emoji(text), "{text}");
        }
    }

    #[test]
    fn times_are_told_as_people_say_them() {
        let now = 1_700_000_000_000;
        let locale = Locale::default();
        assert_eq!(when(locale, now + 500, now), "Just now");
        assert_eq!(when(locale, now - 5 * 60_000, now), "5 min ago");
        assert_eq!(when(locale, now - 2 * 3_600_000, now).len(), 5);
    }
}
