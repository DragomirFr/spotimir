//! The jam panel: start a jam or join one, then its code, the song playing,
//! reactions, the shared queue, and who is here.

use egui::{Color32, CornerRadius, Frame, Margin, Rect, Sense, Stroke, Vec2, pos2, vec2};

use crate::app::App;
use crate::app::jam::social::Tab;
use crate::app::jam::{JamAction, JamStatus};
use crate::i18n::{Locale, gettext, ngettext};
use crate::jam::{MOST_MEMBERS, NAME_CHARS, REACTIONS, Reaction, Room, Rules, Song, Trouble, core};
use crate::model::Action;
use crate::theme::{self, Icon, Palette};

use super::widgets;

mod chat;
mod friends;

/// The letters of a jam's code.
const CODE_LETTERS: usize = 8;
const CARD_RADIUS: u8 = 10;
const COVER: f32 = 56.0;
const ROW: f32 = 58.0;
const TABS: f32 = 36.0;
const ROW_COVER: f32 = 42.0;
const PERSON: f32 = 44.0;
const AVATAR: f32 = 30.0;
/// A text field takes a little more than the width it is given; without this
/// left over, each frame would push the panel wider.
const FIELD_SLACK: f32 = 4.0;
/// How strongly a strip or the welcome's disc takes its tint.
const TINT: f32 = 0.05;
/// How long a reaction floats over the panel.
const FLOAT_MS: i64 = 3_200;
/// The most reactions drawn at once.
const MOST_ALOFT: usize = 40;
/// How long "End for everyone" waits for its second click.
const CONFIRM_SECONDS: f64 = 4.0;
/// How long the copy button shows that it copied.
const COPIED_SECONDS: f64 = 2.0;

pub fn side_panel(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let locale = app.locale;
    let fit = super::yielding_panel(
        ui,
        "jam-panel",
        theme::SIDE_PANEL_MIN_WIDTH..=560.0,
        app.settings.queue_width,
        ui.available_width() - super::topbar::least_width(ui.ctx()),
    );
    // Out of the app while it is drawn, so its songs can be borrowed while
    // the app takes actions. The views only read it.
    let room = app.jam.room.take();
    let shown = room
        .as_deref()
        .filter(|_| matches!(app.jam.status, JamStatus::In | JamStatus::Reconnecting));
    let panel = egui::Panel::right("jam-panel")
        .resizable(true)
        .default_size(app.settings.queue_width)
        .size_range(fit.range.clone())
        .show_separator_line(false)
        .frame(
            Frame::new()
                .fill(super::backdrop::pane(app, palette.panel))
                .inner_margin(Margin::symmetric(12, 12)),
        );
    let response = panel.show(ui, |ui| {
        // The panel sits where the Queue would, under the same controls.
        let window_controls =
            super::window_controls_reservation(ui.ctx(), true, false, ui.available_width());
        ui.add_space(window_controls.queue_top);
        let mut close = false;
        egui::Sides::new().shrink_left().show(
            ui,
            |ui| {
                ui.add_space(4.0);
                theme::text(ui, gettext(locale, "Jam"), theme::bold(16.0), palette.text);
            },
            |ui| {
                close = theme::icon_button(
                    ui,
                    Icon::X,
                    18.0,
                    palette.secondary,
                    palette.text,
                    &gettext(locale, "Close"),
                )
                .clicked();
            },
        );
        if close {
            app.actions.push(Action::Jam(JamAction::TogglePanel));
        }
        ui.add_space(8.0);
        if let Some(room) = shown {
            footer(app, ui, room);
        }
        if let Some(room) = shown {
            tabs(app, ui, room);
        }
        let chatting = shown.is_some() && app.jam.social.tab == Tab::Chat;
        if let Some(room) = shown.filter(|_| chatting) {
            chat::input(app, ui, room);
        }
        let body = ui.available_rect_before_wrap();
        crate::autoscroll::show(
            ui,
            ("jam-panel-scroll", chatting),
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .stick_to_bottom(chatting)
                // Keep rows and headings clear of the scroll bar.
                .content_margin(Margin {
                    left: 0,
                    right: 12,
                    top: 0,
                    bottom: 8,
                }),
            egui::Vec2b::new(false, true),
            |ui| {
                invitation(app, ui);
                friends::letters(app, ui);
                match (app.jam.status, shown) {
                    (JamStatus::Out, _) => outside(app, ui),
                    (_, Some(room)) => inside(app, ui, room),
                    (_, None) => entering(app, ui),
                }
            },
        );
        if let Some(room) = shown {
            reactions_overlay(ui, &palette, room, app.jam_now(), body);
        }
    });
    app.jam.room = room;
    // The panel shares the Queue panel's width, so switching between the
    // two never moves the page.
    let width = response.response.rect.width();
    if (width - app.settings.queue_width).abs() > 1.0
        && super::panel_width_chosen(ui, "jam-panel", &fit)
    {
        app.settings.queue_width = width;
        app.actions.push(Action::SettingsChanged);
    }
}

/// The question a jam's link asks.
fn invitation(app: &mut App, ui: &mut egui::Ui) {
    let Some(code) = app.jam.invited.clone() else {
        return;
    };
    let palette = app.palette;
    let locale = app.locale;
    let elsewhere = app.jam.status != JamStatus::Out;
    card(&palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 4.0;
        theme::text(
            ui,
            gettext(locale, "Join this Jam?"),
            theme::bold(16.0),
            palette.text,
        );
        theme::text(
            ui,
            group_code(&code),
            theme::semibold(14.0),
            palette.secondary,
        );
        let text = if elsewhere {
            gettext(
                locale,
                "You'll leave the Jam you're in. The others will see your name.",
            )
        } else {
            gettext(
                locale,
                "You'll hear what everybody there hears, and they'll see your name.",
            )
        };
        paragraph(ui, &text, 13.0, palette.secondary);
        ui.add_space(6.0);
        let join = if elsewhere {
            gettext(locale, "Leave and join")
        } else {
            gettext(locale, "Join Jam")
        };
        if wide_button(ui, &join).clicked() {
            app.actions.push(Action::Jam(JamAction::AcceptInvite));
        }
        ui.vertical_centered(|ui| {
            if theme::soft_button(ui, &palette, None, &gettext(locale, "Not now"), false).clicked()
            {
                app.actions.push(Action::Jam(JamAction::DeclineInvite));
            }
        });
    });
    ui.add_space(8.0);
}

/// Before a jam: what it is, a button to start one, and a code to join one.
fn outside(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let locale = app.locale;
    trouble(app, ui);
    ui.add_space(12.0);
    ui.vertical_centered(|ui| {
        let (disc, _) = ui.allocate_exact_size(Vec2::splat(64.0), Sense::hover());
        ui.painter().circle_filled(
            disc.center(),
            32.0,
            super::blend(palette.panel, palette.accent, TINT),
        );
        theme::paint_icon(ui, Icon::BoomBox, disc, 30.0, palette.accent);
        ui.add_space(10.0);
        theme::text(
            ui,
            gettext(locale, "Listen together"),
            theme::bold(18.0),
            palette.text,
        );
    });
    ui.add_space(6.0);
    paragraph(
        ui,
        &gettext(
            locale,
            "Hear the same song at the same moment as your friends, share one queue, and vote on what plays next. Everyone plays from their own Spotify account.",
        ),
        13.0,
        palette.secondary,
    );
    ui.add_space(16.0);
    if wide_button(ui, &gettext(locale, "Start a Jam")).clicked() {
        app.actions.push(Action::Jam(JamAction::Start));
    }
    ui.add_space(20.0);
    heading(ui, &palette, &gettext(locale, "Join with a code or link"));
    ui.add_space(6.0);
    join_box(app, ui);
    ui.add_space(20.0);
    name_field(app, ui);
    ui.add_space(20.0);
    friends::list(app, ui, None);
}

