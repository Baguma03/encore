//! How the display looks: every setting that can be changed while Encore runs, in one place. The
//! keys and the app window change them in the same way, through [`Settings::apply`].

use std::collections::HashMap;

use crate::config::{Config, LyricsAlign, LyricsFlow, LyricsWriting, WindowTheme};
use crate::layout::Layout;
use crate::ui::fonts::{self, DisplayFonts, TextLook};
use crate::ui::pages::export::LiveLook;

/// A change of one setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Layout(Layout),
    NextLayout,
    PreviousLayout,
    /// Turns the lyrics on or off, like the changes below that name a setting alone.
    Lyrics,
    Clock,
    Motion,
    /// The artist background of the current layout.
    ArtistBackground,
    Tint,
    SkipButtons,
    /// The next alignment of the current layout's lyrics.
    LyricsAlign,
    /// The next way in which the lyrics move, or in which they are written.
    LyricsFlow,
    /// This alignment, way to move and way to be written, chosen from a list.
    AlignLyrics(LyricsAlign),
    FlowLyrics(LyricsFlow),
    WriteLyrics(LyricsWriting),
    /// The display font at this place of the list.
    Font(usize),
    NextFont,
    PreviousFont,
    WindowTheme(WindowTheme),
    Cursor,
}

/// Something to tell in a notification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    /// Notifications whose title begins like this make room for it.
    pub replaces: &'static str,
    pub title: String,
    pub detail: Option<String>,
}

impl Notice {
    fn new(replaces: &'static str, title: impl Into<String>) -> Self {
        Self {
            replaces,
            title: title.into(),
            detail: None,
        }
    }

    fn detail(self, detail: impl Into<String>) -> Self {
        Self {
            detail: Some(detail.into()),
            ..self
        }
    }
}

/// What is left to do after a change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Effect {
    pub notice: Option<Notice>,
    /// The fonts of [`Settings::text`] are to be installed.
    pub install_fonts: bool,
}

pub struct Settings {
    pub layout: Layout,
    pub lyrics_enabled: bool,
    pub clock: bool,
    pub motion: bool,
    /// Whether each layout uses the artist image as its background.
    pub artist_bg: HashMap<Layout, bool>,
    /// Whether colours come from the album art.
    pub tint: bool,
    pub skip_buttons: bool,
    /// Alignment of each layout's lyrics.
    pub lyrics_align: HashMap<Layout, LyricsAlign>,
    pub lyrics_flow: LyricsFlow,
    pub lyrics_writing: LyricsWriting,
    /// The installed fonts with their text sizes, which exports also use.
    pub text: TextLook,
    /// The display fonts to choose from.
    pub fonts: DisplayFonts,
    /// Whether the app window and the notifications are dark or light.
    pub window_theme: WindowTheme,
    /// The mouse cursor is turned on. Turned off, it still shows when it is needed; see
    /// [`MenuButton::show_cursor`](crate::ui::window::MenuButton::show_cursor).
    pub cursor: bool,
}

impl Settings {
    /// The settings that Encore starts with, where `text` has the font that `fonts` starts with.
    pub fn new(config: &Config, fonts: DisplayFonts, text: TextLook) -> Self {
        Self {
            layout: config.layout,
            lyrics_enabled: config.lyrics_enabled,
            clock: config.clock,
            motion: config.motion,
            artist_bg: Layout::all().map(|l| (l, config.artist_bg(l))).collect(),
            tint: config.tint,
            skip_buttons: config.skip_buttons,
            lyrics_align: Layout::all().map(|l| (l, config.lyrics_align(l))).collect(),
            lyrics_flow: config.lyrics_flow,
            lyrics_writing: config.lyrics_writing,
            text,
            fonts,
            window_theme: config.window_theme,
            cursor: true,
        }
    }

    /// Whether the current layout uses the artist image as its background.
    pub fn artist_bg(&self) -> bool {
        self.artist_bg.get(&self.layout).copied().unwrap_or(false)
    }

    /// Alignment of the current layout's lyrics.
    pub fn lyrics_align(&self) -> LyricsAlign {
        let align = self.lyrics_align.get(&self.layout).copied();
        align.unwrap_or(self.layout.lyrics_align)
    }

    /// The look that a clip starts from, which is that of the display.
    pub fn look(&self) -> LiveLook {
        LiveLook {
            layout: self.layout,
            motion: self.motion,
            artist_bg: self.artist_bg.clone(),
            tint: self.tint,
            skip_buttons: self.skip_buttons,
            lyrics_align: self.lyrics_align.clone(),
            lyrics_flow: self.lyrics_flow,
            lyrics_writing: self.lyrics_writing,
            text: self.text.clone(),
        }
    }

