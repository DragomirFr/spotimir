//! Spotimir's own settings: what it adds to Spotifast.

use super::*;

/// The section, if the search matches it; whether it was shown.
pub(super) fn show(app: &mut App, ui: &mut egui::Ui, needle: &str, changed: &mut bool) -> bool {
    let palette = app.palette;
    let locale = app.locale;
    let title = gettext(locale, "Spotimir extras");
    let shortcuts = crate::hotkeys::SHORTCUTS
        .iter()
        .map(|(keys, what)| format!("{keys} {}", gettext(locale, what).to_lowercase()))
        .collect::<Vec<_>>()
        .join(", ");
    // Jam and exact listening along need the database this build knows.
    let online = crate::jam::Config::load().is_some() || app.offline;
    let rows = [
        RowText::new(
            gettext(locale, "Shortcuts in other apps"),
            format!("{shortcuts}."),
        )
        .when(cfg!(windows)),
        RowText::new(
            gettext(locale, "Discord status"),
            gettext(
                locale,
                "Show the song you're playing on your Discord profile while Discord is open.",
            ),
        )
        .when(crate::discord::APPLICATION_ID.is_some()),
        RowText::new(
            "Last.fm".to_owned(),
            match &app.settings.lastfm {
                Some(session) => gettext(
                    locale,
                    "Scrobbling to {user}. Songs count after 30 seconds.",
                )
                .replace("{user}", &session.user),
                None => gettext(
                    locale,
                    "Add every song you play here to your Last.fm profile.",
                )
                .into_owned(),
            },
        )
        .when(crate::lastfm::available()),
        RowText::new(
            gettext(locale, "Alarm"),
            gettext(
                locale,
                "Start a playlist at this time every day. Spotimir must be running, in the tray is enough, and the computer awake.",
            ),
        ),
        RowText::new(
            gettext(locale, "Desktop lyrics"),
            gettext(
                locale,
                "Float the line being sung over your other windows. Drag it anywhere. It closes with Spotimir's window, but stays while that is minimized.",
            ),
        ),
        RowText::new(
            gettext(locale, "Lock desktop lyrics"),
            gettext(
                locale,
                "Clicks go through the lyrics to the window behind, and they stay where they are.",
            ),
        ),
        RowText::new(
            gettext(locale, "Screensaver"),
            gettext(
                locale,
                "The cover, a clock and the visualizer, full screen, when music plays in Spotimir's window and nobody touches the computer for a while. Any key or mouse movement ends it.",
            ),
        )
        .when(cfg!(windows)),
        RowText::new(
            gettext(locale, "Jam"),
            gettext(
                locale,
                "Hear the same song at the same moment as your friends, with one queue you all share and vote on. Its button is in the player bar.",
            ),
        )
        .when(online),
        RowText::new(
            gettext(locale, "Your name in Jams"),
            gettext(locale, "What the others in a Jam see."),
        )
        .when(online && app.settings.jam),
        RowText::new(
            gettext(locale, "Join button on Discord"),
            gettext(
                locale,
                "While you host a Jam, anyone who sees your Discord status can join it. Needs Discord status.",
            ),
        )
        .when(online && app.settings.jam && crate::discord::APPLICATION_ID.is_some()),
        RowText::new(
            gettext(locale, "Listen along"),
            gettext(
                locale,
                "Show a Listen along button beside friends in Listening activity. It plays here what they play, and a friend who shares from Spotimir sees your name.",
            ),
        ),
        RowText::new(
            gettext(locale, "Let friends listen along with you"),
            gettext(
                locale,
                "Your friends hear what you play more in step with you. While this is on, anybody who knows your Spotify user name can follow what you play.",
            ),
        )
        .when(online),
        RowText::new(
            gettext(locale, "Friends"),
            gettext(
                locale,
                "Keep a list of the people you listen with, in the Jam panel. When this is off they see you as away, and their invitations wait.",
            ),
        )
        .when(online && app.settings.jam),
        RowText::new(
            gettext(locale, "Show friends when I'm here"),
            gettext(
                locale,
                "They see that Spotimir is open and can join the Jam you're in, unless it's locked.",
            ),
        )
        .when(online && app.settings.jam && app.settings.jam_friends),
    ];
    if !section_matches(needle, &title, &rows) {
        return false;
    }
    section(ui, &palette, &title, |ui| {
        filtered_row(ui, &palette, needle, &title, &rows[4], |ui| {
            let label = rows[4].title.clone();
            if widgets::switch(ui, &palette, &label, &mut app.settings.desktop_lyrics).changed() {
                // Turned on again, it starts back at the foot of the screen,
                // so it can't be lost on a display that is gone.
                app.settings.desktop_lyrics_position = None;
                *changed = true;
            }
        });
        filtered_row(ui, &palette, needle, &title, &rows[5], |ui| {
            let label = rows[5].title.clone();
            if widgets::switch(
                ui,
                &palette,
                &label,
                &mut app.settings.desktop_lyrics_locked,
            )
            .changed()
            {
                *changed = true;
            }
        });
        if cfg!(windows) {
            filtered_row(ui, &palette, needle, &title, &rows[6], |ui| {
                *changed |= screensaver_controls(app, ui);
            });
        }
        filtered_row(ui, &palette, needle, &title, &rows[7], |ui| {
            let label = rows[7].title.clone();
            *changed |= widgets::switch(ui, &palette, &label, &mut app.settings.jam).changed();
        });
        filtered_row(ui, &palette, needle, &title, &rows[8], |ui| {
            crate::ui::jam::name_edit(app, ui, "settings-jam-name", 180.0);
        });
        filtered_row(ui, &palette, needle, &title, &rows[9], |ui| {
            let label = rows[9].title.clone();
            *changed |=
                widgets::switch(ui, &palette, &label, &mut app.settings.discord_join).changed();
        });
        filtered_row(ui, &palette, needle, &title, &rows[10], |ui| {
            let label = rows[10].title.clone();
            *changed |=
                widgets::switch(ui, &palette, &label, &mut app.settings.listen_along).changed();
        });
        filtered_row(ui, &palette, needle, &title, &rows[11], |ui| {
            let label = rows[11].title.clone();
            *changed |=
                widgets::switch(ui, &palette, &label, &mut app.settings.share_listening).changed();
        });
        filtered_row(ui, &palette, needle, &title, &rows[12], |ui| {
            let label = rows[12].title.clone();
            *changed |=
                widgets::switch(ui, &palette, &label, &mut app.settings.jam_friends).changed();
        });
        filtered_row(ui, &palette, needle, &title, &rows[13], |ui| {
            let label = rows[13].title.clone();
            *changed |=
                widgets::switch(ui, &palette, &label, &mut app.settings.friends_see_me).changed();
        });
        if cfg!(windows) {
            filtered_row(ui, &palette, needle, &title, &rows[0], |ui| {
                let label = rows[0].title.clone();
                if widgets::switch(ui, &palette, &label, &mut app.settings.global_shortcuts)
                    .changed()
                {
                    *changed = true;
                }
            });
        }
        if crate::discord::APPLICATION_ID.is_some() {
            filtered_row(ui, &palette, needle, &title, &rows[1], |ui| {
                let label = rows[1].title.clone();
                if widgets::switch(ui, &palette, &label, &mut app.settings.discord_status).changed()
                {
                    *changed = true;
                }
            });
        }
        if crate::lastfm::available() {
            filtered_row(ui, &palette, needle, &title, &rows[2], |ui| {
                lastfm_controls(app, ui, changed);
            });
        }
        filtered_row_sized(ui, &palette, needle, &title, &rows[3], 330.0, |ui| {
            if alarm_controls(app, ui) {
                *changed = true;
            }
        });
    });
    true
}