/// The box a friend's code goes in, and its Join button.
fn join_box(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let locale = app.locale;
    let label = gettext(locale, "Join");
    let button = theme::soft_button_width(ui, &label) + 12.0;
    let id = egui::Id::unique("jam-code");
    let mut join = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let width = (ui.available_width() - button - 8.0 - 24.0 - FIELD_SLACK).max(60.0);
        let field = field_frame(&palette)
            .show(ui, |ui| {
                widgets::text_edit(
                    ui,
                    locale,
                    egui::TextEdit::singleline(&mut app.jam.code_draft)
                        .id(id)
                        .hint_text(egui::RichText::new("ABCD-EFGH").color(palette.dim))
                        .font(theme::semibold(15.0))
                        .text_color(palette.text)
                        .frame(Frame::NONE)
                        .desired_width(width),
                )
            })
            .inner;
        label_field(ui, &field, &gettext(locale, "Jam code"));
        if field.changed() {
            app.jam.trouble = None;
            let tidy = group_code(&tidy_code(&app.jam.code_draft));
            if tidy != app.jam.code_draft {
                keep_caret(ui.ctx(), id, &app.jam.code_draft, &tidy);
                app.jam.code_draft = tidy;
            }
        }
        let code = tidy_code(&app.jam.code_draft);
        let whole = code.len() == CODE_LETTERS;
        let entered = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        let clicked = ui
            .add_enabled_ui(whole, |ui| {
                ui.add(
                    fastframe_ui::Button::new(label.as_ref())
                        .role(fastframe_ui::ButtonRole::Primary)
                        .size(fastframe_ui::Size::Medium)
                        .style(&fastframe_ui::button_styles::Pill)
                        .min_width(button),
                )
            })
            .inner
            .clicked();
        join = whole && (clicked || entered);
    });
    if join {
        let code = tidy_code(&app.jam.code_draft);
        app.actions.push(Action::Jam(JamAction::Join(code)));
    }
}

/// The name others see, kept in the settings.
fn name_field(app: &mut App, ui: &mut egui::Ui) {
    heading(ui, &app.palette, &gettext(app.locale, "Your name in Jams"));
    ui.add_space(6.0);
    name_edit(app, ui, "jam-name", f32::INFINITY);
}

/// The field for the name others see in a jam, here and in Settings; `id`
/// tells the two apart.
pub(super) fn name_edit(app: &mut App, ui: &mut egui::Ui, id: &str, width: f32) {
    let palette = app.palette;
    let locale = app.locale;
    let mut name = app.settings.jam_name.clone().unwrap_or_default();
    let fallback = if app.settings.jam_name.is_none() {
        app.jam_name()
    } else {
        String::new()
    };
    let field = field_frame(&palette)
        .show(ui, |ui| {
            widgets::text_edit(
                ui,
                locale,
                egui::TextEdit::singleline(&mut name)
                    .id(egui::Id::unique(id))
                    .char_limit(NAME_CHARS)
                    .hint_text(egui::RichText::new(fallback).color(palette.dim))
                    .font(theme::regular(14.0))
                    .text_color(palette.text)
                    .frame(Frame::NONE)
                    .desired_width(width.min(ui.available_width() - FIELD_SLACK)),
            )
        })
        .inner;
    label_field(ui, &field, &gettext(locale, "Your name in Jams"));
    if field.changed() {
        app.settings.jam_name = (!name.trim().is_empty()).then(|| name.clone());
        app.actions.push(Action::SettingsChanged);
    }
    if field.lost_focus() {
        let tidy = name.trim();
        if tidy != name {
            app.settings.jam_name = (!tidy.is_empty()).then(|| tidy.to_owned());
            app.actions.push(Action::SettingsChanged);
        }
        // Those in the jam see the new name once it is typed, not letter by
        // letter.
        if app.jam.status != JamStatus::Out {
            let name = app.settings.jam_name.clone().unwrap_or_default();
            app.actions.push(Action::Jam(JamAction::Rename(name)));
        }
    }
}

/// On the way in, before there is anything of the jam to show.
fn entering(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let locale = app.locale;
    let text = if app.jam.status == JamStatus::Reconnecting {
        gettext(locale, "Reconnecting to the Jam…")
    } else {
        gettext(locale, "Entering the Jam…")
    };
    ui.add_space(72.0);
    ui.vertical_centered(|ui| {
        theme::spinner(ui, 24.0, palette.accent);
        ui.add_space(12.0);
        theme::text(ui, text, theme::medium(14.0), palette.text);
        ui.add_space(14.0);
        if theme::soft_button(ui, &palette, None, &gettext(locale, "Cancel"), false).clicked() {
            app.actions.push(Action::Jam(JamAction::Leave));
        }
    });
}

fn inside(app: &mut App, ui: &mut egui::Ui, room: &Room) {
    let palette = app.palette;
    let locale = app.locale;
    let now = app.jam_now();
    if app.jam.status == JamStatus::Reconnecting {
        strip(ui, palette.warning, &palette, |ui| {
            theme::spinner(ui, 14.0, palette.warning);
            theme::text(
                ui,
                gettext(locale, "Reconnecting to the Jam…"),
                theme::medium(13.0),
                palette.text,
            );
        });
        ui.add_space(8.0);
    }
    trouble(app, ui);
    let here = core::live(room, now).len();
    match app.jam.social.tab {
        Tab::Queue => {
            code_card(app, ui, here <= 1, room.meta.rules.locked);
            ui.add_space(8.0);
            playing_card(app, ui, room, now);
            ui.add_space(12.0);
            queue(app, ui, room);
        }
        Tab::Chat => chat::messages(app, ui, room, now),
        Tab::People => people_list(app, ui, room, now),
        Tab::Friends => friends::list(app, ui, Some(room)),
    }
}

/// What to see of the jam; always in reach, above what scrolls.
fn tabs(app: &mut App, ui: &mut egui::Ui, room: &Room) {
    let palette = app.palette;
    let locale = app.locale;
    let here = core::live(room, app.jam_now()).len();
    let people = ngettext(locale, "{count} person", "{count} people", here as u32)
        .replace("{count}", &here.to_string());
    let chat = match app.jam_unread() {
        0 => gettext(locale, "Chat").into_owned(),
        unread => format!("{} ({unread})", gettext(locale, "Chat")),
    };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), TABS), Sense::hover());
    let round = CornerRadius::same(theme::corner(CARD_RADIUS));
    ui.painter().rect_filled(rect, round, palette.surface);
    // They share the width, so all four show in the narrowest panel.
    let tabs = [
        (Tab::Queue, gettext(locale, "Queue").into_owned()),
        (Tab::Chat, chat),
        (Tab::People, people),
        (Tab::Friends, gettext(locale, "Friends").into_owned()),
    ];
    let width = (rect.width() - 6.0) / tabs.len() as f32;
    for (index, (tab, name)) in tabs.into_iter().enumerate() {
        let place = Rect::from_min_size(
            pos2(rect.left() + 3.0 + index as f32 * width, rect.top() + 3.0),
            vec2(width, rect.height() - 6.0),
        );
        let picked = app.jam.social.tab == tab;
        let response = ui
            .interact(place, egui::Id::unique(("jam-tab", index)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        response
            .widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, picked, &name));
        let ink = if picked {
            palette.window
        } else if response.hovered() {
            palette.text
        } else {
            palette.secondary
        };
        if picked {
            let round = CornerRadius::same(theme::corner(CARD_RADIUS - 3));
            ui.painter().rect_filled(place, round, palette.text);
        }
        let words = crate::bidi::layout(
            ui.painter(),
            &name,
            theme::medium(12.5),
            ink,
            width - 4.0,
            1,
            None,
        );
        ui.painter()
            .galley(place.center() - words.size() / 2.0, words, ink);
        theme::focus_ring(ui, &response);
        if response.clicked() {
            app.jam.social.tab = tab;
        }
    }
    ui.add_space(8.0);
}

