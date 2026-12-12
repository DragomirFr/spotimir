//! Colour emoji in every text, in the platform's own style.
//!
//! fastframe-emoji finds the platform's colour emoji font (Apple Color Emoji,
//! Segoe UI Emoji, the desktop's font on Linux) and its egui plugin, added
//! in [`crate::theme::install`], paints each emoji's picture over the
//! monochrome glyph egui laid out. Layout, truncation and right-to-left
//! reordering stay egui's own.
//!
//! The bundled Noto Color Emoji draws what that font lacks: the country flags
//! Windows leaves out, emoji newer than the system, and all of them on a Linux
//! desktop with no colour emoji font.

/// Noto Color Emoji as vector outlines, half the size of its bitmaps.
const NOTO_COLOR: &[u8] = include_bytes!("../assets/fonts/NotoColorEmoji-COLRv1.ttf");

/// Chooses the platform's emoji font and starts finding it off this thread.
/// `synchronous` draws each picture in the frame that first shows it, for
/// demo captures that must show every emoji in their first frame.
pub fn install(synchronous: bool) {
    fastframe_emoji::EmojiSetup::default()
        .system(true)
        .bundled(NOTO_COLOR)
        .synchronous(synchronous)
        .install();
    std::thread::spawn(fastframe_emoji::warm_up);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever the system has, the bundled font draws flags, skin tones,
    /// families, keycaps and recent emoji, each as a picture of its own.
    #[test]
    fn the_bundled_font_draws_what_windows_leaves_out() {
        let emoji = fastframe_emoji::EmojiSetup::default()
            .system(false)
            .bundled(NOTO_COLOR)
            .load();
        let mut seen = Vec::new();
        for text in ["🇷🇴", "🇮🇹", "👍🏽", "👨‍👩‍👧", "#️⃣", "🫩", "🔥", "❤️"]
        {
            let picture = emoji
                .render(text, 48)
                .unwrap_or_else(|| panic!("{text} has no picture"));
            assert!(!seen.contains(&picture), "{text} looks like another");
            seen.push(picture);
        }
    }
}
