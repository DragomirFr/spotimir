//! The app's side of Pulse, the visualiser that follows the beat.

use super::*;
use crate::pulse::{Look, SCENES, Wishes};

/// What can be asked of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PulseAction {
    /// Opens it over the window, or closes it.
    Toggle,
    /// Fills the screen, or goes back to the window.
    Fill,
    /// So many scenes on or back.
    Step(isize),
    /// Keeps the scene that shows, or lets them change again.
    Hold,
    /// The next colours.
    Colours,
}

impl App {
    /// The moment being heard, for whatever wants to move with the beat.
    pub fn beat(&mut self) -> crate::pulse::beat::Moment {
        let now = self.now_playing();
        let drums = self.demo_drums();
        let sounding = drums || self.visualizer_sounding(now.as_ref());
        let lag = self.visualizer_lag();
        self.pulse.listen(&self.winamp.tap, lag, sounding)
    }

    /// In a demo, plays drums into the visualisers.
    pub(super) fn demo_drums(&mut self) -> bool {
        #[cfg(feature = "demo")]
        if let Some((from, drums)) = &mut self.pulse.demo {
            let rate = crate::pulse::beat::RATE;
            let ahead = (from.elapsed().as_secs_f64() * rate) as usize + crate::vis::LAG;
            let ahead = ahead.min(drums.len());
            let given = self.pulse.demo_given.min(ahead);
            let sound: Vec<f64> = drums[given..ahead]
                .iter()
                .flat_map(|sample| [f64::from(*sample); 2])
                .collect();
            self.winamp.tap.push(&sound, 1.0);
            self.pulse.demo_given = ahead;
            return true;
        }
        false
    }

    /// The shape that draws the visualiser over `rect`, `light` of its full
    /// brightness; `None` when the graphics card can't.
    pub fn pulse_shape(
        &mut self,
        ctx: &egui::Context,
        rect: egui::Rect,
        light: f32,
    ) -> Option<egui::Shape> {
        if self.pulse.broken() {
            return None;
        }
        self.beat();
        let choices = self.settings.pulse.clone();
        let now = self.now_playing();
        let art = now.as_ref().and_then(|now| {
            let small = now.art_small.clone();
            small.or_else(|| now.art_url.clone())
        });
        // Asks for the cover's colours, if nobody has yet.
        self.tint_for(art.as_deref());
        let cover_colours = art
            .as_ref()
            .and_then(|art| self.art_palettes.get(art))
            .cloned()
            .unwrap_or_default();
        let [r, g, b, _] = self.palette.accent.to_array();
        let sharp = now.and_then(|now| now.art_url.or(now.art_small));
        let cover = sharp.and_then(|art| {
            self.pulse_covers
                .texture(ctx, self.backend.art(), &art)
                .map(|texture| texture.id())
        });
        let pace = match self.visualiser_fps().unwrap_or(30) {
            0 => 1.0 / self.visualiser_screen_hz().max(60) as f32,
            fps => 1.0 / fps as f32,
        };
        let frame = self.pulse.frame(
            &self.winamp.tap,
            self.visualizer_lag(),
            Wishes {
                bars: choices.bars,
                hold: choices.hold,
            },
            Look {
                colours: choices.colours.palette(&cover_colours, [r, g, b]),
                wild: f32::from(choices.wild) / 100.0,
                light,
                detail: match choices.detail {
                    0 => None,
                    percent => Some(f32::from(percent) / 100.0),
                },
                pace,
                cover,
            },
        );
        // Kept, so it starts there next time.
        self.settings.pulse.scene = SCENES[self.pulse.scene()].key.to_owned();
        Some(self.pulse.shape(rect, frame))
    }

    pub(super) fn pulse_action(&mut self, action: PulseAction, ctx: &egui::Context) {
        match action {
            PulseAction::Toggle => {
                if self.pulse.open {
                    self.close_pulse(ctx);
                } else if self.pulse.broken() {
                    self.toast(
                        gettext(
                            self.locale,
                            "This computer's graphics can't draw this visualizer.",
                        )
                        .into_owned(),
                    );
                } else {
                    self.pulse.open = true;
                    self.pulse.shown_since = Some(Instant::now());
                }
            }
            PulseAction::Fill => self.fill_with_pulse(!self.pulse.filled, ctx),
            PulseAction::Step(by) => self.pulse.step_scene(by),
            PulseAction::Hold => {
                self.settings.pulse.hold = !self.settings.pulse.hold;
                self.mark_settings_dirty();
            }
            PulseAction::Colours => {
                self.settings.pulse.colours = self.settings.pulse.colours.next();
                self.mark_settings_dirty();
            }
        }
        ctx.request_repaint();
    }

    pub(super) fn close_pulse(&mut self, ctx: &egui::Context) {
        if self.pulse.open {
            self.fill_with_pulse(false, ctx);
            self.pulse.open = false;
            // The scene it was left on.
            self.mark_settings_dirty();
        }
    }

    fn fill_with_pulse(&mut self, fill: bool, ctx: &egui::Context) {
        if fill == self.pulse.filled || (fill && !self.pulse.open) {
            return;
        }
        self.pulse.filled = fill;
        if fill {
            // A maximized window without a frame keeps clear of the taskbar
            // even in full screen, so it stops being one for the while.
            self.pulse.was_maximized = cfg!(windows)
                && ctx.input(|input| input.viewport().maximized.unwrap_or(false));
            if self.pulse.was_maximized {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
            }
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(fill));
        if !fill && std::mem::take(&mut self.pulse.was_maximized) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_opens_steps_and_closes() {
        let ctx = egui::Context::default();
        let mut app = crate::app::tests::test_app("pulse-actions");
        app.pulse_action(PulseAction::Fill, &ctx);
        assert!(!app.pulse.filled, "nothing to fill the screen with");
        app.pulse_action(PulseAction::Toggle, &ctx);
        assert!(app.pulse.open);
        let first = app.pulse.scene();
        app.pulse_action(PulseAction::Step(1), &ctx);
        assert_ne!(app.pulse.scene(), first);
        app.pulse_action(PulseAction::Hold, &ctx);
        assert!(app.settings.pulse.hold);
        app.pulse_action(PulseAction::Fill, &ctx);
        assert!(app.pulse.filled);
        app.pulse_action(PulseAction::Toggle, &ctx);
        assert!(!app.pulse.open && !app.pulse.filled);
    }

    #[test]
    fn opening_a_page_puts_it_away() {
        let ctx = egui::Context::default();
        let mut app = crate::app::tests::test_app("pulse-page");
        app.pulse_action(PulseAction::Toggle, &ctx);
        app.actions.push(Action::Open(Page::Home));
        app.apply_actions(&ctx);
        assert!(!app.pulse.open);
    }

    #[test]
    fn a_shape_comes_with_every_scene() {
        let ctx = egui::Context::default();
        let mut app = crate::app::tests::test_app("pulse-shape");
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 360.0));
        for at in 0..SCENES.len() {
            app.pulse.show_scene(at);
            assert!(app.pulse_shape(&ctx, rect, 1.0).is_some());
            assert_eq!(app.settings.pulse.scene, SCENES[at].key);
        }
    }
}
