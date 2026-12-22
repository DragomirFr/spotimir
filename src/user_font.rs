//! An installed font chosen for the interface.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use egui::FontData;
use fastframe_fonts::Weight;
use skrifa::MetadataProvider as _;
use skrifa::string::StringId;

/// Four weights of one family, ready for egui, lightest first.
pub type Faces = [Arc<FontData>; 4];

#[derive(Clone, Debug, PartialEq)]
struct Face {
    path: PathBuf,
    index: u32,
    weight: f32,
    /// One file with every weight in it.
    variable: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Family {
    pub name: String,
    faces: Vec<Face>,
}

type Slot = Arc<Mutex<Option<Arc<Vec<Family>>>>>;

/// The installed families, found once on a thread of their own.
#[derive(Default)]
pub struct Installed {
    found: Option<Slot>,
}

impl Installed {
    /// The families by name, or `None` while they are being found.
    pub fn get(&mut self, ctx: &egui::Context) -> Option<Arc<Vec<Family>>> {
        let slot = self.found.get_or_insert_with(|| {
            let slot = Slot::default();
            let (found, ctx) = (Arc::clone(&slot), ctx.clone());
            let _ = std::thread::Builder::new()
                .name("installed-fonts".into())
                .spawn(move || {
                    let families = Arc::new(scan(&fastframe_fonts::system::font_directories()));
                    if let Ok(mut slot) = found.lock() {
                        *slot = Some(families);
                    }
                    ctx.request_repaint();
                });
            slot
        });
        slot.lock().ok()?.clone()
    }
}

/// Reads the chosen family's files on a thread; `done` gets `None` when the
/// family is gone or can't be drawn.
pub fn load(name: String, done: impl FnOnce(Option<Faces>) + Send + 'static) {
    let _ = std::thread::Builder::new()
        .name("interface-font".into())
        .spawn(move || {
            let faces = scan(&fastframe_fonts::system::font_directories())
                .into_iter()
                .find(|family| family.name == name)
                .and_then(|family| read(&family));
            done(faces);
        });
}

fn scan(directories: &[PathBuf]) -> Vec<Family> {
    let mut families = std::collections::BTreeMap::<String, Vec<Face>>::new();
    for directory in directories {
        walk(directory, 3, &mut |path| {
            for (name, face) in faces_in(path) {
                families.entry(name).or_default().push(face);
            }
        });
    }
    let mut families: Vec<Family> = families
        .into_iter()
        .map(|(name, faces)| Family { name, faces })
        .collect();
    families.sort_by_key(|family| family.name.to_lowercase());
    families
}

fn walk(directory: &Path, depth: u8, visit: &mut impl FnMut(&Path)) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if depth > 0 {
                walk(&path, depth - 1, visit);
            }
        } else if path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                ["ttf", "otf", "ttc", "otc"]
                    .iter()
                    .any(|known| extension.eq_ignore_ascii_case(known))
            })
        {
            visit(&path);
        }
    }
}

/// The upright faces in a file that can write Latin text.
fn faces_in(path: &Path) -> Vec<(String, Face)> {
    let Ok(file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    if file
        .metadata()
        .is_ok_and(|data| data.len() > fastframe_fonts::MAX_FONT_BYTES as u64)
    {
        return Vec::new();
    }
    // SAFETY: an installed font, which nothing writes to while it is read;
    // the map is dropped at the end of this function.
    let Ok(bytes) = (unsafe { memmap2::Mmap::map(&file) }) else {
        return Vec::new();
    };
    // More faces than any real collection holds.
    (0..64)
        .map_while(|index| {
            skrifa::FontRef::from_index(&bytes, index)
                .ok()
                .map(|font| (index, font))
        })
        .filter_map(|(index, font)| {
            let attributes = font.attributes();
            let letters = ['A', 'a', '0']
                .iter()
                .all(|letter| font.charmap().map(*letter).is_some());
            if attributes.style != skrifa::attribute::Style::Normal || !letters {
                return None;
            }
            let name = [StringId::TYPOGRAPHIC_FAMILY_NAME, StringId::FAMILY_NAME]
                .into_iter()
                .find_map(|id| font.localized_strings(id).english_or_first())?
                .to_string();
            let variable = font
                .axes()
                .iter()
                .any(|axis| axis.tag() == skrifa::Tag::new(b"wght"));
            Some((
                name.trim().to_owned(),
                Face {
                    path: path.to_owned(),
                    index,
                    weight: attributes.weight.value(),
                    variable,
                },
            ))
        })
        .filter(|(name, _)| !name.is_empty())
        .collect()
}

/// The face to draw `weight` with: a variable one, or the nearest installed.
fn nearest(faces: &[Face], weight: f32) -> Option<&Face> {
    faces.iter().min_by(|a, b| {
        let away = |face: &Face| {
            if face.variable {
                0.0
            } else {
                (face.weight - weight).abs()
            }
        };
        away(a).total_cmp(&away(b))
    })
}

fn read(family: &Family) -> Option<Faces> {
    let mut faces = Vec::with_capacity(4);
    for weight in Weight::ALL {
        let face = nearest(&family.faces, weight.value())?;
        // Checks that egui can draw it.
        if let Err(error) = fastframe_fonts::LocalFont::load(&face.path, face.index) {
            log::warn!("{} can't be the interface font: {error}", family.name);
            return None;
        }
        let mut data = FontData::from_owned(std::fs::read(&face.path).ok()?);
        data.index = face.index;
        if face.variable {
            data.tweak.coords =
                egui::epaint::text::VariationCoords::new([(b"wght", weight.value())]);
        }
        faces.push(Arc::new(data));
    }
    faces.try_into().ok()
}

/// Puts the faces in front of the interface's own.
pub fn lead(fonts: &mut egui::FontDefinitions, faces: &Faces) {
    for (weight, face) in Weight::ALL.iter().zip(faces) {
        let name = format!("user-{}", weight.name());
        fonts.font_data.insert(name.clone(), Arc::clone(face));
        fonts
            .families
            .entry(weight.family())
            .or_default()
            .insert(0, name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_weight_takes_the_nearest_face() {
        let face = |weight, variable| Face {
            path: PathBuf::from(format!("{weight}.ttf")),
            index: 0,
            weight,
            variable,
        };
        let faces = [face(400.0, false), face(700.0, false)];
        assert_eq!(nearest(&faces, 500.0).unwrap().weight, 400.0);
        assert_eq!(nearest(&faces, 600.0).unwrap().weight, 700.0);
        let faces = [face(300.0, true), face(700.0, false)];
        assert!(nearest(&faces, 600.0).unwrap().variable);
        assert!(nearest(&[], 400.0).is_none());
    }

    #[test]
    fn a_font_file_is_listed_and_leads_every_weight() {
        let folder = std::env::temp_dir().join(format!("spotimir-fonts-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("Inter.ttf"), fastframe_fonts::INTER).unwrap();
        std::fs::write(folder.join("broken.ttf"), b"not a font").unwrap();
        let families = scan(std::slice::from_ref(&folder));
        assert_eq!(families.len(), 1);
        assert!(families[0].name.contains("Inter"), "{}", families[0].name);
        let faces = read(&families[0]).unwrap();
        let mut fonts = fastframe_fonts::FontSetup::default()
            .primary(fastframe_fonts::Primary::Inter)
            .system_fallbacks(false)
            .definitions();
        lead(&mut fonts, &faces);
        for weight in Weight::ALL {
            assert!(fonts.families[&weight.family()][0].starts_with("user-"));
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