/// The code friends type to come in, in big letters.
fn code_card(app: &mut App, ui: &mut egui::Ui, alone: bool, locked: bool) {
    let palette = app.palette;
    let locale = app.locale;
    card(&palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 2.0;
        let copied_id = egui::Id::unique("jam-code-copied");
        let time = ui.input(|input| input.time);
        let copied = ui
            .data(|data| data.get_temp::<f64>(copied_id))
            .is_some_and(|at| time - at < COPIED_SECONDS);
        let mut copy = false;
        egui::Sides::new().shrink_left().show(
            ui,
            |ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    theme::text(
                        ui,
                        gettext(locale, "Jam code"),
                        theme::regular(12.0),
                        palette.secondary,
                    );
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(group_code(&app.jam.code))
                                .font(theme::bold(26.0))
                                .extra_letter_spacing(1.0)
                                .color(palette.text),
                        )
                        .truncate()
                        .selectable(true),
                    );
                });
            },
            |ui| {
                let (icon, color, tip) = if copied {
                    (Icon::Check, palette.accent, gettext(locale, "Copied"))
                } else {
                    (Icon::Copy, palette.secondary, gettext(locale, "Copy code"))
                };
                copy = theme::icon_button(ui, icon, 18.0, color, palette.text, &tip).clicked();
                if locked {
                    let name = gettext(locale, "This Jam is locked. Nobody new can join.");
                    let lock = theme::icon(ui, Icon::Lock, 16.0, palette.warning);
                    lock.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Image, true, name.as_ref())
                    });
                    lock.on_hover_text(name);
                }
            },
        );
        if copy {
            app.actions.push(Action::Jam(JamAction::CopyCode));
            ui.data_mut(|data| data.insert_temp(copied_id, time));
        }
        ui.add_space(6.0);
        if theme::soft_button(
            ui,
            &palette,
            Some(Icon::Link),
            &gettext(locale, "Copy link"),
            false,
        )
        .clicked()
        {
            app.actions.push(Action::Jam(JamAction::CopyLink));
        }
        if copied || copy {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(500));
        }
        if alone && !locked {
            ui.add_space(2.0);
            paragraph(
                ui,
                &gettext(
                    locale,
                    "Send friends the link, or the code to type into their own Jam panel.",
                ),
                12.5,
                palette.secondary,
            );
        }
    });
}

/// The song the jam plays, the reactions to it and the vote to skip it.
fn playing_card(app: &mut App, ui: &mut egui::Ui, room: &Room, now: i64) {
    let palette = app.palette;
    let locale = app.locale;
    card(&palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        match &room.play {
            Some(play) => {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(COVER), Sense::hover());
                    widgets::paint_cover(
                        ui,
                        &palette,
                        play.song.art.as_deref(),
                        rect,
                        6.0,
                        Icon::Music,
                        Some(app.backend.art()),
                    );
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.spacing_mut().interact_size.y = 0.0;
                        ui.add_space(3.0);
                        let state = if play.playing {
                            gettext(locale, "Playing for everyone")
                        } else {
                            gettext(locale, "Paused")
                        };
                        let color = if play.playing {
                            palette.accent
                        } else {
                            palette.secondary
                        };
                        theme::text(ui, state, theme::medium(11.5), color);
                        theme::text(ui, &play.song.title, theme::semibold(14.0), palette.text);
                        theme::text(
                            ui,
                            &play.song.artists,
                            theme::regular(12.5),
                            palette.secondary,
                        );
                        if let Some(added_by) = added_by(app, room, &play.added_by) {
                            theme::text(ui, added_by, theme::regular(11.5), palette.dim);
                        }
                    });
                });
            }
            None => {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    theme::icon(ui, Icon::Music, 18.0, palette.dim);
                    ui.vertical(|ui| {
                        paragraph(
                            ui,
                            &gettext(locale, "Play any song and everyone here hears it."),
                            13.0,
                            palette.secondary,
                        );
                    });
                });
            }
        }
        ui.add_space(8.0);
        if let Some(emoji) = reaction_row(ui, &palette, locale) {
            app.actions.push(Action::Jam(JamAction::React(emoji)));
        }
        if room.play.is_some() && core::may(room, &app.jam.me).vote_skip {
            ui.add_space(8.0);
            skip_vote(app, ui, room, now);
        }
    });
}

/// Who queued a song, when they are known.
fn added_by(app: &App, room: &Room, uid: &str) -> Option<String> {
    if !uid.is_empty() && uid == app.jam.me {
        return Some(gettext(app.locale, "Added by you").into_owned());
    }
    let member = room.members.get(uid)?;
    Some(gettext(app.locale, "Added by {name}").replace("{name}", &member.name))
}

/// The six reactions in one row that shares the width.
fn reaction_row(ui: &mut egui::Ui, palette: &Palette, locale: Locale) -> Option<&'static str> {
    const GAP: f32 = 4.0;
    const HEIGHT: f32 = 34.0;
    let mut picked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        let count = REACTIONS.len() as f32;
        let side = ((ui.available_width() - GAP * (count - 1.0)) / count).floor();
        for emoji in REACTIONS {
            let (rect, response) = ui.allocate_exact_size(vec2(side, HEIGHT), Sense::click());
            let name = gettext(locale, "React with {emoji}").replace("{emoji}", emoji);
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &name)
            });
            let lit = response.hovered() || response.has_focus();
            ui.painter().rect_filled(
                rect,
                8.0,
                if response.is_pointer_button_down_on() {
                    palette.surface_active
                } else if lit {
                    palette.surface_hover
                } else {
                    super::blend(palette.surface, palette.surface_hover, 0.45)
                },
            );
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                emoji,
                theme::regular(if lit { 19.0 } else { 17.0 }),
                palette.text,
            );
            theme::focus_ring(ui, &response);
            if response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                picked = Some(emoji);
            }
        }
    });
    picked
}

/// The vote to skip the song, with how many of the votes it needs it has.
fn skip_vote(app: &mut App, ui: &mut egui::Ui, room: &Room, now: i64) {
    let palette = app.palette;
    let locale = app.locale;
    let Some(play) = &room.play else { return };
    let mine = room
        .skips
        .get(&core::skip_key(play.serial))
        .and_then(|votes| votes.get(&app.jam.me))
        .copied()
        .unwrap_or(false);
    let (votes, needed) = core::skip_votes(room, now);
    let count = gettext(locale, "{votes} of {needed}")
        .replace("{votes}", &votes.to_string())
        .replace("{needed}", &needed.to_string());
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(10.0, 4.0);
        let tip = if mine {
            gettext(locale, "Take back your vote")
        } else {
            gettext(
                locale,
                "The song is skipped once more than half of those here want it",
            )
        };
        // Outlined, as the card is the colour of a soft button.
        let vote = fastframe_ui::Button::new(gettext(locale, "Vote to skip").as_ref())
            .icon(Icon::SkipForward.image(Color32::WHITE, 15.0))
            .role(if mine {
                fastframe_ui::ButtonRole::Primary
            } else {
                fastframe_ui::ButtonRole::Normal
            })
            .size(fastframe_ui::Size::Small)
            .style(&fastframe_ui::button_styles::Pill);
        if ui.add(vote).on_hover_text(tip).clicked() {
            app.actions.push(Action::Jam(JamAction::VoteSkip(!mine)));
        }
        theme::text(
            ui,
            count,
            theme::medium(13.0),
            if votes > 0 {
                palette.text
            } else {
                palette.secondary
            },
        );
    });
}

