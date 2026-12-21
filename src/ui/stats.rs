//! Your stats: a Wrapped of your own, for any stretch of time.

use egui::{Rect, Sense, Vec2, pos2, vec2};

use crate::app::App;
use crate::i18n::{gettext, ngettext};
use crate::model::Action;
use crate::stats::{Period, Ranked};
use crate::theme::{self, Icon};

use super::widgets;

const COVER: f32 = 40.0;

/// The dialog's body.
pub(super) fn body(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let locale = app.locale;
    theme::text(
        ui,
        gettext(locale, "Your stats"),
        theme::bold(22.0),
        palette.text,
    );
    ui.add_space(4.0);
    theme::text(
        ui,
        gettext(
            locale,
            "What you played in Spotimir, counted on this computer.",
        ),
        theme::regular(13.0),
        palette.secondary,
    );
    ui.add_space(10.0);
    let labels: Vec<(Period, String)> = Period::ALL
        .iter()
        .map(|period| (*period, gettext(locale, period.label()).into_owned()))
        .collect();
    let options: Vec<(Period, &str)> = labels
        .iter()
        .map(|(period, label)| (*period, label.as_str()))
        .collect();
    if let Some(period) = widgets::chips(ui, &palette, &options, app.stats_period) {
        app.stats_period = period;
    }
    ui.add_space(12.0);
    let path = app.dirs.stats_file();
    let Some(listens) = app.stats.get(ui.ctx(), &path, false) else {
        theme::text(
            ui,
            gettext(locale, "Counting…"),
            theme::regular(14.0),
            palette.secondary,
        );
        return;
    };
    let now = jiff::Timestamp::now().as_second();
    let summary = crate::stats::summarize(&listens, app.stats_period, now, 5);
    if summary.plays == 0 {
        widgets::empty_state(
            ui,
            &palette,
            Icon::TrendingUp,
            &gettext(locale, "Nothing counted yet"),
            &gettext(
                locale,
                "Songs count once you've listened for 30 seconds, or half of a shorter song.",
            ),
        );
        return;
    }
    // The headline numbers.
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let minutes = summary.minutes.to_string();
        let plays = summary.plays.to_string();
        let hour = summary
            .busiest_hour
            .map(|hour| format!("{hour:02}:00"))
            .unwrap_or_default();
        for (value, label) in [
            (minutes.as_str(), gettext(locale, "minutes")),
            (
                plays.as_str(),
                ngettext(locale, "song played", "songs played", summary.plays.into()),
            ),
            (hour.as_str(), gettext(locale, "busiest hour")),
        ] {
            tile(ui, app, value, &label);
        }
    });
    let room = ui.clip_rect().bottom() - ui.cursor().top() - 1.0;
    egui::ScrollArea::vertical()
        .max_height(room.max(160.0))
        .auto_shrink([false, true])
        .show(ui, |ui| {
            list(app, ui, &gettext(locale, "Top songs"), &summary.songs, true);
            list(
                app,
                ui,
                &gettext(locale, "Top artists"),
                &summary.artists,
                false,
            );
            list(
                app,
                ui,
                &gettext(locale, "Top albums"),
                &summary.albums,
                false,
            );
        });
}

fn tile(ui: &mut egui::Ui, app: &App, value: &str, label: &str) {
    let palette = app.palette;
    let width = (ui.available_width() - 20.0) / 3.0;
    let width = width.max(100.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, 64.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, theme::RADIUS, palette.surface_hover);
    ui.painter().text(
        pos2(rect.left() + 12.0, rect.top() + 10.0),
        egui::Align2::LEFT_TOP,
        value,
        theme::bold(22.0),
        palette.accent,
    );
    ui.painter().text(
        pos2(rect.left() + 12.0, rect.bottom() - 10.0),
        egui::Align2::LEFT_BOTTOM,
        label,
        theme::regular(12.5),
        palette.secondary,
    );
}

fn list(app: &mut App, ui: &mut egui::Ui, title: &str, items: &[Ranked], playable: bool) {
    let palette = app.palette;
    let locale = app.locale;
    ui.add_space(14.0);
    theme::text(ui, title, theme::bold(16.0), palette.text);
    ui.add_space(6.0);
    for (index, item) in items.iter().enumerate() {
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), COVER + 8.0), Sense::click());
        if response.hovered() && playable {
            ui.painter()
                .rect_filled(rect, theme::RADIUS_SMALL, palette.surface_hover);
        }
        let mut x = rect.left() + 4.0;
        ui.painter().text(
            pos2(x + 8.0, rect.center().y),
            egui::Align2::CENTER_CENTER,
            (index + 1).to_string(),
            theme::semibold(14.0),
            palette.secondary,
        );
        x += 22.0;
        if item.art.is_some() {
            let cover =
                Rect::from_min_size(pos2(x, rect.center().y - COVER / 2.0), Vec2::splat(COVER));
            widgets::paint_cover(
                ui,
                &palette,
                item.art.as_deref(),
                cover,
                6.0,
                Icon::Music,
                Some(app.backend.art()),
            );
            x += COVER + 10.0;
        }
        let text_right = rect.right() - 90.0;
        let name = widgets::ellipsized(
            ui,
            &item.name,
            theme::semibold(14.0),
            palette.text,
            text_right - x,
            1,
        );
        let detail_shown = !item.detail.is_empty();
        let name_y = if detail_shown {
            rect.center().y - 17.0
        } else {
            rect.center().y - 9.0
        };
        ui.painter().galley(pos2(x, name_y), name, palette.text);
        if detail_shown {
            let detail = widgets::ellipsized(
                ui,
                &item.detail,
                theme::regular(12.5),
                palette.secondary,
                text_right - x,
                1,
            );
            ui.painter()
                .galley(pos2(x, rect.center().y + 2.0), detail, palette.secondary);
        }
        ui.painter().text(
            pos2(rect.right() - 6.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            ngettext(locale, "{count} play", "{count} plays", item.plays.into())
                .replace("{count}", &item.plays.to_string()),
            theme::regular(12.5),
            palette.secondary,
        );
        if playable && response.clicked() && !item.uri.is_empty() {
            app.actions.push(Action::PlayContext {
                uri: item.uri.clone(),
                offset_uri: None,
                offset_index: None,
            });
        }
    }
}
