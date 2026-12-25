# Exporting lyric clips
Renders a share-ready MP4 of the Encore Classic, Classic, Vibrant, Blend or Handwritten layout (lyrics, album art, title and progress bar) for a chosen part of the current song. Rendering happens offline in the background on the GPU while the display keeps running; with the CPU encoding at the same time, a clip with the moving backdrop takes a few times its own length to export. Requires `ffmpeg` with libx264 and aac (see [Installation](../README.md#installation)).

## Formats
| Format | Resolution |
| --- | --- |
| 16:9 | 1920×1080 |
| 9:16 (default) | 1080×1920 |
| 1:1 | 1080×1080 |

Pick one or several under **Size**; each becomes its own file. Portrait and square have their own layouts, which are also used when the live window has that shape. The Encore Classic style renders 16:9 only.

## The Export page
Press `e`, or choose **Export** in the [app window](app-window.md). The part of the song is on the left: its lyric lines, a slider over the whole song, and the start and end. The look and the output are on the right, with the **Export** button below them, which says how many clips it makes and about how large they are. In a narrow window all of it is in one column.

The page keeps its clip while the window is closed or on another page. If another song is playing when it opens again, a clip that was changed on the page, or whose range was set by [marks](#choosing-the-range), is still kept: the page says which song it is of, and **Use the playing song** starts over with the current one. A clip that nobody changed makes way for one of the playing song, and so does any clip when the playing song was marked while the page did not show. Settings changed on the display since the last visit are taken over; what was chosen for the clip alone stays. **Export** starts the export and closes the window, and the page begins a new clip the next time it opens.

## Look
**Style** chooses the look of the clip: the Encore Classic layout (with the next song in the corner when the clip reaches the last 10% of the song), the dark Classic layout over blurred art, the colourful Vibrant layout, the Blend layout with the cover dissolving into its own colours, or the Handwritten layout with the lyrics as a page of handwriting. A new clip starts with the layout on screen and the display's current settings:
- **Lyrics**: the alignment (**Left**, **Center**, **Right** or **Right, left-aligned**) and the flow (**Classic**, **Stacked** or **Scrolling**) of the Encore Classic and Blend styles; the alignment starts at the live setting of the chosen style's layout. Disabled for the other styles. The Handwritten style has the way of writing (**Ahead**, **Highlight** or **Live**) in place of the flow: whether each line is written while the one before it is sung, likewise with a highlighter drawn over the line being sung, or written as it is sung itself.
- **Motion**: the moving backdrop, or a still one when off. The Blend style is always still. In the Handwritten style the switch sets whether lines are written out or fade in whole, and whether the drawing before the first line moves.
- **Artist**: the artist image as the background; it starts at the live setting of the chosen style's layout and is disabled for the Blend and Handwritten styles, which have no artist background, and when the [artists folder](artist-backgrounds.md) has no image for the song's artist.
- **Album colours**: [album colours](layouts.md#album-colours), taken from the artist image when it is the clip's background and from the cover otherwise, or the plain look when off.
- **Genius notes**: the [Genius notes](genius.md) of the display at the same song position, annotations and the About text, with their credit. On for every new clip. Only 16:9 clips of the Handwritten style have them; 9:16 and 1:1 clips exported along with one do not. The switch is disabled, with a note that says why, in the other styles, without an [access token](genius.md#setting-up), when 16:9 is not among the sizes, while the song is still being looked up, and when Genius has given no notes for the song, because it has none or because the lookup failed. An export does not wait for them: one started before they are there has none. The choice is kept while the switch is disabled.

Handwritten clips are signed as the display is, with the [performers](lyrics.md#performers) saved for the lyrics or else the artist's name, and have the display's drawing where they show the time before the first line. The lyrics of a 16:9 clip keep to the left half as in a wide window, with or without Genius notes on the right one. The drawings that the display has in place of missing notes are left out.

Encore Classic clips also follow the display's skip-button setting (`s`), and every clip sets its text as the display does: in the [display font](layouts.md#display-font) with its [text sizes](configuration.md#text-sizes), and with the [Up next card's](configuration.md#up-next-card) font and size. Sizes are multipliers, so they look the same at every format's resolution.

## Choosing the range
The lines inside the clip are bold in the lyric list, with a line beside them that has a handle at the first and the last one. The slider below the list spans the whole song. All controls stay in sync:
- Click the first lyric line, then the last (shift-click also works). The start snaps to 0.5 s before the first line, and the end to the start of the line after the last.
- Drag a handle beside the lyrics to move the start or the end from line to line. At the edge of the list it scrolls.
- Drag either handle of the slider to move that end freely, or drag the part between them to move the whole range and keep its length. Pressing the bare track brings the nearer handle there. The handles stay at least 0.5 s apart and within the song.
- Move the start and the end with − and +: 0.5 s per click, 5 s with `Shift` held.
- **Set to now** puts the start or the end where the song is. It is disabled while the clip's song is not the one playing.
- Mark while listening: `[` sets the start and `]` the end, also while the window is closed. Then press `e` to open the page with the marked part of that song. With only one of them set, the clip is 15 seconds long. The marks go when the song changes.
- A clip can be at most 3 minutes long; dragging and − and + keep the range within that.
- Songs without synced lyrics show a note in place of the list; the slider and the other controls still work.

## Quality
**Quality**, **Share** or **High**, picks the encoder settings. The page remembers it and the sizes until Encore closes. A note above the **Export** button says when the clip is longer than 90 s, and why a clip cannot be exported.

| Preset | Video | Audio | Target |
| --- | --- | --- | --- |
| Share (default) | H.264, CRF 20, bitrate capped so that the file averages at most 1.4 Mbit/s with its sound, in every format | AAC 128 kbit/s | Sending over WhatsApp, in a chat or as a status |
| High | H.264, CRF 19, no cap | AAC 192 kbit/s | Close to the rendered frames, for keeping the clip or posting where the platform re-encodes anyway |

WhatsApp on Android passes a video of up to about 1.4 Mbit/s on average through unchanged and re-encodes one above roughly 1.5 Mbit/s to 640×360, whatever its size in bytes. This behaviour is undocumented and can change. A chat and a status both send the clip as a video, and a status stops at 90 s.

Share makes the most of its bitrate with `-tune animation`, which suits flat, mostly still pictures, and a keyframe only every 10 s, as keyframes dominate the size of such a clip; it keeps to 4 reference frames, so that a 1080p file stays at H.264 level 4.0. High uses `-tune film` and a keyframe every 2 s. Both use x264's `medium` preset and auto-variance adaptive quantisation (`aq-mode=3`), which keeps dark, soft gradients from flattening into bands. Frames are converted to limited-range BT.709 YUV 4:2:0 with full chroma interpolation and tagged as BT.709, so colours match the display in players and browsers. Exported frames also carry a faint static grain (at most 2 of 255 levels, added over the blurred-art and gradient backdrops only, never over text, art or artist photos) that keeps the encoder from banding them; the live display has none.

## Audio
Audio is cut from the song's file (for MPD, in the MPD music directory; for an MPRIS player, the local file its track points to), with short fades, and can be turned off with the **Sound** switch, which is disabled when no audio file was found. The music directory comes from `MPD_MUSIC_DIR` (see [Configuration](configuration.md#environment-variables)), else `music_directory` in `$XDG_CONFIG_HOME/mpd/mpd.conf` (`~/.config/mpd/mpd.conf` when unset), `~/.mpdconf`, or `/etc/mpd.conf`. If the file cannot be found, the clip is exported without audio and the notification says so. MPRIS tracks that are not local `file://` files (streams, for example) are exported without audio: "no audio: the player's track is not a local file".

## Output
Files are written to `~/Videos/encore/` (override with `ENCORE_EXPORT_DIR`) and named `<Artist> - <Title> (1m05-1m35) 9x16.mp4`, with ` (2)`, ` (3)`, ... appended if the name is taken. Exports run one at a time. The Export page shows the progress with **Cancel** while it is open and has a clip; otherwise a notification does, and its × cancels the export. Clicking the "Saved" notification opens the folder.