    pub fn apply(&mut self, change: Change) -> Effect {
        let notice = match change {
            Change::Layout(layout) => {
                self.layout = layout;
                None
            }
            Change::NextLayout => {
                self.layout = self.layout.next();
                None
            }
            Change::PreviousLayout => {
                self.layout = self.layout.prev();
                None
            }
            Change::Lyrics => flip(&mut self.lyrics_enabled),
            Change::Clock => flip(&mut self.clock),
            Change::Motion => flip(&mut self.motion),
            Change::Tint => flip(&mut self.tint),
            Change::SkipButtons => flip(&mut self.skip_buttons),
            Change::Cursor => flip(&mut self.cursor),
            Change::ArtistBackground if !self.layout.artist_image => {
                Some(Notice::new("Artist background", always_cover(self.layout)))
            }
            Change::ArtistBackground => {
                let on = self.artist_bg();
                self.artist_bg.insert(self.layout, !on);
                None
            }
            Change::LyricsAlign => {
                if self.layout.aligns_lyrics {
                    let align = self.lyrics_align().next();
                    self.lyrics_align.insert(self.layout, align);
                }
                None
            }
            Change::LyricsFlow if self.layout.writes_lyrics => {
                self.lyrics_writing = self.lyrics_writing.next();
                Some(Notice::new("Lyrics", self.lyrics_writing.description()))
            }
            Change::LyricsFlow => {
                self.lyrics_flow = self.lyrics_flow.next();
                None
            }
            Change::AlignLyrics(align) => {
                if self.layout.aligns_lyrics {
                    self.lyrics_align.insert(self.layout, align);
                }
                None
            }
            Change::FlowLyrics(flow) => {
                self.lyrics_flow = flow;
                None
            }
            Change::WriteLyrics(writing) => {
                self.lyrics_writing = writing;
                None
            }
            Change::WindowTheme(theme) => {
                self.window_theme = theme;
                None
            }
            Change::NextFont | Change::PreviousFont => {
                let step = self.fonts.step(change == Change::NextFont);
                return self.follow_font(&step);
            }
            Change::Font(index) => {
                let Some(step) = self.fonts.select(index) else {
                    return Effect::default();
                };
                // The list it is chosen from shows it.
                return Effect {
                    notice: None,
                    ..self.follow_font(&step)
                };
            }
        };
        Effect {
            notice,
            install_fonts: false,
        }
    }

    /// Takes in what the lookup of the display fonts has found since the last call.
    pub fn poll_fonts(&mut self) -> Effect {
        match self.fonts.poll() {
            Some(change) => self.follow_font(&change),
            None => Effect::default(),
        }
    }

    /// Takes on a display font switched to, with its text sizes, and tells what happened.
    fn follow_font(&mut self, change: &fonts::Change) -> Effect {
        let install_fonts = self.text.follow(change);
        let notice = |title| Notice::new("Display font", title);
        let notice = match change {
            fonts::Change::Switched(font, _) => notice(format!("Display font: {}", font.name())),
            fonts::Change::Loading(name) => {
                notice(format!("Display font: {name}")).detail("Loading…")
            }
            fonts::Change::OnlyOne(name) => notice(format!("Display font: {name}"))
                .detail("The only display font; list more under display_fonts in the config"),
            fonts::Change::Failed(name) => notice(format!("Display font: {name} not found"))
                .detail(format!("Staying with {}", self.text.font.name())),
        };
        Effect {
            notice: Some(notice),
            install_fonts,
        }
    }
}

/// Why `layout` has no artist background.
pub fn always_cover(layout: Layout) -> String {
    format!("{} always uses the album cover", layout.name)
}