/// What plays next, the most wanted first.
fn queue(app: &mut App, ui: &mut egui::Ui, room: &Room) {
    let palette = app.palette;
    let locale = app.locale;
    let may = core::may(room, &app.jam.me);
    let me = app.jam.me.clone();
    let play = room.play.as_ref();
    let next = play.and_then(|play| play.next.as_ref());
    let next_key = play.and_then(|play| play.next_key.as_deref());
    let mut rows = core::queue(room, &me);
    if let Some(song) = next {
        // Settled shortly before the end: votes no longer move it.
        rows.retain(|row| Some(row.key) != next_key);
        let by = next_key.and_then(|key| room.queue.get(key));
        theme::text(
            ui,
            gettext(locale, "Up next"),
            theme::semibold(12.0),
            palette.accent,
        );
        queue_row(
            ui,
            app,
            &Entry {
                key: "next",
                song,
                votes: None,
                voted: false,
                added_by: by.and_then(|entry| added_by(app, room, &entry.by)),
                voters: String::new(),
                removable: false,
            },
        );
        ui.add_space(6.0);
    }
    list_strip(app, ui);
    if rows.is_empty() && next.is_none() {
        widgets::empty_state(
            ui,
            &palette,
            Icon::ListMusic,
            &gettext(locale, "Nothing queued"),
            &if may.add {
                gettext(
                    locale,
                    "Play a playlist or an album, or choose Add to queue on any song.",
                )
            } else {
                gettext(locale, "Only the host adds songs to this Jam.")
            },
        );
        return;
    }
    widgets::virtual_rows(ui, rows.len(), ROW, |ui, index| {
        let row = &rows[index];
        let votes = room.votes.get(row.key);
        let voters: Vec<&str> = votes
            .into_iter()
            .flatten()
            .filter(|(_, on)| **on)
            .filter_map(|(uid, _)| room.members.get(uid))
            .map(|member| member.name.as_str())
            .collect();
        let action = queue_row(
            ui,
            app,
            &Entry {
                key: row.key,
                song: &row.entry.song,
                votes: Some(row.votes),
                voted: votes.and_then(|votes| votes.get(&me)) == Some(&true),
                added_by: added_by(app, room, &row.entry.by),
                voters: voters.join("\n"),
                removable: may.manage || row.mine,
            },
        );
        if let Some(action) = action {
            app.actions.push(Action::Jam(action));
        }
    });
    if !may.add {
        ui.add_space(8.0);
        paragraph(
            ui,
            &gettext(locale, "Only the host adds songs to this Jam."),
            12.5,
            palette.dim,
        );
    }
}

/// The playlist or album played in the jam from here, and a way to stop it.
fn list_strip(app: &mut App, ui: &mut egui::Ui) {
    let Some(name) = app.jam_list_name() else {
        return;
    };
    let palette = app.palette;
    let locale = app.locale;
    strip(ui, palette.accent, &palette, |ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if theme::soft_button(ui, &palette, None, &gettext(locale, "Stop"), false)
                .on_hover_text(gettext(
                    locale,
                    "Add no more songs from it and take its songs off the queue",
                ))
                .clicked()
            {
                app.actions.push(Action::Jam(JamAction::StopList));
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                theme::text(
                    ui,
                    // Translators: {name} is a playlist or an album.
                    gettext(locale, "Playing from {name}").replace("{name}", &name),
                    theme::medium(13.0),
                    palette.text,
                );
            });
        });
    });
    ui.add_space(8.0);
}

struct Entry<'a> {
    key: &'a str,
    song: &'a Song,
    /// `None` for the settled next song, which takes no more votes.
    votes: Option<usize>,
    /// Whether one of the votes is one's own.
    voted: bool,
    added_by: Option<String>,
    /// Who voted for it, one name on each line.
    voters: String,
    removable: bool,
}

/// One queued song: its cover, its names, who added it, and its votes.
/// Someone who may remove it finds the button on hover, or with Tab.
fn queue_row(ui: &mut egui::Ui, app: &App, entry: &Entry<'_>) -> Option<JamAction> {
    const VOTE: Vec2 = vec2(46.0, 28.0);
    const REMOVE: f32 = 28.0;
    let palette = app.palette;
    let locale = app.locale;
    let mut action = None;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    let id = egui::Id::unique("jam-row").with(entry.key);
    let hovered = ui.rect_contains_pointer(rect);
    let fill = rect.shrink2(vec2(0.0, 2.0));
    if entry.votes.is_none() {
        ui.painter().rect_filled(fill, 8.0, palette.surface);
    } else if hovered {
        ui.painter()
            .rect_filled(fill, 8.0, widgets::row_hover_fill(&palette));
    }
    let cy = rect.center().y;
    let cover = Rect::from_min_size(
        pos2(rect.left() + 6.0, cy - ROW_COVER / 2.0),
        Vec2::splat(ROW_COVER),
    );
    widgets::paint_cover(
        ui,
        &palette,
        entry.song.art.as_deref(),
        cover,
        5.0,
        Icon::Music,
        Some(app.backend.art()),
    );

    let vote = Rect::from_min_size(pos2(rect.right() - VOTE.x - 4.0, cy - VOTE.y / 2.0), VOTE);
    let mut right = if entry.votes.is_some() {
        vote.left() - 6.0
    } else {
        rect.right() - 8.0
    };
    if entry.removable {
        let cell =
            Rect::from_min_size(pos2(right - REMOVE, cy - REMOVE / 2.0), Vec2::splat(REMOVE));
        let remove_id = id.with("remove");
        let focused = ui.memory(|memory| memory.has_focus(remove_id));
        let name = gettext(locale, "Remove {song}").replace("{song}", &entry.song.title);
        let shown = hovered || focused;
        if theme::icon_button_in_cell(
            ui,
            remove_id,
            cell,
            Icon::X,
            16.0,
            palette.secondary,
            palette.text,
            !shown,
            &name,
        )
        .clicked()
        {
            action = Some(JamAction::Remove(entry.key.to_owned()));
        }
        // The words have the room back while the button hides.
        if shown {
            right = cell.left() - 2.0;
        }
    }

    let words = Rect::from_min_max(
        pos2(cover.right() + 10.0, rect.top() + 5.0),
        pos2(right.max(cover.right() + 40.0), rect.bottom() - 4.0),
    );
    let mut text = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(id.with("words"))
            .max_rect(words)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    text.spacing_mut().item_spacing.y = 1.0;
    text.spacing_mut().interact_size.y = 0.0;
    theme::text(
        &mut text,
        &entry.song.title,
        theme::medium(13.5),
        palette.text,
    );
    theme::text(
        &mut text,
        &entry.song.artists,
        theme::regular(12.0),
        palette.secondary,
    );
    if let Some(added_by) = &entry.added_by {
        theme::text(&mut text, added_by, theme::regular(11.5), palette.dim);
    }

    if let Some(votes) = entry.votes
        && vote_button(ui, &palette, locale, id.with("vote"), vote, entry, votes)
    {
        action = Some(JamAction::Vote {
            key: entry.key.to_owned(),
            on: !entry.voted,
        });
    }
    action
}

/// The vote for a queued song: an arrow and how many voted.
fn vote_button(
    ui: &egui::Ui,
    palette: &Palette,
    locale: Locale,
    id: egui::Id,
    rect: Rect,
    entry: &Entry<'_>,
    votes: usize,
) -> bool {
    let response = ui.interact(rect, id, Sense::click());
    let count = ngettext(
        locale,
        "{count} vote",
        "{count} votes",
        votes.try_into().unwrap_or(u32::MAX),
    )
    .replace("{count}", &votes.to_string());
    let name = format!(
        "{}, {count}",
        gettext(locale, "Vote for {song}").replace("{song}", &entry.song.title)
    );
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), entry.voted, &name)
    });
    let (fill, ink) = match (entry.voted, response.hovered()) {
        (true, false) => (palette.accent, palette.on_accent),
        (true, true) => (palette.accent_hover, palette.on_accent),
        (false, false) => (palette.surface, palette.secondary),
        (false, true) => (palette.surface_active, palette.text),
    };
    ui.painter().rect_filled(rect, rect.height() / 2.0, fill);
    let number = ui
        .painter()
        .layout_no_wrap(votes.to_string(), theme::semibold(12.5), ink);
    const ICON: f32 = 14.0;
    let width = ICON + 4.0 + number.size().x;
    let left = rect.center().x - width / 2.0;
    theme::paint_icon(
        ui,
        Icon::ArrowBigUp,
        Rect::from_center_size(pos2(left + ICON / 2.0, rect.center().y), Vec2::splat(ICON)),
        ICON,
        ink,
    );
    ui.painter().galley(
        pos2(left + ICON + 4.0, rect.center().y - number.size().y / 2.0),
        number,
        ink,
    );
    theme::focus_ring(ui, &response);
    let mut tip = if entry.voted {
        gettext(locale, "Take back your vote")
    } else {
        gettext(locale, "Vote to hear it sooner")
    }
    .into_owned();
    if !entry.voters.is_empty() {
        tip.push_str("\n\n");
        tip.push_str(&gettext(locale, "Voted for it:"));
        tip.push('\n');
        tip.push_str(&entry.voters);
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tip)
        .clicked()
}

