//! Friends in the panel: who is here, their requests and invitations, and
//! the codes to find each other by.

use super::*;
use crate::jam::friends::{Do, Friend, Kind, Letter};

/// Requests and invitations that wait for an answer, above everything.
pub(super) fn letters(app: &mut App, ui: &mut egui::Ui) {
    let Some(friends) = app.jam.social.friends.take() else {
        return;
    };
    for letter in &friends.letters {
        if let Some(action) = letter_card(app, ui, letter) {
            app.actions.push(Action::Jam(action));
        }
        ui.add_space(8.0);
    }
    app.jam.social.friends = Some(friends);
}

fn letter_card(app: &App, ui: &mut egui::Ui, letter: &Letter) -> Option<JamAction> {
    let palette = app.palette;
    let locale = app.locale;
    let from = &letter.from;
    let (words, yes, does) = match (letter.kind, &letter.code) {
        (Kind::Invite, Some(code)) => (
            // Translators: {name} is a person.
            gettext(locale, "{name} invites you to a Jam"),
            gettext(locale, "Join"),
            JamAction::JoinFriend(code.clone()),
        ),
        (Kind::Request, _) => (
            // Translators: {name} is a person.
            gettext(locale, "{name} wants to be friends"),
            gettext(locale, "Accept"),
            JamAction::Friend(Do::Accept(from.clone())),
        ),
        _ => return None,
    };
    let mut action = None;
    card(&palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.add(
                fastframe_ui::Avatar::new()
                    .name(&letter.name)
                    .diameter(AVATAR),
            );
            let words = words.replace("{name}", &letter.name);
            paragraph(ui, &words, 13.5, palette.text);
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if theme::pill_button(ui, &palette, &yes, true).clicked() {
                action = Some(does);
            }
            if theme::soft_button(ui, &palette, None, &gettext(locale, "Not now"), false).clicked()
            {
                action = Some(JamAction::Friend(Do::Decline(from.clone())));
            }
            if letter.kind == Kind::Request
                && theme::soft_button(ui, &palette, None, &gettext(locale, "Block"), false)
                    .on_hover_text(gettext(locale, "They can't ask you again."))
                    .clicked()
            {
                action = Some(JamAction::Friend(Do::Block(from.clone())));
            }
        });
    });
    action
}

/// The friends, those here first, with the way to add more below. In a jam
/// they can be asked into it.
pub(super) fn list(app: &mut App, ui: &mut egui::Ui, room: Option<&Room>) {
    let palette = app.palette;
    let locale = app.locale;
    if room.is_none() {
        heading(ui, &palette, &gettext(locale, "Friends"));
        ui.add_space(6.0);
    }
    if !app.settings.jam_friends {
        paragraph(
            ui,
            &gettext(
                locale,
                "Keep the people you listen with. See when they're here, and ask them into a Jam with one click.",
            ),
            13.0,
            palette.secondary,
        );
        ui.add_space(8.0);
        let label = gettext(locale, "Get a friend code");
        if theme::soft_button(ui, &palette, Some(Icon::UserPlus), &label, false).clicked() {
            app.actions
                .push(Action::Jam(JamAction::Friend(Do::NewCode)));
        }
        ui.add_space(12.0);
        add_box(app, ui);
        return;
    }
    let friends = app.jam.social.friends.take();
    let now = app.jam_now();
    match friends.as_deref() {
        Some(friends) if friends.known => {
            let mut everyone: Vec<(&String, &Friend)> = friends.list.iter().collect();
            everyone.sort_by_key(|(uid, friend)| {
                (
                    !friend.here(now),
                    friend.waiting,
                    friend.name.to_lowercase(),
                    *uid,
                )
            });
            if everyone.is_empty() {
                paragraph(
                    ui,
                    &gettext(
                        locale,
                        "Nobody yet. Swap friend codes, or add people while you're in a Jam with them.",
                    ),
                    13.0,
                    palette.secondary,
                );
            }
            for (uid, friend) in everyone {
                let with_us = room.is_some_and(|room| {
                    core::live(room, now).iter().any(|(other, _)| other == uid)
                });
                if let Some(action) = row(app, ui, uid, friend, with_us, now) {
                    app.actions.push(Action::Jam(action));
                }
            }
            ui.add_space(14.0);
            my_code(app, ui, friends.code.as_deref());
        }
        _ => {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                theme::spinner(ui, 16.0, palette.accent);
                theme::text(
                    ui,
                    gettext(locale, "Looking for your friends…"),
                    theme::regular(13.0),
                    palette.secondary,
                );
            });
        }
    }
    app.jam.social.friends = friends;
    ui.add_space(12.0);
    add_box(app, ui);
    ui.add_space(12.0);
    let label = gettext(locale, "Show friends when I'm here");
    let tip = gettext(
        locale,
        "They see that Spotimir is open and can join the Jam you're in, unless it's locked.",
    );
    let mut shown = app.settings.friends_see_me;
    rule(ui, &palette, &label, &label, &tip, &mut shown);
    if shown != app.settings.friends_see_me {
        app.settings.friends_see_me = shown;
        app.actions.push(Action::SettingsChanged);
    }
}

