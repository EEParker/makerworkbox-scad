use fontdb::{Database, Source};
use scad_geom::Renderer;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::LazyLock;

/// Finding the fonts takes a moment, so it waits until a program asks for one that is not bundled.
static INSTALLED: LazyLock<Database> = LazyLock::new(|| {
    let mut fonts = Database::new();
    fonts.load_system_fonts();
    fonts
});

/// Hands installed fonts to the renderer when a program uses them.
#[derive(Default)]
pub(crate) struct InstalledFonts {
    /// Families that were looked up already, whether they were found or not.
    known: BTreeSet<String>,
}

impl InstalledFonts {
    /// Adds the fonts that the last run missed. Returns whether another run would look different.
    pub fn add_missing(&mut self, renderer: &mut Renderer) -> bool {
        let wanted: Vec<String> =
            renderer.take_missing_fonts().into_iter().filter(|family| self.known.insert(family.clone())).collect();
        if wanted.is_empty() {
            return false;
        }
        let files: BTreeSet<&PathBuf> = INSTALLED
            .faces()
            .filter(|face| face.families.iter().any(|(name, _)| wanted.iter().any(|w| w.eq_ignore_ascii_case(name))))
            .filter_map(|face| match &face.source {
                Source::File(path) | Source::SharedFile(path, _) => Some(path),
                Source::Binary(_) => None,
            })
            .collect();
        let added = files.into_iter().filter_map(|path| std::fs::read(path).ok());
        added.map(|data| renderer.fonts_mut().add(data)).sum::<usize>() > 0
    }
}