/// Everyone here, the host's rules, and one's own name.
fn people_list(app: &mut App, ui: &mut egui::Ui, room: &Room, now: i64) {
    let palette = app.palette;
    let locale = app.locale;
    let manage = core::may(room, &app.jam.me).manage;
    for (uid, member) in core::live(room, now) {
        let me = uid == app.jam.me;
        let host = core::is_host(room, uid);
        let known = app
            .jam
            .social
            .friends
            .as_ref()
            .is_some_and(|friends| friends.list.contains_key(uid));
        let ask = (!known).then(|| {
            JamAction::Friend(crate::jam::friends::Do::Ask {
                uid: uid.to_owned(),
                name: member.name.clone(),
                jam: app.jam.code.clone(),
            })
        });
        if let Some(action) = person(
            ui, &palette, locale, uid, &member.name, me, host, manage, ask,
        ) {
            app.actions.push(Action::Jam(action));
        }
    }
    if manage {
        ui.add_space(14.0);
        heading(ui, &palette, &gettext(locale, "Guests can"));
        ui.add_space(4.0);
        rules(app, ui, room.meta.rules);
    }
    ui.add_space(16.0);
    name_field(app, ui);
}

/// One person: their initials, name, and for the host a menu to hand the
/// jam over to them or to remove them.
#[allow(
    clippy::too_many_arguments,
    reason = "one person's facts, used in one place"
)]
fn person(
    ui: &mut egui::Ui,
    palette: &Palette,
    locale: Locale,
    uid: &str,
    name: &str,
    me: bool,
    host: bool,
    manage: bool,
    ask: Option<JamAction>,
) -> Option<JamAction> {
    let mut action = None;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), PERSON), Sense::hover());
    let cy = rect.center().y;
    let avatar = Rect::from_min_size(
        pos2(rect.left() + 4.0, cy - AVATAR / 2.0),
        Vec2::splat(AVATAR),
    );
    ui.put(
        avatar,
        fastframe_ui::Avatar::new().name(name).diameter(AVATAR),
    );
    let mut right = rect.right();
    if let Some(ask) = ask.filter(|_| !me) {
        let cell = Rect::from_min_size(pos2(right - 30.0, cy - 15.0), Vec2::splat(30.0));
        right = cell.left();
        if theme::icon_button_in_cell(
            ui,
            egui::Id::unique("jam-befriend").with(uid),
            cell,
            Icon::UserPlus,
            17.0,
            palette.secondary,
            palette.text,
            false,
            &gettext(locale, "Add {name} as a friend").replace("{name}", name),
        )
        .clicked()
        {
            action = Some(ask);
        }
    }
    if manage && !me {
        let cell = Rect::from_min_size(pos2(right - 30.0, cy - 15.0), Vec2::splat(30.0));
        right = cell.left() - 6.0;
        let id = egui::Id::unique("jam-person").with(uid);
        let more = theme::icon_button_in_cell(
            ui,
            id,
            cell,
            Icon::Ellipsis,
            18.0,
            palette.secondary,
            palette.text,
            false,
            &gettext(locale, "Options for {name}").replace("{name}", name),
        );
        fastframe_ui::Menu::new()
            .id(id.with("menu"))
            .show(&more, |menu| {
                if widgets::menu_item(
                    menu,
                    palette,
                    Some(Icon::Crown),
                    &gettext(locale, "Make host"),
                ) {
                    action = Some(JamAction::MakeHost(uid.to_owned()));
                }
                if widgets::menu_item(
                    menu,
                    palette,
                    Some(Icon::CircleX),
                    &gettext(locale, "Remove from the Jam"),
                ) {
                    action = Some(JamAction::Kick(uid.to_owned()));
                }
            });
    }
    if host {
        let cell = Rect::from_min_size(pos2(right - 22.0, cy - 11.0), Vec2::splat(22.0));
        right = cell.left() - 6.0;
        theme::paint_icon(ui, Icon::Crown, cell, 16.0, palette.warning);
    }
    let roles = match (me, host) {
        (true, true) => Some(gettext(locale, "You, the host")),
        (true, false) => Some(gettext(locale, "You")),
        (false, true) => Some(gettext(locale, "Host")),
        (false, false) => None,
    };
    let height = if roles.is_some() { 36.0 } else { 19.0 };
    let words = Rect::from_min_max(
        pos2(avatar.right() + 10.0, cy - height / 2.0),
        pos2(right.max(avatar.right() + 40.0), cy + height / 2.0),
    );
    let mut text = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(("jam-person-words", uid))
            .max_rect(words)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    text.spacing_mut().item_spacing.y = 1.0;
    text.spacing_mut().interact_size.y = 0.0;
    theme::text(&mut text, name, theme::medium(13.5), palette.text);
    if let Some(roles) = roles {
        theme::text(&mut text, roles, theme::regular(12.0), palette.secondary);
    }
    action
}

/// The host's switches for what guests may do.
fn rules(app: &mut App, ui: &mut egui::Ui, rules: Rules) {
    let palette = app.palette;
    let locale = app.locale;
    let mut wanted = rules;
    for (label, tip, on) in [
        (
            gettext(locale, "Add songs"),
            gettext(locale, "Anyone here can add songs to the queue"),
            &mut wanted.guests_add,
        ),
        (
            gettext(locale, "Control playback"),
            gettext(locale, "Anyone here can play, pause, seek and skip"),
            &mut wanted.guests_control,
        ),
        (
            gettext(locale, "Vote to skip"),
            gettext(
                locale,
                "The song is skipped once more than half of those here want it",
            ),
            &mut wanted.vote_skip,
        ),
    ] {
        // Named for what it lets guests do, for screen readers.
        let name = format!("{}: {label}", gettext(locale, "Guests can"));
        rule(ui, &palette, &label, &name, &tip, on);
    }
    ui.add_space(8.0);
    let label = gettext(locale, "Lock the Jam");
    let hint = gettext(locale, "Nobody new can join, even with the code.");
    rule(ui, &palette, &label, &label, &hint, &mut wanted.locked);
    ui.horizontal(|ui| {
        ui.add_space(4.0);
        ui.vertical(|ui| paragraph(ui, &hint, 12.0, palette.secondary));
    });
    if wanted != rules {
        app.actions.push(Action::Jam(JamAction::SetRules(wanted)));
    }
}

/// One of the host's switches; `name` is what a screen reader calls it.
fn rule(ui: &mut egui::Ui, palette: &Palette, label: &str, name: &str, tip: &str, on: &mut bool) {
    egui::Sides::new().height(32.0).shrink_left().show(
        ui,
        |ui| {
            ui.add_space(4.0);
            theme::text(ui, label, theme::regular(13.5), palette.text).on_hover_text(tip);
        },
        |ui| widgets::switch(ui, palette, name, on).on_hover_text(tip),
    );
}

/// The way out, always in reach under the list. The host's button to end the
/// jam for everybody asks for a second click.
fn footer(app: &mut App, ui: &mut egui::Ui, room: &Room) {
    let palette = app.palette;
    let locale = app.locale;
    egui::Panel::bottom("jam-panel-footer")
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::new().inner_margin(Margin {
            left: 0,
            right: 0,
            top: 10,
            bottom: 0,
        }))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                if theme::soft_button(
                    ui,
                    &palette,
                    Some(Icon::LogOut),
                    &gettext(locale, "Leave"),
                    false,
                )
                .clicked()
                {
                    app.actions.push(Action::Jam(JamAction::Leave));
                }
                if !core::is_host(room, &app.jam.me) {
                    return;
                }
                let id = egui::Id::unique("jam-end-asked");
                let now = ui.input(|input| input.time);
                let asked = ui
                    .data(|data| data.get_temp::<f64>(id))
                    .is_some_and(|at| now - at < CONFIRM_SECONDS);
                if asked {
                    let sure = fastframe_ui::Button::new(
                        gettext(locale, "Click again to end it").as_ref(),
                    )
                    .role(fastframe_ui::ButtonRole::Destructive)
                    .size(fastframe_ui::Size::Small)
                    .style(&fastframe_ui::button_styles::Pill);
                    if ui.add(sure).clicked() {
                        ui.data_mut(|data| data.remove::<f64>(id));
                        app.actions.push(Action::Jam(JamAction::End));
                    }
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(500));
                } else if theme::soft_button(
                    ui,
                    &palette,
                    None,
                    &gettext(locale, "End for everyone"),
                    false,
                )
                .clicked()
                {
                    ui.data_mut(|data| data.insert_temp(id, now));
                }
            });
        });
}