/// When the screensaver starts, and a button to see it now.
fn screensaver_controls(app: &mut App, ui: &mut egui::Ui) -> bool {
    let palette = app.palette;
    let locale = app.locale;
    let label = |minutes: u32| match minutes {
        0 => gettext(locale, "Off").into_owned(),
        minutes => {
            gettext(locale, "After {minutes} min").replace("{minutes}", &minutes.to_string())
        }
    };
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if theme::soft_button(ui, &palette, None, &gettext(locale, "Start now"), false).clicked() {
            app.actions.push(Action::StartScreensaver);
        }
        egui::ComboBox::from_id_salt("screensaver")
            .selected_text(label(app.settings.screensaver_minutes))
            .width(120.0)
            .show_ui(ui, |ui| {
                for minutes in [0, 2, 5, 10, 30] {
                    changed |= ui
                        .selectable_value(
                            &mut app.settings.screensaver_minutes,
                            minutes,
                            label(minutes),
                        )
                        .changed();
                }
            });
    });
    changed
}

/// Connect or disconnect Last.fm.
fn lastfm_controls(app: &mut App, ui: &mut egui::Ui, changed: &mut bool) {
    let palette = app.palette;
    let locale = app.locale;
    if app.settings.lastfm.is_some() {
        if theme::soft_button(ui, &palette, None, &gettext(locale, "Disconnect"), false).clicked() {
            app.settings.lastfm = None;
            *changed = true;
        }
        return;
    }
    let state = app
        .lastfm_connecting
        .lock()
        .map(|state| state.clone())
        .unwrap_or_default();
    ui.horizontal(|ui| {
        match &state {
            crate::lastfm::Connecting::Waiting => {
                theme::text(
                    ui,
                    gettext(locale, "Approve Spotimir in your browser…"),
                    theme::regular(13.0),
                    palette.secondary,
                );
            }
            crate::lastfm::Connecting::Failed(error) => {
                theme::text(ui, error.as_str(), theme::regular(12.5), palette.danger);
            }
            _ => {}
        }
        if !matches!(state, crate::lastfm::Connecting::Waiting)
            && theme::soft_button(ui, &palette, None, &gettext(locale, "Connect"), false).clicked()
        {
            app.connect_lastfm(ui.ctx());
        }
    });
}

