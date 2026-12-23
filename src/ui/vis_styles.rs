//! More styles for the player bar's visualizer, those that keep the beat.

use egui::{Color32, Rect, pos2, vec2};

use super::player_bar::{grouped, shaded, swept};
use crate::pulse::beat::Moment;
use crate::settings::PlayerBarVis;

/// What a style draws from.
pub(super) struct Sound<'a> {
    pub levels: &'a [f32],
    pub moment: &'a Moment,
    /// Seconds, moving on only while something sounds.
    pub time: f32,
    pub colours: &'a [Color32],
    pub strength: f32,
}

/// The same number between 0 and 1 for the same two.
fn chance(a: usize, b: usize) -> f32 {
    let mut x = (a as u32).wrapping_mul(0x9E37_79B1) ^ (b as u32).wrapping_mul(0x85EB_CA77);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297A_2D39);
    x ^= x >> 15;
    (x & 0xffff) as f32 / 65535.0
}

/// `levels` leaning on their neighbours, `count` of them.
fn smooth(levels: &[f32], count: usize) -> Vec<f32> {
    let last = levels.len().saturating_sub(1) as f32;
    (0..count)
        .map(|index| {
            let place = index as f32 / (count - 1).max(1) as f32 * last;
            let sum: f32 = (-2..=2)
                .map(|near: i32| {
                    let at = (place + near as f32 * 0.8).clamp(0.0, last);
                    let low = at as usize;
                    let next = levels[(low + 1).min(levels.len() - 1)];
                    levels[low] + (next - levels[low]) * at.fract()
                })
                .sum();
            sum / 5.0
        })
        .collect()
}

pub(super) fn draw(mode: PlayerBarVis, painter: &egui::Painter, rect: Rect, sound: &Sound<'_>) {
    if sound.levels.is_empty() {
        return;
    }
    match mode {
        PlayerBarVis::Ribbons => ribbons(painter, rect, sound),
        PlayerBarVis::Neon => neon(painter, rect, sound),
        PlayerBarVis::Piano => piano(painter, rect, sound),
        PlayerBarVis::Embers => embers(painter, rect, sound),
        PlayerBarVis::Rain => rain(painter, rect, sound),
        PlayerBarVis::Ripples => ripples(painter, rect, sound),
        PlayerBarVis::Skyline => skyline(painter, rect, sound),
        PlayerBarVis::Comet => comet(painter, rect, sound),
        _ => {}
    }
}

/// Three bands of silk, each as wide as its part of the sound is loud.
fn ribbons(painter: &egui::Painter, rect: Rect, sound: &Sound<'_>) {
    const POINTS: usize = 72;
    let moment = sound.moment;
    for (index, level) in [moment.bass, moment.mid, moment.high].into_iter().enumerate() {
        let own = index as f32;
        let mut mesh = egui::Mesh::default();
        for point in 0..POINTS {
            let x = point as f32 / (POINTS - 1) as f32;
            let sway = (x * (5.0 + own * 2.1) + sound.time * (0.9 + own * 0.35) + own * 2.0).sin()
                * 0.62
                + (x * (11.0 - own) - sound.time * 1.3 + own).sin() * 0.38;
            // Thin at both ends and where it turns over.
            let ends = (x * std::f32::consts::PI).sin().sqrt();
            let twist = 0.35
                + 0.65 * (x * (7.0 + own * 3.0) - sound.time * 0.7 + own * 4.0).sin().abs();
            let half = rect.height() * (0.03 + 0.26 * level) * ends * twist;
            let y = rect.center().y + sway * rect.height() * (0.10 + 0.24 * level) * ends;
            let colour = swept(sound.colours, (own * 0.4 + x * 0.35).min(1.0));
            let at = rect.left() + x * rect.width();
            mesh.colored_vertex(
                pos2(at, y - half),
                colour.gamma_multiply(0.42 * sound.strength),
            );
            mesh.colored_vertex(
                pos2(at, y + half),
                colour.gamma_multiply(0.07 * sound.strength),
            );
            if point > 0 {
                let base = point as u32 * 2;
                mesh.add_triangle(base - 2, base - 1, base);
                mesh.add_triangle(base - 1, base + 1, base);
            }
        }
        painter.add(egui::Shape::mesh(mesh));
    }
}