/// Adds the jam's new reactions to those `aloft` and drops the ones that
/// have landed. The jam keeps only each person's latest, so a reaction is
/// new when its time is, and an earlier one flies on after it is replaced.
fn take_off(aloft: &mut Vec<Reaction>, room: &Room, now: i64) {
    aloft.retain(|reaction| now - reaction.at < FLOAT_MS);
    for reaction in room.reactions.values() {
        // Only what a reaction can be: the database is not trusted to draw.
        if REACTIONS.contains(&reaction.emoji.as_str())
            && now - reaction.at < FLOAT_MS
            && aloft.len() < MOST_ALOFT
            && !aloft
                .iter()
                .any(|old| old.at == reaction.at && old.by == reaction.by)
        {
            aloft.push(reaction.clone());
        }
    }
}

/// Recent reactions rise from the panel's foot and fade, each with the name
/// of who sent it. With less motion asked for they stand still, then go.
fn reactions_overlay(ui: &egui::Ui, palette: &Palette, room: &Room, now: i64, body: Rect) {
    let still = crate::motion::reduced(ui.ctx());
    let mut moving = false;
    let mut wait = i64::MAX;
    let id = egui::Id::unique("jam-reactions-aloft");
    let mut aloft = ui
        .data(|data| data.get_temp::<Vec<Reaction>>(id))
        .unwrap_or_default();
    take_off(&mut aloft, room, now);
    for reaction in &aloft {
        let age = now - reaction.at;
        if age < 0 {
            wait = wait.min(-age);
            continue;
        }
        if age >= FLOAT_MS {
            continue;
        }
        wait = wait.min(FLOAT_MS - age);
        moving = true;
        let at = age as f32 / FLOAT_MS as f32;
        let place = lane(&format!("{}{}", reaction.by, reaction.at));
        let (rise, sway, opacity) = if still {
            (0.35 + 0.3 * lane(&reaction.by), 0.0, 1.0)
        } else {
            (
                // Quick at first, then slowing.
                1.0 - (1.0 - at).powi(2),
                (at * 7.0 + place * std::f32::consts::TAU).sin() * 7.0,
                (at / 0.08).min(1.0) * ((1.0 - at) / 0.35).min(1.0),
            )
        };
        let center = pos2(
            body.left() + 32.0 + place * (body.width() - 76.0).max(0.0) + sway,
            body.bottom() - 30.0 - rise * body.height() * 0.6,
        );
        let mut painter = ui.painter().with_clip_rect(body);
        painter.multiply_opacity(opacity);
        painter.text(
            center,
            egui::Align2::CENTER_CENTER,
            &reaction.emoji,
            theme::regular(30.0),
            palette.text,
        );
        let Some(member) = room.members.get(&reaction.by) else {
            continue;
        };
        let name =
            widgets::ellipsized(ui, &member.name, theme::medium(11.0), palette.text, 84.0, 1);
        let tag = Rect::from_center_size(
            center + vec2(0.0, 28.0),
            vec2(name.size().x, name.size().y) + vec2(12.0, 4.0),
        );
        painter.rect(
            tag,
            tag.height() / 2.0,
            palette.overlay,
            Stroke::new(1.0, palette.outline),
            egui::StrokeKind::Inside,
        );
        let spot = tag.shrink2(vec2(6.0, 2.0));
        painter.galley(crate::bidi::galley_pos(spot, &name), name, palette.text);
    }
    ui.data_mut(|data| data.insert_temp(id, aloft));
    if moving && !still {
        ui.ctx().request_repaint();
    } else if wait < i64::MAX {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(wait as u64));
    }
}

/// Where across the panel something with this key goes, 0 to 1: always the
/// same for one key.
fn lane(key: &str) -> f32 {
    let hash = key.bytes().fold(0x811c_9dc5_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    });
    (hash ^ (hash >> 15)) as f32 % 1000.0 / 999.0
}

/// Why the last jam ended or couldn't be entered, or what it refused.
fn trouble(app: &App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let Some(trouble) = app.jam.trouble else {
        return;
    };
    let text = trouble_text(app.locale, trouble);
    strip(ui, palette.danger, &palette, |ui| {
        theme::icon(ui, Icon::CircleAlert, 16.0, palette.danger);
        ui.vertical(|ui| paragraph(ui, &text, 13.0, palette.text));
    });
    ui.add_space(8.0);
}

fn trouble_text(locale: Locale, trouble: Trouble) -> String {
    match trouble {
        Trouble::NoSuchJam => gettext(
            locale,
            "There is no Jam with that code. Ask your friend for it again.",
        ),
        Trouble::Full => {
            return gettext(locale, "That Jam is full. It holds {count} people.")
                .replace("{count}", &MOST_MEMBERS.to_string());
        }
        Trouble::Locked => gettext(locale, "This Jam is locked. Ask the host to unlock it."),
        Trouble::Removed => gettext(locale, "The host removed you from the Jam."),
        Trouble::Ended => gettext(locale, "The Jam has ended."),
        Trouble::Refused => gettext(locale, "The host doesn't let guests do that."),
        Trouble::Offline => gettext(
            locale,
            "The Jam can't be reached. Check your internet connection.",
        ),
    }
    .into_owned()
}

/// A tinted strip across the panel, its contents side by side.
pub(super) fn strip<R>(
    ui: &mut egui::Ui,
    tint: Color32,
    palette: &Palette,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    Frame::new()
        .fill(super::blend(palette.panel, tint, TINT))
        .corner_radius(CornerRadius::same(theme::corner(CARD_RADIUS)))
        .inner_margin(Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                add(ui)
            })
            .inner
        })
        .inner
}

fn card(palette: &Palette) -> Frame {
    Frame::new()
        .fill(palette.surface)
        .corner_radius(CornerRadius::same(theme::corner(CARD_RADIUS)))
        .inner_margin(Margin::same(12))
}

fn field_frame(palette: &Palette) -> Frame {
    Frame::new()
        .fill(palette.surface)
        .corner_radius(CornerRadius::same(theme::corner(8)))
        .inner_margin(Margin::symmetric(12, 8))
}

fn heading(ui: &mut egui::Ui, palette: &Palette, label: &str) {
    theme::text(ui, label, theme::semibold(13.5), palette.text);
}

/// Text on as many lines as it needs, within the width there is.
pub(super) fn paragraph(ui: &mut egui::Ui, text: &str, size: f32, color: Color32) {
    let galley = crate::bidi::layout(
        ui.painter(),
        text,
        theme::regular(size),
        color,
        ui.available_width(),
        usize::MAX,
        None,
    );
    ui.add(egui::Label::new(galley).selectable(false));
}

/// The panel's one main button, as wide as the panel.
fn wide_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let width = ui.available_width();
    ui.add(
        fastframe_ui::Button::new(label)
            .role(fastframe_ui::ButtonRole::Primary)
            .size(fastframe_ui::Size::Large)
            .style(&fastframe_ui::button_styles::Pill)
            .min_width(width),
    )
}

/// Names a text field for screen readers.
fn label_field(ui: &egui::Ui, field: &egui::Response, label: &str) {
    ui.ctx()
        .accesskit_node_builder(field.id, |node| node.set_label(label));
}