/// The alarm's switch, time and playlist; whether any changed.
fn alarm_controls(app: &mut App, ui: &mut egui::Ui) -> bool {
    let palette = app.palette;
    let locale = app.locale;
    let mut changed = false;
    let playlists: Vec<(String, String)> = app
        .library
        .playlists
        .get()
        .map(|list| {
            list.iter()
                .map(|p| (p.uri.clone(), p.name.clone()))
                .collect()
        })
        .unwrap_or_default();
    let alarm = &mut app.settings.alarm;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let label = gettext(locale, "Alarm");
        changed |= widgets::switch(ui, &palette, &label, &mut alarm.on).changed();
        // The row lays out right to left, so the minute goes in first to
        // read as hour : minute.
        fn time(
            ui: &mut egui::Ui,
            locale: crate::i18n::Locale,
            value: &mut u8,
            most: u8,
            name: &'static str,
        ) -> bool {
            ui.add(
                egui::DragValue::new(value)
                    .range(0..=most)
                    .custom_formatter(|value: f64, _| format!("{value:02.0}")),
            )
            .on_hover_text(gettext(locale, name))
            .changed()
        }
        let rtl = ui.layout().main_dir() == egui::Direction::RightToLeft;
        let (first, first_most, first_name, second, second_most, second_name) = if rtl {
            (&mut alarm.minute, 59, "Minute", &mut alarm.hour, 23, "Hour")
        } else {
            (&mut alarm.hour, 23, "Hour", &mut alarm.minute, 59, "Minute")
        };
        changed |= time(ui, locale, first, first_most, first_name);
        ui.label(":");
        changed |= time(ui, locale, second, second_most, second_name);
        let none = gettext(locale, "Choose a playlist");
        let selected = alarm
            .name
            .clone()
            .unwrap_or_else(|| none.clone().into_owned());
        egui::ComboBox::from_id_salt("alarm-playlist")
            .selected_text(selected)
            .width(150.0)
            .show_ui(ui, |ui| {
                if playlists.is_empty() {
                    ui.label(gettext(locale, "Your playlists are still loading."));
                }
                for (uri, name) in &playlists {
                    let chosen = alarm.uri.as_deref() == Some(uri.as_str());
                    if ui.selectable_label(chosen, name).clicked() && !chosen {
                        alarm.uri = Some(uri.clone());
                        alarm.name = Some(name.clone());
                        // Choosing what to wake to means wanting to.
                        alarm.on = true;
                        changed = true;
                    }
                }
            });
    });
    changed
}