/// The outline of the spectrum in glowing glass, mirrored about the middle.
fn neon(painter: &egui::Painter, rect: Rect, sound: &Sound<'_>) {
    const POINTS: usize = 90;
    let levels = smooth(sound.levels, POINTS);
    let flicker = 0.75 + 0.45 * sound.moment.kick;
    for side in [-1.0, 1.0] {
        let line: Vec<_> = levels
            .iter()
            .enumerate()
            .map(|(index, level)| {
                pos2(
                    rect.left() + rect.width() * index as f32 / (POINTS - 1) as f32,
                    rect.center().y + side * (2.0 + level * rect.height() * 0.44),
                )
            })
            .collect();
        for (width, alpha) in [(10.0, 0.05), (5.0, 0.13), (1.6, 0.85)] {
            for (index, pair) in line.windows(2).enumerate() {
                let colour = swept(sound.colours, index as f32 / (POINTS - 1) as f32);
                let light = (alpha * sound.strength * flicker).min(1.0);
                painter.line_segment(
                    [pair[0], pair[1]],
                    egui::Stroke::new(width, colour.gamma_multiply(light)),
                );
            }
        }
    }
}

/// Keys along the foot, with a beam above each that sounds.
fn piano(painter: &egui::Painter, rect: Rect, sound: &Sound<'_>) {
    let count = ((rect.width() / 24.0) as usize).clamp(7, 84);
    let slot = rect.width() / count as f32;
    let keys = rect.height() * 0.30;
    let levels = grouped(sound.levels, count);
    let mut mesh = egui::Mesh::default();
    for (index, level) in levels.iter().enumerate() {
        // Struck only when it stands out from the keys beside it.
        let near = &levels[index.saturating_sub(2)..(index + 3).min(count)];
        let usual = near.iter().sum::<f32>() / near.len() as f32;
        let struck = ((level - usual * 0.75) * 2.6).clamp(0.0, 1.0) * level.sqrt();
        let colour = swept(sound.colours, index as f32 / (count - 1) as f32);
        let left = rect.left() + index as f32 * slot;
        let sunk = struck * 3.0;
        let key = Rect::from_min_max(
            pos2(left + 1.0, rect.bottom() - keys + sunk),
            pos2(left + slot - 1.0, rect.bottom()),
        );
        let plain = colour.gamma_multiply(0.07 * sound.strength);
        let lit = colour.gamma_multiply((0.10 + 0.60 * struck) * sound.strength);
        shaded(&mut mesh, key, lit, plain);
        let beam = Rect::from_min_max(
            pos2(left + 1.0, rect.top()),
            pos2(left + slot - 1.0, rect.bottom() - keys),
        );
        shaded(
            &mut mesh,
            beam,
            Color32::TRANSPARENT,
            colour.gamma_multiply(0.42 * struck * sound.strength),
        );
    }
    // The black keys, two and three to an octave.
    for index in 0..count.saturating_sub(1) {
        if matches!(index % 7, 2 | 6) {
            continue;
        }
        let x = rect.left() + (index + 1) as f32 * slot;
        let key = Rect::from_min_max(
            pos2(x - slot * 0.27, rect.bottom() - keys),
            pos2(x + slot * 0.27, rect.bottom() - keys * 0.42),
        );
        let black = Color32::from_black_alpha(110);
        shaded(&mut mesh, key, black, black);
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// Sparks that rise from the foot, the more and brighter the louder.
fn embers(painter: &egui::Painter, rect: Rect, sound: &Sound<'_>) {
    let count = ((rect.width() / 9.0) as usize).clamp(40, 220);
    let mut mesh = egui::Mesh::default();
    let warm = swept(sound.colours, 0.0)
        .gamma_multiply((0.10 + 0.30 * sound.moment.kick) * sound.strength);
    let foot = Rect::from_min_max(
        pos2(rect.left(), rect.bottom() - rect.height() * 0.5),
        rect.max,
    );
    shaded(&mut mesh, foot, Color32::TRANSPARENT, warm);
    painter.add(egui::Shape::mesh(mesh));
    for index in 0..count {
        let pace = 0.22 + 0.45 * chance(index, 1);
        let life = sound.time * pace + chance(index, 2);
        let round = life as usize;
        let age = life.fract();
        let place = chance(index, round + 7);
        let band = (place * (sound.levels.len() - 1) as f32) as usize;
        let level = sound.levels[band];
        let light = (level * 1.5).min(1.0) * (1.0 - age) * (age * 9.0).min(1.0);
        if light < 0.03 {
            continue;
        }
        let sway = (sound.time * 1.7 + index as f32).sin() * 7.0 * age;
        let at = pos2(
            rect.left() + place * rect.width() + sway,
            rect.bottom() - age * rect.height() * (0.45 + 0.65 * level),
        );
        let colour = swept(sound.colours, place);
        let size = 0.9 + 1.7 * chance(index, 3) * (0.6 + level);
        painter.circle_filled(
            at,
            size * 3.2,
            colour.gamma_multiply((0.12 * light * sound.strength).min(1.0)),
        );
        painter.circle_filled(
            at,
            size,
            colour.gamma_multiply((0.85 * light * sound.strength).min(1.0)),
        );
    }
}

/// Drops that fall onto the spectrum and splash where they land.
fn rain(painter: &egui::Painter, rect: Rect, sound: &Sound<'_>) {
    let count = ((rect.width() / 11.0) as usize).clamp(30, 180);
    let levels = smooth(sound.levels, 64);
    let ground = |place: f32| {
        let level = levels[((place * 63.0) as usize).min(63)];
        rect.bottom() - 2.0 - level * rect.height() * 0.55
    };
    let mut mesh = egui::Mesh::default();
    for index in 0..64 {
        let place = index as f32 / 64.0;
        let colour = swept(sound.colours, place).gamma_multiply(0.20 * sound.strength);
        let column = Rect::from_min_max(
            pos2(rect.left() + place * rect.width(), ground(place)),
            pos2(
                rect.left() + (index + 1) as f32 / 64.0 * rect.width(),
                rect.bottom(),
            ),
        );
        shaded(&mut mesh, column, colour, colour.gamma_multiply(0.25));
    }
    painter.add(egui::Shape::mesh(mesh));
    let busy = 0.25 + 0.75 * sound.moment.energy;
    for index in 0..count {
        if chance(index, 9) > busy {
            continue;
        }
        let pace = 0.9 + 0.8 * chance(index, 1);
        let life = sound.time * pace + chance(index, 2);
        let place = chance(index, life as usize + 5);
        let age = life.fract();
        let x = rect.left() + place * rect.width();
        let end = ground(place);
        let colour = swept(sound.colours, place);
        // Three quarters of its life falling, the rest splashing.
        if age < 0.75 {
            let part = age / 0.75;
            let y = rect.top() + (end - rect.top()) * part * part;
            painter.line_segment(
                [pos2(x, y - 5.0 - 9.0 * part), pos2(x, y)],
                egui::Stroke::new(1.4, colour.gamma_multiply((0.6 * sound.strength).min(1.0))),
            );
        } else {
            let part = (age - 0.75) / 0.25;
            let light = (1.0 - part) * (0.55 + 0.4 * sound.moment.hat) * sound.strength;
            painter.add(egui::epaint::EllipseShape::stroke(
                pos2(x, end),
                vec2(2.0 + 10.0 * part, 0.8 + 3.0 * part),
                egui::Stroke::new(1.0, colour.gamma_multiply(light.min(1.0))),
            ));
        }
    }
}

/// Rings that leave the middle on each beat and reach the ends two later.
fn ripples(painter: &egui::Painter, rect: Rect, sound: &Sound<'_>) {
    let moment = sound.moment;
    let since = moment.beat.fract() as f32;
    let beat = moment.beat.floor();
    let reach = rect.width() * 0.56;
    let loud = 0.25 + 0.75 * moment.energy;
    for ring in 0..4 {
        let age = (since + ring as f32) / 4.0;
        let out = 1.0 - (1.0 - age) * (1.0 - age);
        // The first beat of a bar rings louder.
        let first = (beat - f64::from(ring)).rem_euclid(4.0) < 0.5;
        let light = (1.0 - age) * loud * if first { 0.75 } else { 0.42 } * sound.strength;
        let colour = swept(sound.colours, ((beat as i64 - i64::from(ring)).rem_euclid(5)) as f32 / 4.0);
        for (width, part) in [(9.0, 0.20), (2.0, 1.0)] {
            painter.circle_stroke(
                rect.center(),
                out * reach,
                egui::Stroke::new(width, colour.gamma_multiply((light * part).min(1.0))),
            );
        }
    }
    let colour = swept(sound.colours, 0.0);
    let size = rect.height() * (0.16 + 0.30 * moment.kick + 0.10 * moment.bass);
    painter.circle_filled(
        rect.center(),
        size * 1.7,
        colour.gamma_multiply(0.10 * loud * sound.strength),
    );
    painter.circle_filled(
        rect.center(),
        size,
        colour.gamma_multiply(0.26 * loud * sound.strength),
    );
}

/// Towers as tall as their note, with more windows lit the louder it is.
fn skyline(painter: &egui::Painter, rect: Rect, sound: &Sound<'_>) {
    let count = ((rect.width() / 30.0) as usize).clamp(6, 70);
    let slot = rect.width() / count as f32;
    let levels = grouped(sound.levels, count);
    let mut mesh = egui::Mesh::default();
    for (index, level) in levels.iter().enumerate() {
        let colour = swept(sound.colours, index as f32 / (count - 1) as f32);
        let height = rect.height() * (0.14 + 0.16 * chance(index, 4) + 0.66 * level);
        let wide = slot * (0.72 + 0.22 * chance(index, 5));
        let left = rect.left() + index as f32 * slot + (slot - wide) / 2.0;
        let tower = Rect::from_min_max(
            pos2(left, rect.bottom() - height),
            pos2(left + wide, rect.bottom()),
        );
        shaded(
            &mut mesh,
            tower,
            colour.gamma_multiply(0.26 * sound.strength),
            colour.gamma_multiply(0.09 * sound.strength),
        );
        let columns = ((wide / 6.0) as usize).max(1);
        let rows = (height / 7.0) as usize;
        for row in 0..rows {
            for column in 0..columns {
                let id = index * 131 + row * 17 + column;
                if chance(id, (sound.time * 0.7) as usize + index % 3) > level * 1.15 {
                    continue;
                }
                let corner = pos2(
                    left + (column as f32 + 0.28) * wide / columns as f32,
                    rect.bottom() - row as f32 * 7.0 - 5.5,
                );
                let light = colour.gamma_multiply((0.62 * sound.strength).min(1.0));
                shaded(
                    &mut mesh,
                    Rect::from_min_size(corner, vec2(2.6, 3.2)),
                    light,
                    light,
                );
            }
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// A light that crosses the bar once in every bar of the music, a quarter of
/// the way to a beat, over a faint spectrum it brightens as it passes.
fn comet(painter: &egui::Painter, rect: Rect, sound: &Sound<'_>) {
    let moment = sound.moment;
    let beats = f64::from(moment.bar) * 4.0;
    // Fast off each beat, then resting: a leap to a beat.
    let leap = beats.floor() + 1.0 - (1.0 - beats.fract()).powi(3);
    let head = (leap / 4.0) as f32;
    let count = 96;
    let levels = smooth(sound.levels, count);
    let slot = rect.width() / count as f32;
    let mut mesh = egui::Mesh::default();
    for (index, level) in levels.iter().enumerate() {
        let place = (index as f32 + 0.5) / count as f32;
        let behind = (head - place).rem_euclid(1.0);
        let trail = (-behind * 7.0).exp();
        let colour = swept(sound.colours, place);
        let half = rect.height() * (0.02 + level * (0.20 + 0.26 * trail));
        let bar = Rect::from_center_size(
            pos2(rect.left() + place * rect.width(), rect.center().y),
            vec2((slot - 2.0).max(1.0), half * 2.0),
        );
        let light = colour.gamma_multiply(((0.12 + 0.72 * trail) * sound.strength).min(1.0));
        shaded(&mut mesh, bar, light, light);
    }
    painter.add(egui::Shape::mesh(mesh));
    let at = pos2(rect.left() + head.min(1.0) * rect.width(), rect.center().y);
    let colour = swept(sound.colours, head.min(1.0));
    let size = 3.0 + 5.0 * moment.kick;
    for (wider, light) in [(5.0, 0.08), (2.6, 0.18), (1.0, 0.95)] {
        painter.circle_filled(
            at,
            size * wider,
            colour.gamma_multiply((light * sound.strength).min(1.0)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_style_draws_inside_reason_at_any_size() {
        let ctx = egui::Context::default();
        let levels: Vec<f32> = (0..75).map(|index| chance(index, 1)).collect();
        for (mode, name) in PlayerBarVis::ALL.into_iter().skip(7) {
            for size in [vec2(40.0, 30.0), vec2(1280.0, 84.0), vec2(3840.0, 500.0)] {
                for loud in [0.0, 1.0] {
                    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                        let moment = Moment {
                            beat: 7.4,
                            bar: 0.85,
                            kick: loud,
                            bass: loud,
                            mid: loud,
                            high: loud,
                            energy: loud,
                            ..Moment::default()
                        };
                        let levels: Vec<f32> = levels.iter().map(|level| level * loud).collect();
                        let sound = Sound {
                            levels: &levels,
                            moment: &moment,
                            time: 12.3,
                            colours: &[Color32::RED, Color32::BLUE],
                            strength: 2.2,
                        };
                        let rect = Rect::from_min_size(egui::Pos2::ZERO, size);
                        draw(mode, &ui.painter().with_clip_rect(rect), rect, &sound);
                    });
                    output.textures_delta.clear();
                    let shapes = output.shapes.len();
                    assert!(shapes > 0, "{name} draws nothing");
                    assert!(shapes < 3000, "{name} draws {shapes} shapes");
                    for shape in output.shapes {
                        let bounds = shape.shape.visual_bounding_rect();
                        assert!(!bounds.any_nan(), "{name} draws nowhere");
                    }
                }
            }
        }
    }
}