/// Turns `setting` on or off, which the display shows by itself.
fn flip(setting: &mut bool) -> Option<Notice> {
    *setting = !*setting;
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::FontEntry;
    use crate::ui::fonts::Status;

    fn settings(fonts: &[&str]) -> Settings {
        let fonts: Vec<_> = fonts.iter().map(|font| FontEntry::plain(*font)).collect();
        let fonts = DisplayFonts::new(&fonts, 0, None, || {});
        let config = Config::from_lookup(|_| None);
        Settings::new(&config, fonts, TextLook::default())
    }

    fn layout(id: &str) -> Layout {
        Layout::from_id(id).expect(id)
    }

    /// Every setting but the fonts, by name.
    fn state(s: &Settings) -> [(&'static str, String); 11] {
        let layouts = || Layout::all();
        let artist: Vec<_> = layouts().map(|l| s.artist_bg[&l]).collect();
        let align: Vec<_> = layouts().map(|l| s.lyrics_align[&l]).collect();
        [
            ("layout", s.layout.name.to_owned()),
            ("lyrics", s.lyrics_enabled.to_string()),
            ("clock", s.clock.to_string()),
            ("motion", s.motion.to_string()),
            ("artist", format!("{artist:?}")),
            ("tint", s.tint.to_string()),
            ("skip", s.skip_buttons.to_string()),
            ("align", format!("{align:?}")),
            (
                "flow",
                format!("{:?} {:?}", s.lyrics_flow, s.lyrics_writing),
            ),
            ("theme", format!("{:?}", s.window_theme)),
            ("cursor", s.cursor.to_string()),
        ]
    }

    /// The settings that `change` changes, and what it leaves to do.
    fn changed(s: &mut Settings, change: Change) -> (Vec<&'static str>, Effect) {
        let before = state(s);
        let effect = s.apply(change);
        let pairs = before.into_iter().zip(state(s));
        let names = pairs.filter(|(old, new)| old != new).map(|(old, _)| old.0);
        (names.collect(), effect)
    }

    #[test]
    fn each_switch_turns_one_setting_and_back() {
        for (change, name) in [
            (Change::Lyrics, "lyrics"),
            (Change::Clock, "clock"),
            (Change::Motion, "motion"),
            (Change::ArtistBackground, "artist"),
            (Change::Tint, "tint"),
            (Change::SkipButtons, "skip"),
            (Change::Cursor, "cursor"),
        ] {
            let mut s = settings(&["Figtree"]);
            s.layout = layout("encore-classic");
            let start = state(&s);
            for _ in 0..2 {
                let (names, effect) = changed(&mut s, change);
                assert_eq!(names, [name]);
                assert_eq!(effect, Effect::default(), "{name}");
            }
            assert_eq!(state(&s), start);
        }
    }

    #[test]
    fn a_layout_is_chosen_or_stepped_to() {
        let layouts: Vec<Layout> = Layout::all().collect();
        for (i, layout) in layouts.iter().enumerate() {
            let mut chosen = settings(&["Figtree"]);
            chosen.layout = layouts[0];
            let effect = chosen.apply(Change::Layout(*layout));
            assert_eq!(effect, Effect::default());
            let mut stepped = settings(&["Figtree"]);
            stepped.layout = layouts[0];
            for _ in 0..i {
                assert_eq!(stepped.apply(Change::NextLayout), Effect::default());
            }
            assert_eq!(state(&chosen), state(&stepped));
            for _ in 0..i {
                stepped.apply(Change::PreviousLayout);
            }
            assert_eq!(stepped.layout, layouts[0]);
        }
    }

    #[test]
    fn the_artist_background_belongs_to_a_layout_and_only_some_have_it() {
        let mut s = settings(&["Figtree"]);
        for layout in Layout::all() {
            s.apply(Change::Layout(layout));
            let before = s.artist_bg.clone();
            let (names, effect) = changed(&mut s, Change::ArtistBackground);
            if layout.artist_image {
                assert_eq!(names, ["artist"], "{}", layout.name);
                assert_eq!(effect, Effect::default());
                assert_eq!(s.artist_bg(), !before[&layout]);
                for other in Layout::all().filter(|other| *other != layout) {
                    assert_eq!(s.artist_bg[&other], before[&other]);
                }
            } else {
                assert!(names.is_empty(), "{}", layout.name);
                let title = format!("{} always uses the album cover", layout.name);
                let notice = Notice::new("Artist background", title);
                assert_eq!(effect.notice, Some(notice));
            }
        }
    }

    #[test]
    fn the_alignment_changes_only_where_the_layout_follows_it() {
        let mut s = settings(&["Figtree"]);
        for layout in Layout::all() {
            s.apply(Change::Layout(layout));
            let before = s.lyrics_align();
            let (names, effect) = changed(&mut s, Change::LyricsAlign);
            assert_eq!(names.is_empty(), !layout.aligns_lyrics, "{}", layout.name);
            assert_eq!(s.lyrics_align() == before, !layout.aligns_lyrics);
            assert_eq!(effect, Effect::default());
        }
    }

    #[test]
    fn the_flow_is_that_of_the_layout_and_tells_what_is_not_seen() {
        let mut s = settings(&["Figtree"]);
        for layout in Layout::all() {
            s.layout = layout;
            let (flow, writing) = (s.lyrics_flow, s.lyrics_writing);
            let effect = s.apply(Change::LyricsFlow);
            if layout.writes_lyrics {
                assert_eq!((s.lyrics_flow, s.lyrics_writing), (flow, writing.next()));
                let notice = Notice::new("Lyrics", s.lyrics_writing.description());
                assert_eq!(effect.notice, Some(notice));
            } else {
                assert_eq!((s.lyrics_flow, s.lyrics_writing), (flow.next(), writing));
                assert_eq!(effect, Effect::default());
            }
        }
    }

    #[test]
    fn a_way_to_show_the_lyrics_is_chosen_or_stepped_to() {
        for layout in Layout::all() {
            let [mut keyed, mut chosen] = [(); 2].map(|()| settings(&["Figtree"]));
            keyed.layout = layout;
            chosen.layout = layout;
            // The keys tell only what is not seen, and a list shows what is chosen.
            for _ in LyricsAlign::ALL {
                keyed.apply(Change::LyricsAlign);
                let to = if layout.aligns_lyrics {
                    keyed.lyrics_align()
                } else {
                    chosen.lyrics_align().next()
                };
                let effect = chosen.apply(Change::AlignLyrics(to));
                assert_eq!(effect, Effect::default());
                assert_eq!(state(&chosen), state(&keyed), "{}", layout.name);
            }
            for _ in LyricsFlow::ALL {
                keyed.apply(Change::LyricsFlow);
                let effect = chosen.apply(if layout.writes_lyrics {
                    Change::WriteLyrics(keyed.lyrics_writing)
                } else {
                    Change::FlowLyrics(keyed.lyrics_flow)
                });
                assert_eq!(effect, Effect::default());
                assert_eq!(state(&chosen), state(&keyed), "{}", layout.name);
            }
        }
    }

    #[test]
    fn the_window_theme_is_all_that_its_change_changes() {
        let mut s = settings(&["Figtree"]);
        s.window_theme = WindowTheme::Dark;
        for theme in [WindowTheme::Light, WindowTheme::Cover, WindowTheme::Dark] {
            let (names, effect) = changed(&mut s, Change::WindowTheme(theme));
            assert_eq!(names, ["theme"]);
            assert_eq!(effect, Effect::default());
            assert_eq!(s.window_theme, theme);
        }
    }

    /// Takes in the lookups of all the fonts, and returns the last thing told.
    fn load(s: &mut Settings) -> Effect {
        let mut last = Effect::default();
        let start = std::time::Instant::now();
        while s.fonts.entries().any(|font| font.status == Status::Loading) {
            let effect = s.poll_fonts();
            if effect != Effect::default() {
                last = effect;
            }
            assert!(start.elapsed().as_secs() < 20, "still loading");
            std::thread::yield_now();
        }
        last
    }

    #[test]
    fn a_font_chosen_is_the_one_its_key_steps_to() {
        let file = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/assets/font/LexendDeca-Regular.ttf"
        );
        let list = ["Figtree", file, "/nonexistent/Missing-Regular.ttf"];
        let notice = |title: &str| Notice::new("Display font", title);

        // With the key, a notification says what happens.
        let mut keyed = settings(&list);
        let effect = keyed.apply(Change::NextFont);
        assert_eq!(
            effect.notice,
            Some(notice("Display font: LexendDeca").detail("Loading…"))
        );
        assert!(!effect.install_fonts);
        let effect = load(&mut keyed);
        assert_eq!(effect.notice, Some(notice("Display font: LexendDeca")));
        assert!(effect.install_fonts);
        assert_eq!(keyed.text.font.name(), "LexendDeca");

        // On the page, the list of the fonts does.
        let mut chosen = settings(&list);
        assert_eq!(chosen.apply(Change::Font(1)), Effect::default());
        load(&mut chosen);
        assert_eq!(chosen.text.font.name(), "LexendDeca");
        let back = chosen.apply(Change::Font(0));
        assert_eq!((back.notice, back.install_fonts), (None, true));
        assert_eq!(chosen.text.font.name(), "Figtree");

        // One that was not found changes nothing.
        assert_eq!(chosen.apply(Change::Font(2)), Effect::default());
        assert_eq!(chosen.text.font.name(), "Figtree");
    }

    #[test]
    fn the_font_keys_say_when_there_is_nothing_to_step_to() {
        let mut s = settings(&["Figtree"]);
        let only = "The only display font; list more under display_fonts in the config";
        let notice = Notice::new("Display font", "Display font: Figtree").detail(only);
        for change in [Change::NextFont, Change::PreviousFont] {
            assert_eq!(s.apply(change).notice, Some(notice.clone()));
        }
    }
}