/// One friend: whether they are here, and a button to join or invite them.
fn row(
    app: &App,
    ui: &mut egui::Ui,
    uid: &str,
    friend: &Friend,
    with_us: bool,
    now: i64,
) -> Option<JamAction> {
    let palette = app.palette;
    let locale = app.locale;
    let here = friend.here(now);
    let jam = friend
        .presence
        .as_ref()
        .filter(|_| here && !with_us)
        .and_then(|presence| presence.code.clone());
    // Asked by code, they are nameless until they answer.
    let name = if friend.name == "?" {
        gettext(locale, "New friend").into_owned()
    } else {
        friend.name.clone()
    };
    let mut action = None;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), PERSON), Sense::hover());
    let cy = rect.center().y;
    let avatar = Rect::from_min_size(
        pos2(rect.left() + 4.0, cy - AVATAR / 2.0),
        Vec2::splat(AVATAR),
    );
    ui.put(
        avatar,
        fastframe_ui::Avatar::new().name(&name).diameter(AVATAR),
    );
    if here {
        let dot = avatar.right_bottom() - vec2(4.0, 4.0);
        ui.painter().circle_filled(dot, 6.0, palette.panel);
        ui.painter().circle_filled(dot, 4.5, palette.accent);
    }
    let id = egui::Id::unique("jam-friend").with(uid);
    let cell = Rect::from_min_size(pos2(rect.right() - 30.0, cy - 15.0), Vec2::splat(30.0));
    let mut right = cell.left() - 6.0;
    let more = theme::icon_button_in_cell(
        ui,
        id,
        cell,
        Icon::Ellipsis,
        18.0,
        palette.secondary,
        palette.text,
        false,
        &gettext(locale, "Options for {name}").replace("{name}", &name),
    );
    fastframe_ui::Menu::new()
        .id(id.with("menu"))
        .show(&more, |menu| {
            let remove = gettext(locale, "Remove friend");
            if widgets::menu_item(menu, &palette, Some(Icon::CircleX), &remove) {
                action = Some(JamAction::Friend(Do::Remove(uid.to_owned())));
            }
            let block = gettext(locale, "Block");
            if widgets::menu_item(menu, &palette, Some(Icon::Lock), &block) {
                action = Some(JamAction::Friend(Do::Block(uid.to_owned())));
            }
        });
    let button = match (&jam, friend.waiting || with_us) {
        (Some(code), _) => Some((
            gettext(locale, "Join"),
            JamAction::JoinFriend(code.clone()),
        )),
        (None, false) => Some((gettext(locale, "Invite"), JamAction::Invite(uid.to_owned()))),
        (None, true) => None,
    };
    if let Some((label, does)) = button {
        let width = theme::soft_button_width(ui, &label);
        let place = Rect::from_min_max(pos2(right - width, cy - 15.0), pos2(right, cy + 15.0));
        let mut side = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(id.with("button"))
                .max_rect(place)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        if theme::soft_button(&mut side, &palette, None, &label, jam.is_some()).clicked() {
            action = Some(does);
        }
        right = place.left() - 6.0;
    }
    let state = if with_us {
        gettext(locale, "In this Jam")
    } else if friend.waiting {
        gettext(locale, "Hasn't answered yet")
    } else if jam.is_some() {
        gettext(locale, "In a Jam")
    } else if here {
        gettext(locale, "Here now")
    } else {
        gettext(locale, "Not here")
    };
    let words = Rect::from_min_max(
        pos2(avatar.right() + 10.0, cy - 18.0),
        pos2(right.max(avatar.right() + 40.0), cy + 18.0),
    );
    let mut text = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(id.with("words"))
            .max_rect(words)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    text.spacing_mut().item_spacing.y = 1.0;
    text.spacing_mut().interact_size.y = 0.0;
    theme::text(&mut text, name, theme::medium(13.5), palette.text);
    let ink = if jam.is_some() {
        palette.accent
    } else {
        palette.secondary
    };
    theme::text(&mut text, state, theme::regular(12.0), ink);
    action
}