/// The letters of a code out of what was typed or pasted: without the dash,
/// in capitals, and found inside a message a friend sent.
fn tidy_code(text: &str) -> String {
    let letters = |text: &str| -> String {
        text.chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|letter| letter.to_ascii_uppercase())
            .collect()
    };
    if let Some(code) = text.split_whitespace().find_map(crate::link::jam_code) {
        return code;
    }
    let all = letters(text);
    if all.len() <= CODE_LETTERS {
        return all;
    }
    text.split(|letter: char| !letter.is_ascii_alphanumeric() && letter != '-')
        .map(letters)
        .rfind(|word| word.len() == CODE_LETTERS)
        .unwrap_or_else(|| all.chars().take(CODE_LETTERS).collect())
}

/// A code as it is read out: in fours, `ABCD-EFGH`.
fn group_code(code: &str) -> String {
    let mut grouped = String::with_capacity(code.len() + 1);
    for (index, letter) in code.chars().enumerate() {
        if index > 0 && index % 4 == 0 {
            grouped.push('-');
        }
        grouped.push(letter);
    }
    grouped
}

/// Leaves the caret behind the same letter once `before` became `after`.
fn keep_caret(ctx: &egui::Context, id: egui::Id, before: &str, after: &str) {
    let Some(mut state) = egui::text_edit::TextEditState::load(ctx, id) else {
        return;
    };
    let Some(range) = state.cursor.char_range() else {
        return;
    };
    let index: usize = range.primary.index.into();
    let letters = before
        .chars()
        .take(index)
        .filter(char::is_ascii_alphanumeric)
        .count();
    let place = if index >= before.chars().count() {
        after.chars().count()
    } else {
        // One more for the dash it passed.
        (letters + usize::from(letters > 4)).min(after.chars().count())
    };
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(
            egui::text::CCursor::new(place),
        )));
    state.store(ctx, id);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jam::{Member, Meta, Play, Queued};
    use egui::accesskit::{Node, Role};

    const LONG: &str = "A very long name that goes on and on without end ";

    fn test_app(name: &str) -> (egui::Context, App) {
        let root = std::env::temp_dir().join(format!("spotimir-jam-{name}-{}", std::process::id()));
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::new(
            &crate::backend::Waker::default(),
            crate::paths::AppDirs {
                config: root.join("config"),
                state: root.join("state"),
                cache: root.join("cache"),
            },
            crate::settings::Settings::default(),
            crate::app::AppOptions {
                media_controls: false,
                restore_sign_in: false,
                tray: false,
                autostart: false,
            },
        );
        app.attach(&ctx);
        crate::demo::populate(&mut app);
        app.reveal_theme_changes = false;
        app.settings.queue_width = theme::SIDE_PANEL_MIN_WIDTH;
        app.jam.panel = true;
        (ctx, app)
    }

    /// A jam of three, hosted by `host`, with everything named `name`.
    fn room(host: &str, name: &str) -> Room {
        let now = jiff::Timestamp::now().as_millisecond();
        let song = |index: u32| Song {
            uri: format!("spotify:track:{index}"),
            title: format!("{name}{index}"),
            artists: name.to_owned(),
            art: None,
            ms: 200_000,
        };
        Room {
            meta: Meta {
                host: host.into(),
                created: now,
                rules: Rules::default(),
            },
            play: Some(Play {
                song: song(0),
                playing: true,
                at: now,
                added_by: "mia".into(),
                serial: 3,
                ..Play::default()
            }),
            members: ["me", "mia", "leo"]
                .into_iter()
                .map(|uid| {
                    (
                        uid.to_owned(),
                        Member {
                            name: format!("{name}{uid}"),
                            joined: now,
                            seen: now,
                        },
                    )
                })
                .collect(),
            queue: (1..4)
                .map(|index| {
                    (
                        format!("q{index}"),
                        Queued {
                            song: song(index),
                            by: if index == 1 { "me" } else { "mia" }.into(),
                            at: now + i64::from(index),
                        },
                    )
                })
                .collect(),
            votes: [("q2".to_owned(), [("me".to_owned(), true)].into())].into(),
            reactions: [(
                "r1".to_owned(),
                Reaction {
                    emoji: REACTIONS[0].into(),
                    by: "mia".into(),
                    at: now,
                },
            )]
            .into(),
            ..Room::default()
        }
    }

    fn enter(app: &mut App, room: Room) {
        app.jam.status = JamStatus::In;
        app.jam.code = "ABCDEFGH".into();
        app.jam.me = "me".into();
        app.jam.room = Some(Box::new(room));
    }

    /// Draws the panel until it settles, and returns its accessible nodes.
    fn draw(ctx: &egui::Context, app: &mut App) -> Vec<Node> {
        draw_with(ctx, app, Vec::new())
    }

    fn draw_with(ctx: &egui::Context, app: &mut App, events: Vec<egui::Event>) -> Vec<Node> {
        let mut events = Some(events);
        let mut nodes = Vec::new();
        for _ in 0..3 {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 1400.0))),
                    events: events.take().unwrap_or_default(),
                    ..Default::default()
                },
                |ui| side_panel(app, ui),
            );
            output.textures_delta.clear();
            nodes = output
                .platform_output
                .accesskit_update
                .expect("accessibility is on")
                .nodes
                .into_iter()
                .map(|(_, node)| node)
                .collect();
        }
        nodes
    }

    fn labelled<'a>(nodes: &'a [Node], role: Role, label: &str) -> Option<&'a Node> {
        nodes
            .iter()
            .find(|node| node.role() == role && node.label() == Some(label))
    }

    fn click(ctx: &egui::Context, app: &mut App, node: &Node) {
        let bounds = node.bounds().expect("it is on screen");
        let pos = pos2(
            ((bounds.x0 + bounds.x1) / 2.0) as f32,
            ((bounds.y0 + bounds.y1) / 2.0) as f32,
        );
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        app.actions.clear();
        draw_with(
            ctx,
            app,
            vec![egui::Event::PointerMoved(pos), button(true), button(false)],
        );
    }

    fn width(ctx: &egui::Context) -> f32 {
        egui::containers::panel::PanelState::load(ctx, crate::ui::root_panel_id("jam-panel"))
            .unwrap()
            .size()
            .x
    }

    #[test]
    fn codes_are_grouped_in_fours() {
        assert_eq!(group_code("ABCDEFGH"), "ABCD-EFGH");
        assert_eq!(group_code("ABCD"), "ABCD");
        assert_eq!(group_code("ABCDE"), "ABCD-E");
        assert_eq!(group_code(""), "");
    }

    #[test]
    fn a_code_is_found_however_it_is_typed_or_pasted() {
        assert_eq!(tidy_code("abcd-efgh"), "ABCDEFGH");
        assert_eq!(tidy_code(" abcd efgh "), "ABCDEFGH");
        assert_eq!(tidy_code("Come and join my Jam: K7QX-M2PD"), "K7QXM2PD");
        assert_eq!(tidy_code("abcd-efghij"), "ABCDEFGH");
        assert_eq!(tidy_code("ab"), "AB");
        assert_eq!(
            tidy_code("Join in: https://www.dragomir.xyz/spotimir/jam#K7QX-M2PD (Spotimir)"),
            "K7QXM2PD"
        );
    }

    #[test]
    fn an_opened_link_is_answered_in_the_panel() {
        let (ctx, mut app) = test_app("invited");
        app.jam.invited = Some("K7QXM2PD".into());
        let nodes = draw(&ctx, &mut app);
        let join = labelled(&nodes, Role::Button, "Join Jam").unwrap().clone();
        click(&ctx, &mut app, &join);
        assert!(matches!(
            app.actions.as_slice(),
            [Action::Jam(JamAction::AcceptInvite)]
        ));
        let no = labelled(&nodes, Role::Button, "Not now").unwrap().clone();
        click(&ctx, &mut app, &no);
        assert!(matches!(
            app.actions.as_slice(),
            [Action::Jam(JamAction::DeclineInvite)]
        ));

        enter(&mut app, room("me", "Mia"));
        app.jam.invited = Some("K7QXM2PD".into());
        let nodes = draw(&ctx, &mut app);
        assert!(labelled(&nodes, Role::Button, "Leave and join").is_some());
        let copy = labelled(&nodes, Role::Button, "Copy link").unwrap().clone();
        click(&ctx, &mut app, &copy);
        assert!(matches!(
            app.actions.as_slice(),
            [Action::Jam(JamAction::CopyLink)]
        ));
    }

    /// Long names and titles are cut short instead of widening the panel, in
    /// every state and for a host, whose rows have the most in them.
    #[test]
    fn long_names_never_widen_the_panel() {
        let (ctx, mut app) = test_app("width");
        for _ in 0..5 {
            draw(&ctx, &mut app);
        }
        assert!(width(&ctx) <= theme::SIDE_PANEL_MIN_WIDTH + 1.0, "outside");
        for name in [LONG, "شخص له اسم طويل جدا لا ينتهي أبدا "] {
            enter(&mut app, room("me", &name.repeat(3)));
            for tab in [Tab::Queue, Tab::Chat, Tab::People, Tab::Friends] {
                app.jam.social.tab = tab;
                let nodes = draw(&ctx, &mut app);
                let shown = width(&ctx);
                assert!(
                    shown <= theme::SIDE_PANEL_MIN_WIDTH + 1.0,
                    "the panel grew to {shown}"
                );
                for node in nodes.iter().filter(|node| node.role() == Role::Button) {
                    let bounds = node.bounds().unwrap();
                    assert!(bounds.x1 <= 1280.0, "{:?} is cut off", node.label());
                }
            }
        }
        app.backend.shutdown();
    }

    #[test]
    fn a_guest_sees_no_host_controls() {
        let (ctx, mut app) = test_app("guest");
        app.jam.social.tab = Tab::People;
        let host_only = |nodes: &[Node]| {
            [
                (Role::Button, "End for everyone"),
                (Role::Button, "Options for leo"),
                (Role::Switch, "Guests can: Add songs"),
                (Role::Switch, "Guests can: Control playback"),
                (Role::Switch, "Guests can: Vote to skip"),
                (Role::Switch, "Lock the Jam"),
            ]
            .map(|(role, label)| labelled(nodes, role, label).is_some())
        };
        enter(&mut app, room("me", ""));
        assert_eq!(host_only(&draw(&ctx, &mut app)), [true; 6]);
        enter(&mut app, room("mia", ""));
        let nodes = draw(&ctx, &mut app);
        assert_eq!(host_only(&nodes), [false; 6]);
        assert!(labelled(&nodes, Role::Button, "Leave").is_some());

        // In the queue, a guest takes back only their own songs.
        app.jam.social.tab = Tab::Queue;
        let nodes = draw(&ctx, &mut app);
        assert!(labelled(&nodes, Role::Button, "Remove 1").is_some());
        assert!(labelled(&nodes, Role::Button, "Remove 2").is_none());
        app.backend.shutdown();
    }

    /// One click never ends the jam for everybody.
    #[test]
    fn ending_the_jam_asks_first() {
        let (ctx, mut app) = test_app("end");
        enter(&mut app, room("me", ""));
        let nodes = draw(&ctx, &mut app);
        let end = labelled(&nodes, Role::Button, "End for everyone").unwrap();
        click(&ctx, &mut app, end);
        assert!(app.actions.is_empty(), "{:?}", app.actions);
        let nodes = draw(&ctx, &mut app);
        let sure = labelled(&nodes, Role::Button, "Click again to end it").unwrap();
        click(&ctx, &mut app, sure);
        assert!(
            matches!(app.actions.as_slice(), [Action::Jam(JamAction::End)]),
            "{:?}",
            app.actions
        );
        app.backend.shutdown();
    }

    #[test]
    fn a_vote_is_cast_and_taken_back() {
        let (ctx, mut app) = test_app("vote");
        enter(&mut app, room("mia", ""));
        for (label, voted, wanted) in [
            ("Vote for 3, 0 votes", "q3", true),
            ("Vote for 2, 1 vote", "q2", false),
        ] {
            let nodes = draw(&ctx, &mut app);
            let vote = labelled(&nodes, Role::Button, label).expect(label);
            click(&ctx, &mut app, vote);
            assert!(
                matches!(
                    app.actions.as_slice(),
                    [Action::Jam(JamAction::Vote { key, on })] if key == voted && *on == wanted
                ),
                "{:?}",
                app.actions
            );
        }
        app.backend.shutdown();
    }

    /// The settled next song comes first, once, and takes no votes.
    #[test]
    fn the_settled_next_song_is_pinned_without_a_vote() {
        let (ctx, mut app) = test_app("next");
        let mut room = room("me", "");
        let play = room.play.as_mut().unwrap();
        play.next = Some(room.queue["q2"].song.clone());
        play.next_key = Some("q2".into());
        enter(&mut app, room);
        let nodes = draw(&ctx, &mut app);
        let shown = |label: &str| {
            nodes
                .iter()
                .filter(|node| node.value() == Some(label) || node.label() == Some(label))
                .count()
        };
        assert_eq!(shown("Up next"), 1);
        assert_eq!(shown("2"), 1);
        assert_eq!(shown("Vote for 2, 1 vote"), 0);
        assert_eq!(shown("Remove 2"), 0);
        assert_eq!(shown("Vote for 3, 0 votes"), 1);
        // With nothing else queued it stands alone.
        app.jam
            .room
            .as_mut()
            .unwrap()
            .queue
            .retain(|key, _| key == "q2");
        let nodes = draw(&ctx, &mut app);
        assert!(
            !nodes
                .iter()
                .any(|node| node.value() == Some("Nothing queued"))
        );
        app.backend.shutdown();
    }

    /// A person's next reaction takes the place of their last in the jam:
    /// both fly, each once, until they land.
    #[test]
    fn a_reaction_is_new_when_its_time_is() {
        let mut room = Room::default();
        let react = |room: &mut Room, emoji: &str, at: i64| {
            room.reactions.insert(
                "mia".into(),
                Reaction {
                    emoji: emoji.into(),
                    by: "mia".into(),
                    at,
                },
            );
        };
        let mut aloft = Vec::new();
        react(&mut room, REACTIONS[0], 1_000);
        take_off(&mut aloft, &room, 1_000);
        take_off(&mut aloft, &room, 1_100);
        assert_eq!(aloft.len(), 1);
        react(&mut room, REACTIONS[0], 1_500);
        take_off(&mut aloft, &room, 1_500);
        assert_eq!(aloft.len(), 2, "the same emoji again flies again");
        take_off(&mut aloft, &room, 1_000 + FLOAT_MS);
        assert_eq!(aloft.len(), 1);
        react(&mut room, "not an emoji", 9_000);
        take_off(&mut aloft, &room, 9_000);
        assert!(aloft.is_empty());
    }

    /// Everybody sees that the jam is locked.
    #[test]
    fn a_locked_jam_shows_its_lock() {
        let (ctx, mut app) = test_app("locked");
        for locked in [false, true] {
            let mut room = room("mia", "");
            room.meta.rules.locked = locked;
            enter(&mut app, room);
            let nodes = draw(&ctx, &mut app);
            let lock = nodes
                .iter()
                .any(|node| node.label() == Some("This Jam is locked. Nobody new can join."));
            assert_eq!(lock, locked);
        }
        app.backend.shutdown();
    }

    /// Whatever ended the last jam is said in words, and typing another
    /// code clears it.
    #[test]
    fn every_trouble_is_explained() {
        let (ctx, mut app) = test_app("trouble");
        for trouble in [
            Trouble::NoSuchJam,
            Trouble::Full,
            Trouble::Locked,
            Trouble::Removed,
            Trouble::Ended,
            Trouble::Refused,
            Trouble::Offline,
        ] {
            app.jam.trouble = Some(trouble);
            let text = trouble_text(app.locale, trouble);
            let nodes = draw(&ctx, &mut app);
            assert!(
                nodes.iter().any(|node| {
                    node.value() == Some(text.as_str()) || node.label() == Some(text.as_str())
                }),
                "{text}"
            );
        }
        app.backend.shutdown();
    }
}
