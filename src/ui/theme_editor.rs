//! The theme editor: a name and six colours, shown live on the whole app.

use egui::{Align, Layout, vec2};

use super::widgets;
use crate::app::App;
use crate::i18n::gettext;
use crate::theme;
use crate::theme_draft::Colours;

/// The dialog's body.
pub(super) fn body(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let locale = app.locale;
    let Some(draft) = &mut app.theme_draft else {
        return;
    };
    theme::text(
        ui,
        gettext(locale, "Your own theme"),
        theme::bold(20.0),
        palette.text,
    );
    ui.add_space(4.0);
    theme::text(
        ui,
        gettext(
            locale,
            "Spotimir changes as you pick, so you see it at once.",
        ),
        theme::regular(13.0),
        palette.secondary,
    );
    ui.add_space(14.0);
    widgets::labeled_field(
        ui,
        &palette,
        locale,
        &gettext(locale, "Name"),
        &mut draft.name,
        &gettext(locale, "My theme"),
        false,
    );
    ui.add_space(14.0);
    let Colours {
        window,
        panel,
        surface,
        text,
        secondary,
        accent,
    } = &mut draft.colours;
    for (label, colour) in [
        (gettext(locale, "Background"), window),
        (gettext(locale, "Side panels and player bar"), panel),
        (gettext(locale, "Cards and buttons"), surface),
        (gettext(locale, "Text"), text),
        (gettext(locale, "Quiet text"), secondary),
        (gettext(locale, "Accent"), accent),
    ] {
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 32.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                theme::text(ui, label.as_ref(), theme::medium(14.0), palette.text);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    egui::color_picker::color_edit_button_srgb(ui, colour)
                        .on_hover_text(label.as_ref());
                    let [r, g, b] = *colour;
                    theme::text(
                        ui,
                        format!("#{r:02x}{g:02x}{b:02x}"),
                        theme::regular(13.0),
                        palette.secondary,
                    );
                });
            },
        );
    }
    ui.add_space(8.0);
    let (note, colour) = if draft.colours.readable() {
        (
            gettext(
                locale,
                "To share it, send the file from Open themes folder. Friends drop it on Spotimir's window.",
            ),
            palette.secondary,
        )
    } else {
        (
            gettext(locale, "The text is hard to read on this background."),
            palette.warning,
        )
    };
    ui.add(
        egui::Label::new(
            egui::RichText::new(note)
                .font(theme::regular(12.5))
                .color(colour),
        )
        .wrap(),
    );
}
