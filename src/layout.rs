//! The layout registry. Each layout describes itself in a [`LayoutSpec`] in its own file under
//! `ui`, and [`LAYOUTS`] lists them; the display, the configuration, the Export page and the
//! exporter all work from that list.

use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::Deref;

use crate::config::LyricsAlign;
use crate::export::Aspect;
use crate::player::Command;
use crate::ui::{blend, classic, encore_classic, handwritten, vibrant, View};

/// Every layout, in the order `l` cycles through them. The first is the default.
static LAYOUTS: &[Layout] = &[
    Layout(&encore_classic::LAYOUT),
    Layout(&classic::LAYOUT),
    Layout(&vibrant::LAYOUT),
    Layout(&blend::LAYOUT),
    Layout(&handwritten::LAYOUT),
];

/// What the rest of the app needs to know about a layout.
pub struct LayoutSpec {
    /// Name in the configuration, in lowercase; unique.
    pub id: &'static str,
    /// Name in the interface; unique.
    pub name: &'static str,
    /// Draws one frame filling `ui.max_rect()` and returns what a click asks for.
    pub draw: fn(&mut egui::Ui, &View) -> Option<Command>,
    /// Shapes the layout can be exported in, at least one.
    pub aspects: &'static [Aspect],
    /// Whether the artist image is the background unless the configuration says otherwise.
    pub artist_bg: bool,
    /// Whether the layout can use the artist image as its background. Without it the album
    /// colours always come from the cover.
    pub artist_image: bool,
    /// Whether the lyrics follow [`View::lyrics_align`].
    pub aligns_lyrics: bool,
    /// Alignment of the lyrics unless the configuration sets one.
    pub lyrics_align: LyricsAlign,
    /// Whether synced lyrics follow [`View::lyrics_flow`].
    pub flows_lyrics: bool,
    /// Whether synced lyrics are written out as [`View::lyrics_writing`] says. A layout follows
    /// at most one of the two.
    pub writes_lyrics: bool,
    /// Whether the layout shows Genius notes, [`View::notes`]. Songs are looked up on Genius only
    /// while such a layout is on screen, or chosen on the Export page, while that shows, for a clip
    /// with the notes.
    pub shows_notes: bool,
    /// Whether the moving backdrop animates continuously, even while playback is paused.
    pub animated_backdrop: bool,
}

/// A registered layout; dereferences to its [`LayoutSpec`].
#[derive(Clone, Copy)]
pub struct Layout(&'static LayoutSpec);

impl Layout {
    pub fn all() -> impl Iterator<Item = Self> {
        LAYOUTS.iter().copied()
    }

    /// The layout with this [`LayoutSpec::id`].
    pub fn from_id(id: &str) -> Option<Self> {
        Self::all().find(|l| l.id == id)
    }

    /// The layout after this one in registry order, wrapping around.
    pub fn next(self) -> Self {
        self.step(1)
    }

    /// The layout before this one, the reverse of [`Layout::next`].
    pub fn prev(self) -> Self {
        self.step(LAYOUTS.len() - 1)
    }

    fn step(self, by: usize) -> Self {
        let i = Self::all().position(|l| l == self).unwrap_or(0);
        LAYOUTS[(i + by) % LAYOUTS.len()]
    }

    /// Whether the layout can be exported in `aspect`.
    pub fn supports(self, aspect: Aspect) -> bool {
        self.aspects.contains(&aspect)
    }

    /// The only shape the layout can be exported in, if there is just one.
    pub fn sole_aspect(self) -> Option<Aspect> {
        match self.aspects {
            [only] => Some(*only),
            _ => None,
        }
    }

    /// The formats to export for the `chosen` ones, in [`Aspect::ALL`] order. A layout with a
    /// single shape always exports that one.
    pub fn formats(self, chosen: &[Aspect]) -> Vec<Aspect> {
        if let Some(only) = self.sole_aspect() {
            return vec![only];
        }
        Aspect::ALL
            .into_iter()
            .filter(|a| chosen.contains(a) && self.supports(*a))
            .collect()
    }
}

impl Default for Layout {
    fn default() -> Self {
        LAYOUTS[0]
    }
}

impl Deref for Layout {
    type Target = LayoutSpec;

    fn deref(&self) -> &LayoutSpec {
        self.0
    }
}

impl PartialEq for Layout {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for Layout {}

impl Hash for Layout {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

/// The name without spaces, e.g. `EncoreClassic`.
impl fmt::Debug for Layout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name.replace(' ', ""))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    fn layout(id: &str) -> Layout {
        Layout::from_id(id).expect(id)
    }

    #[test]
    fn ids_and_names_are_unique() {
        let ids: HashSet<_> = Layout::all().map(|l| l.id).collect();
        let names: HashSet<_> = Layout::all().map(|l| l.name).collect();
        assert_eq!(ids.len(), LAYOUTS.len());
        assert_eq!(names.len(), LAYOUTS.len());
        for l in Layout::all() {
            assert!(!l.name.trim().is_empty());
            // Configuration values are trimmed and lowercased before they are compared.
            assert!(!l.id.is_empty());
            assert_eq!(l.id, l.id.trim().to_lowercase());
        }
    }

    #[test]
    fn default_and_unknown_ids() {
        assert_eq!(Layout::default(), layout("encore-classic"));
        assert_eq!(Layout::from_id("apple"), None);
        assert_eq!(format!("{:?}", Layout::default()), "EncoreClassic");
    }

    #[test]
    fn cycling_visits_every_layout() {
        let mut seen = HashSet::new();
        let mut current = Layout::default();
        for _ in LAYOUTS {
            assert_eq!(current.next().prev(), current);
            assert_eq!(current.prev().next(), current);
            seen.insert(current);
            current = current.next();
        }
        assert_eq!(current, Layout::default());
        assert_eq!(seen.len(), LAYOUTS.len());
    }

    #[test]
    fn lyrics_flow_or_are_written() {
        assert!(Layout::all().all(|l| !(l.flows_lyrics && l.writes_lyrics)));
        assert!(layout("handwritten").writes_lyrics);
    }

    #[test]
    fn only_handwritten_shows_notes() {
        for l in Layout::all() {
            assert_eq!(l.shows_notes, l.id == "handwritten", "{l:?}");
        }
    }

    #[test]
    fn every_layout_exports_in_some_shape() {
        for l in Layout::all() {
            assert!(!l.aspects.is_empty(), "{l:?}");
            let formats = l.formats(&Aspect::ALL);
            assert!(!formats.is_empty(), "{l:?}");
            assert!(formats.iter().all(|&a| l.supports(a)), "{l:?}");
        }
    }

    #[test]
    fn formats_follow_the_supported_shapes() {
        let chosen = [Aspect::Square, Aspect::Portrait];
        for id in ["classic", "vibrant", "blend"] {
            let l = layout(id);
            assert_eq!(l.formats(&chosen), [Aspect::Portrait, Aspect::Square]);
            assert!(l.formats(&[]).is_empty());
            assert!(Aspect::ALL.iter().all(|&a| l.supports(a)));
            assert_eq!(l.sole_aspect(), None);
        }
        let landscape_only = layout("encore-classic");
        assert_eq!(landscape_only.formats(&chosen), [Aspect::Landscape]);
        assert_eq!(landscape_only.formats(&[]), [Aspect::Landscape]);
        assert!(landscape_only.supports(Aspect::Landscape));
        assert!(!landscape_only.supports(Aspect::Portrait));
    }
}
