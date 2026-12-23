# Exporting lyric clips
Renders a share-ready MP4 of the Encore Classic, Classic, Vibrant, Blend or Handwritten layout (lyrics, album art, title and progress bar) for a chosen part of the current song. Rendering happens offline in the background on the GPU while the display keeps running; with the CPU encoding at the same time, a clip with the moving backdrop takes a few times its own length to export. Requires `ffmpeg` with libx264 and aac (see [Installation](../README.md#installation)).

## Formats
| Format | Resolution |
| --- | --- |
| 16:9 | 1920×1080 |
| 9:16 (default) | 1080×1920 |
| 1:1 | 1080×1080 |

Pick one or several with the **Size** chips; each becomes its own file. Portrait and square have their own layouts, which are also used when the live window has that shape. The Encore Classic style renders 16:9 only.

## The panel
Press `e` to open the export panel. It has two columns: **Clip** on the left for the range, and **Look** and **Output** on the right, with Cancel and Export below them. Narrow windows stack the columns.

## Look
The **Style** chips (**Encore Classic**, **Classic**, **Vibrant**, **Blend** and **Handwritten**) choose the look of the clip: the Encore Classic layout (with the next song in the corner when the clip reaches the last 10% of the song), the dark Classic layout over blurred art, the colourful Vibrant layout, the Blend layout with the cover dissolving into its own colours, or the Handwritten layout with the lyrics as a page of handwriting. The panel starts on the style of the layout on screen. Everything else in the section but the Genius notes starts at the display's current setting:
- **Lyrics** (**Left**, **Center**, **Right**) and **Flow** (**Classic**, **Stacked**): the lyric alignment and flow of the Encore Classic and Blend styles; the alignment starts at the live setting of the chosen style's layout. Disabled for the other styles. The Handwritten style has **Writing** (**Ahead**, **Highlight**, **Live**) in place of the flow: whether each line is written while the one before it is sung, likewise with a highlighter drawn over the line being sung, or written as it is sung itself.
- **Motion**: the moving backdrop, or a still one when off. The Blend style is always still. In the Handwritten style the switch sets whether lines are written out or fade in whole, and whether the drawing before the first line moves.
- **Artist background**: the artist image as the background; it starts at the live setting of the chosen style's layout and is disabled for the Blend and Handwritten styles, which have no artist background, and, with a note, when the [artists folder](artist-backgrounds.md) has no image for the song's artist.
- **Album colours**: [album colours](layouts.md#album-colours), taken from the artist image when it is the clip's background and from the cover otherwise, or the plain look when off.
- **Genius notes**: the [Genius notes](genius.md) of the display at the same song position, annotations and the About text, with their credit. On when the panel opens. Only 16:9 clips of the Handwritten style have them; 9:16 and 1:1 clips exported along with one do not. The switch is disabled in the other styles and, with a note that says why, without an [access token](genius.md#setting-up), when 16:9 is not among the sizes, while the song is still being looked up, and when Genius has given no notes for the song, because it has none or because the lookup failed. An export does not wait for them: one started before they are there has none. The choice is kept while the switch is disabled.

Handwritten clips are signed as the display is, with the [performers](lyrics.md#performers) saved for the lyrics or else the artist's name, and have the display's drawing where they show the time before the first line. The lyrics of a 16:9 clip keep to the left half as in a wide window, with or without Genius notes on the right one. The drawings that the display has in place of missing notes are left out.

Encore Classic clips also follow the display's skip-button setting (`s`), and every clip sets its text as the display does when the panel opens: in the [display font](layouts.md#display-font) with its [text sizes](configuration.md#text-sizes), and with the [Up next card's](configuration.md#up-next-card) font and size. Sizes are multipliers, so they look the same at every format's resolution.

## Choosing the range
The lines inside the clip are highlighted in the lyric list, and the range slider below it spans the whole song, with a tick at the start of every lyric line. All three controls stay in sync:
- Click the first lyric line, then the last (shift-click also works). The start snaps to 0.5 s before the first line, and the end to the start of the line after the last.
- Drag either handle of the range slider to move that end freely, or drag the highlighted part between them to move the whole range and keep its length. Pressing the bare track brings the nearer handle there. The handles stay at least 0.5 s apart and within the song.
- Nudge the start and end with − and +: 0.5 s per click, 5 s with Shift held.
- Alternatively, mark while listening: `[` sets the in-point and `]` the out-point, then press `e`.
- A clip can be at most 3 minutes long; dragging and nudging keep the range within that.
- Songs without synced lyrics show a note in place of the list; the slider and nudges still work.
- `Esc` closes the panel.

## Quality
The **Quality** chips, **Share** and **High**, pick the encoder settings; the panel remembers the choice until the display restarts and shows a rough size estimate of the files next to the chips. Notes below them say when the Encore Classic style limits the sizes to 16:9, when there is no artist image, why the clip can have no Genius notes, when no audio file was found, when the clip is longer than 90 s, and when the range cannot be exported.

| Preset | Video | Audio | Target |
| --- | --- | --- | --- |
| Share (default) | H.264, CRF 20, bitrate capped so that the file averages at most 1.4 Mbit/s with its sound, in every format | AAC 128 kbit/s | Sending over WhatsApp, in a chat or as a status |
| High | H.264, CRF 19, no cap | AAC 192 kbit/s | Close to the rendered frames, for keeping the clip or posting where the platform re-encodes anyway |

WhatsApp on Android passes a video of up to about 1.4 Mbit/s on average through unchanged and re-encodes one above roughly 1.5 Mbit/s to 640×360, whatever its size in bytes. This behaviour is undocumented and can change. A chat and a status both send the clip as a video, and a status stops at 90 s.

Share makes the most of its bitrate with `-tune animation`, which suits flat, mostly still pictures, and a keyframe only every 10 s, as keyframes dominate the size of such a clip; it keeps to 4 reference frames, so that a 1080p file stays at H.264 level 4.0. High uses `-tune film` and a keyframe every 2 s. Both use x264's `medium` preset and auto-variance adaptive quantisation (`aq-mode=3`), which keeps dark, soft gradients from flattening into bands. Frames are converted to limited-range BT.709 YUV 4:2:0 with full chroma interpolation and tagged as BT.709, so colours match the display in players and browsers. Exported frames also carry a faint static grain (at most 2 of 255 levels, added over the blurred-art and gradient backdrops only, never over text, art or artist photos) that keeps the encoder from banding them; the live display has none.

## Audio
Audio is cut from the song's file (for MPD, in the MPD music directory; for an MPRIS player, the local file its track points to), with short fades, and can be toggled with the **Audio** switch. The music directory comes from `MPD_MUSIC_DIR` (see [Configuration](configuration.md#environment-variables)), else `music_directory` in `$XDG_CONFIG_HOME/mpd/mpd.conf` (`~/.config/mpd/mpd.conf` when unset), `~/.mpdconf`, or `/etc/mpd.conf`. If the file cannot be found, the clip is exported without audio and the toast says so. MPRIS tracks that are not local `file://` files (streams, for example) are exported without audio: "no audio: the player's track is not a local file".

## Output
Files are written to `~/Videos/encore/` (override with `ENCORE_EXPORT_DIR`) and named `<Artist> - <Title> (1m05-1m35) 9x16.mp4`, with ` (2)`, ` (3)`, ... appended if the name is taken. Exports run one at a time. A toast in the bottom-right corner shows progress, its × cancels the export, and clicking the "Saved" toast opens the folder.