/// One's own code, to give to others.
fn my_code(app: &mut App, ui: &mut egui::Ui, code: Option<&str>) {
    let palette = app.palette;
    let locale = app.locale;
    heading(ui, &palette, &gettext(locale, "Your friend code"));
    ui.add_space(4.0);
    let mut action = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if let Some(code) = code {
            theme::text(ui, group_code(code), theme::bold(18.0), palette.text);
            let copy = gettext(locale, "Copy friend code");
            if theme::icon_button(
                ui,
                Icon::Copy,
                17.0,
                palette.secondary,
                palette.text,
                &copy,
            )
            .clicked()
            {
                action = Some(JamAction::CopyFriendCode);
            }
        }
        let (label, tip) = if code.is_some() {
            (
                gettext(locale, "New code"),
                gettext(locale, "The old one stops working. Your friends stay."),
            )
        } else {
            (
                gettext(locale, "Get a code"),
                gettext(locale, "Whoever has it can ask to be your friend."),
            )
        };
        if theme::soft_button(ui, &palette, None, &label, false)
            .on_hover_text(tip)
            .clicked()
        {
            action = Some(JamAction::Friend(Do::NewCode));
        }
    });
    if let Some(action) = action {
        app.actions.push(Action::Jam(action));
    }
}

/// The box a friend's code goes in.
fn add_box(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let locale = app.locale;
    heading(ui, &palette, &gettext(locale, "Add a friend"));
    ui.add_space(6.0);
    let label = gettext(locale, "Add");
    let button = theme::soft_button_width(ui, &label) + 12.0;
    let mut add = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let width = (ui.available_width() - button - 8.0 - 24.0 - FIELD_SLACK).max(60.0);
        let field = field_frame(&palette)
            .show(ui, |ui| {
                widgets::text_edit(
                    ui,
                    locale,
                    egui::TextEdit::singleline(&mut app.jam.social.friend_draft)
                        .id(egui::Id::unique("jam-friend-code"))
                        .char_limit(16)
                        .hint_text(
                            egui::RichText::new(gettext(locale, "Their friend code"))
                                .color(palette.dim),
                        )
                        .font(theme::medium(14.0))
                        .text_color(palette.text)
                        .frame(Frame::NONE)
                        .desired_width(width),
                )
            })
            .inner;
        label_field(ui, &field, &gettext(locale, "Friend code"));
        let whole = tidy_code(&app.jam.social.friend_draft).len() == CODE_LETTERS;
        let entered = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        let clicked = ui
            .add_enabled_ui(whole, |ui| {
                theme::soft_button(ui, &palette, None, &label, false)
            })
            .inner
            .clicked();
        add = whole && (clicked || entered);
    });
    if add {
        let code = tidy_code(&std::mem::take(&mut app.jam.social.friend_draft));
        app.actions
            .push(Action::Jam(JamAction::Friend(Do::AskByCode(code))));
    }
}
