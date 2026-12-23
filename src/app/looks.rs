//! The app's side of the ready-made themes and the background picture.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use super::*;
use crate::looks::Behind;

/// What can be asked of the app's looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LooksAction {
    /// Asks for a picture, and shows it behind the app.
    ChoosePicture,
}

/// A picture being chosen: its name in the backgrounds folder, or why not.
/// `None` when nobody chose one.
pub(super) type Choosing = Receiver<Option<Result<String, String>>>;

impl App {
    pub fn backgrounds_folder(&self) -> PathBuf {
        self.dirs.config.join("backgrounds")
    }

    /// Pulse as the app's background; `None` when it can't be drawn or
    /// nothing plays here for it to follow.
    pub fn pulse_backdrop(
        &mut self,
        ctx: &egui::Context,
        rect: egui::Rect,
    ) -> Option<egui::Shape> {
        self.visualizers_available()
            .then(|| self.pulse_shape(ctx, rect, 0.7))
            .flatten()
    }

    pub(super) fn looks_action(&mut self, action: LooksAction, ctx: &egui::Context) {
        match action {
            LooksAction::ChoosePicture => {
                if self.offline || self.choosing_picture.is_some() {
                    return;
                }
                let chosen = rfd::AsyncFileDialog::new()
                    .set_title("Choose a background picture")
                    .add_filter("Pictures", &["jpg", "jpeg", "png", "webp", "bmp", "gif"])
                    .pick_file();
                let (sender, receiver) = channel();
                self.choosing_picture = Some(receiver);
                let (folder, ctx) = (self.backgrounds_folder(), ctx.clone());
                let _ = std::thread::Builder::new()
                    .name("background".into())
                    .spawn(move || {
                        let chosen = tokio::runtime::Builder::new_current_thread()
                            .build()
                            .ok()
                            .and_then(|runtime| runtime.block_on(chosen));
                        let kept = chosen.map(|file| crate::wallpaper::keep(file.path(), &folder));
                        let _ = sender.send(kept);
                        ctx.request_repaint();
                    });
            }
        }
    }

    /// Takes the picture that was chosen, and keeps the corners the theme's
    /// or the listener's own.
    pub(super) fn sync_looks(&mut self, ctx: &egui::Context) {
        let corners = match self.settings.looks.corners {
            crate::looks::Corners::Theme => {
                crate::ready_themes::corners(self.settings.custom_theme.as_deref())
            }
            own => own,
        };
        if theme::set_corners(corners) {
            theme::apply(ctx, &self.palette);
            crate::motion::apply(ctx, self.motion.reduced());
        }
        let Some(choosing) = &self.choosing_picture else {
            return;
        };
        match choosing.try_recv() {
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Ok(Some(Ok(file))) => {
                self.settings.looks.picture = Some(file);
                self.settings.looks.behind = Behind::Picture;
                self.mark_settings_dirty();
            }
            Ok(Some(Err(error))) => {
                log::warn!("the background picture could not be used: {error}");
                self.toast_error(
                    gettext(self.locale, "That picture could not be opened.").into_owned(),
                );
            }
            Ok(None) | Err(_) => {}
        }
        self.choosing_picture = None;
        // Without a picture there is nothing to show.
        if self.settings.looks.behind == Behind::Picture && self.settings.looks.picture.is_none() {
            self.settings.looks.behind = Behind::Nothing;
            self.mark_settings_dirty();
        }
    }

    /// Wears the gallery's theme `index`, as it was changed if it was.
    pub(super) fn wear_ready_theme(&mut self, index: usize, ctx: &egui::Context) {
        let Some(ready) = crate::ready_themes::READY.get(index) else {
            return;
        };
        let file = ready.file();
        if let Some(theme) = self.custom_themes.find(&file).cloned() {
            self.wear_theme(theme, ctx);
            return;
        }
        self.wear_new_theme(file, ready.palette(), ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ready_theme_is_worn_with_its_corners_and_can_be_edited() {
        let mut app = super::super::tests::test_app("ready-theme");
        let ctx = egui::Context::default();
        app.settings.pure_black = true;
        app.wear_ready_theme(0, &ctx);
        let ready = &crate::ready_themes::READY[0];
        assert_eq!(app.settings.custom_theme, Some(ready.file()));
        assert!(!app.settings.pure_black, "nothing is laid over it");
        app.apply_theme(&ctx);
        assert_eq!(app.palette, ready.palette());
        app.edit_theme();
        assert_eq!(app.theme_draft.as_ref().unwrap().name, ready.name);
        app.wear_ready_theme(usize::MAX, &ctx);
        assert_eq!(app.settings.custom_theme, Some(ready.file()));
    }

    #[test]
    fn closing_the_file_dialog_leaves_no_empty_background() {
        let mut app = super::super::tests::test_app("background");
        let ctx = egui::Context::default();
        let (sender, receiver) = channel();
        app.choosing_picture = Some(receiver);
        app.settings.looks.behind = Behind::Picture;
        app.sync_looks(&ctx);
        assert_eq!(app.settings.looks.behind, Behind::Picture, "still choosing");
        sender.send(None).unwrap();
        app.sync_looks(&ctx);
        assert_eq!(app.settings.looks.behind, Behind::Nothing);

        let (sender, receiver) = channel();
        app.choosing_picture = Some(receiver);
        sender.send(Some(Ok("picture-1.jpg".into()))).unwrap();
        app.sync_looks(&ctx);
        assert_eq!(app.settings.looks.behind, Behind::Picture);
        assert_eq!(app.settings.looks.picture.as_deref(), Some("picture-1.jpg"));
    }
}
