//! What Genius says about a song: its About text, and annotations on single lines.

pub mod client;
pub mod schedule;
pub mod text;

/// The texts about one song, with the annotations placed on its lyrics.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    /// Differs between any two pages built.
    pub id: u64,
    pub about: Vec<Paragraph>,
    /// Ordered by line.
    pub notes: Vec<Note>,
}

/// The sentences of a paragraph.
pub type Paragraph = Vec<String>;

/// An annotation on a line of the lyrics.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    /// Counted as [`sung`](crate::lyrics::singers::sung) lists the lines.
    pub line: usize,
    /// The words it explains.
    pub lemma: String,
    pub text: Vec<Paragraph>,
    /// Written or confirmed by the artist.
    pub verified: bool,
    pub votes: i64,
}
