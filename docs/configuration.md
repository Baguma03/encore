# Configuration

## Configuration file
Startup settings live in `~/.config/encore/config.toml` (`$XDG_CONFIG_HOME/encore/config.toml` when `XDG_CONFIG_HOME` is set). On first launch Encore writes a starter file there with every setting commented out at its default; an existing file is never overwritten. Every key is optional:

```toml
layout = "encore-classic"   # encore-classic | classic | vibrant | blend | handwritten
lyrics = true
lyrics_online = true        # LRCLIB and KuGou lookups
artists_online = true       # TheAudioDB and Deezer artist image lookups
lyrics_align = "right-left" # left | center | right | right-left
lyrics_flow = "scrolling"   # classic | stacked | scrolling
lyrics_writing = "live"     # ahead | highlight | live
motion = true
artist_bg = true            # unset: on for Encore Classic, off for the others
tint = true
window_theme = "cover"      # dark | light | cover
skip_buttons = true
clock = true                # date and clock overlay at startup
export_dir = "~/Videos/encore"
display_font = "Figtree"    # bundled Figtree, an installed family or a font file
display_fonts = ["Figtree", "Inter", "~/.local/share/fonts/Poppins-Regular.ttf"] # cycled with u
up_next_font = "Inter"      # unset: follows the display font
up_next_size = 1.0          # multiplier of the Up next card's text
source = "auto"             # auto | mpd | mpris
mpris_player = "spotify"    # substring of the player's bus name; unset: any player

[mpd]
host = "localhost"          # "password@host" for a server with a password
port = 6600
music_dir = "~/Music"
```

Each setting takes the same values as the environment variable of the same meaning ([below](#environment-variables)), and an environment variable that is set overrides the file. Only the [text sizes](#text-sizes) of `display_fonts` entries have no variable. Settings left out use their defaults. A key that is unknown or has an invalid value is skipped with a warning in the log, and a file that is not valid TOML is ignored as a whole, so a mistake never stops Encore from starting. Settings changed while Encore runs last until it closes, unless they are saved as the default.

## Save as default
**Save as default** on the [Display page](app-window.md#display) of the app window writes the display's current settings to the configuration file, so that Encore starts with them. The button is enabled when one of these settings differs from what Encore started with or last saved, and only those that differ are written:

- `layout`, `display_font`, `window_theme`, `clock`, `skip_buttons`, `tint` and `motion`.
- `lyrics`, `lyrics_align`, `lyrics_flow` and `lyrics_writing`.
- `artist_bg`.

The mouse cursor is not saved. Everything else in the file is set there by hand.

- **For all layouts**: the file has one `lyrics_align` and one `artist_bg`. Saving writes the value of the layout on screen, if that has the setting, and at the next start every layout that has the setting uses it. Until then, the layouts whose own value was not changed since the start or the last save take it over as well; a value changed in another layout stays there and still counts as a change.
- **Fonts**: when neither the file nor a variable lists `display_fonts` and the font Encore started with is not Figtree, a changed display font also writes a `display_fonts` list, so that `u` still reaches the earlier one.
- **The rest of the file stays as it is**, comments included. A setting that is commented out gets its line below the comment. The file is read again for each save, so changes made to it in the meantime are kept. A missing file is created first.
- **Environment variables** still win over the file. When a variable overrides a setting that was saved, the notification names it.
- **When saving fails**, the file stays as it was, and a notification says why: the file is read-only, for example, or is not valid TOML, with the line to correct. The settings stay in use until Encore closes, and the button stays enabled.

## Genius token
The [Genius notes](genius.md) need an access token in a file of its own, `~/.config/encore/genius-token` (`$XDG_CONFIG_HOME/encore/genius-token` when `XDG_CONFIG_HOME` is set), with mode 600. There is no setting or environment variable for it, and `lyrics_online` and `artists_online` do not affect it: the file turns the feature on. It is read when Encore starts.

## Environment variables
Environment variables override the [configuration file](#configuration-file). The `ENCORE_*` variables also accept an `MPD_DISPLAY_*` spelling (for example `MPD_DISPLAY_LAYOUT`) when the `ENCORE_*` variable is unset.

| Variable | Description |
| --- | --- |
| `MPD_HOST` | MPD server host (unused when `ENCORE_SOURCE=mpris`). Defaults to `localhost`. For a server with a password, use `password@host`. |
| `MPD_PORT` | MPD server port. Defaults to `6600`. |
| `MPD_MUSIC_DIR` | The MPD music directory. Enables sidecar lyrics files next to the audio files and audio in exported clips. If unset, `music_directory` is read from `$XDG_CONFIG_HOME/mpd/mpd.conf` (`~/.config/mpd/mpd.conf` when unset), `~/.mpdconf`, or `/etc/mpd.conf`, whichever exists first. |
| `ENCORE_EXPORT_DIR` | Output folder for exported clips. Defaults to `~/Videos/encore`. |
| `ENCORE_LAYOUT` | `encore-classic`, `classic`, `vibrant`, `blend` or `handwritten`. Defaults to `encore-classic`. |
| `ENCORE_LYRICS` | `on` or `off`. Defaults to `on`. |
| `ENCORE_LYRICS_WRITING` | `ahead`, `highlight` or `live`: whether the Handwritten layout writes each line while the one before it is sung, does so and draws a highlighter over the line being sung, or writes each line as it is sung itself. Defaults to `highlight`. |
| `ENCORE_MOTION` | `on` or `off`: the moving backdrop, and in the Handwritten layout the writing of the lyrics and the drawings before the first line and in place of missing Genius notes. Defaults to `on`. |
| `ENCORE_ARTIST_BG` | `on` or `off`: the artist background in every layout that can show it (Blend and Handwritten always use the cover). Defaults to on for the Encore Classic layout and off for the others. |
| `ENCORE_TINT` | `on` or `off`: [album colours](layouts.md#album-colours) for text, icons and bars. Defaults to `on`. |
| `ENCORE_WINDOW_THEME` | `dark`, `light` or `cover` (light while the song's cover is bright, otherwise dark): the look of the [app window](app-window.md#look) and notifications. The layouts and exported clips do not follow it. Defaults to `dark`. |
| `ENCORE_SKIP_BUTTONS` | `on` or `off`: previous/next buttons beside the Encore Classic layout's progress bar. Defaults to `on`. |
| `ENCORE_LYRICS_ALIGN` | `left`, `center`, `right` or `right-left` (the right-hand column with left-aligned lines): alignment of the lyrics in the Encore Classic and Blend layouts. Defaults to `right` in both. |
| `ENCORE_LYRICS_FLOW` | `classic`, `stacked` or `scrolling`: how synced lyrics move in the Encore Classic and Blend layouts. Defaults to `stacked`. |
| `ENCORE_ARTISTS_ONLINE` | Set to `0`, `off`, `false` or `no` to disable online [artist image](artist-backgrounds.md) lookups (TheAudioDB and Deezer). Enabled by default. |
| `ENCORE_LYRICS_ONLINE` | Set to `0`, `off`, `false` or `no` to disable online lookups (LRCLIB and KuGou) and the search on the Lyrics page. Enabled by default. |
| `ENCORE_SOURCE` | `auto`, `mpd` or `mpris` (case-insensitive): [where playback is read from](players.md#source). Defaults to `auto`. |
| `ENCORE_MPRIS_PLAYER` | Case-insensitive part of an MPRIS player's name (for example `spotify`, `firefox`, `vlc` or `mpv`) to follow. Defaults to any player. |
| `ENCORE_CLOCK` | `on` or `off`: the date and clock overlay at startup (`t` toggles it). Defaults to `on`. |
| `ENCORE_DISPLAY_FONT` | The [display font](#display-fonts) at startup. Defaults to the first entry of `ENCORE_DISPLAY_FONTS`, else `Figtree`. |
| `ENCORE_DISPLAY_FONTS` | Comma-separated [display fonts](#display-fonts) that `u` and `Shift`+`u` cycle through, for example `Figtree,Inter,~/fonts/Poppins-Regular.ttf`. Defaults to `Figtree` and the startup font. Names only: it replaces the file's `display_fonts`, and with them their [text sizes](#text-sizes). |
| `ENCORE_UP_NEXT_FONT` | The [Up next card's font](#up-next-card), in the forms of a display font entry. Defaults to following the display font. |
| `ENCORE_UP_NEXT_SIZE` | Multiplier of the [Up next card's](#up-next-card) title and artist text, above `0` and at most `4`. Defaults to `1`. |
| `WGPU_BACKEND` | `vulkan` or `gl`: the [graphics backend](#graphics-backend) to draw with. Defaults to Vulkan when the graphics chip offers it, OpenGL otherwise. |

## Graphics backend
Encore draws with Vulkan when the graphics chip offers it, and with OpenGL otherwise. `WGPU_BACKEND` chooses the backend instead, for the window and for [exported clips](export.md), for example `WGPU_BACKEND=gl encore`. It has no setting in the configuration file.

The values are `vulkan` (or `vk`) and `gl` (or `opengl`, `gles`), in upper or lower case; `vulkan,gl` allows both. Only the named backends are tried. A value that names no backend the system can use, including an empty or misspelled one, ends Encore with an error at startup. In a list, an unknown name is skipped with a warning as long as another name is known.

Without `WGPU_BACKEND`, the log can show `Exiting because of error: ...` when Vulkan cannot be used; if the window then opens, the line is harmless.

## Display fonts
The [display font](layouts.md#display-font) sets the now playing display and exported clips; the app window and notifications always use the bundled Lexend Deca. `display_font` picks the font at startup and `display_fonts` lists the fonts `u` cycles through (`Shift`+`u` goes backwards). Each entry is one of:

- `Figtree`: the bundled font, the default.
- The family name of an installed font, such as `Inter` or `DejaVu Sans`, found with fontconfig's `fc-match` (from the `fontconfig` package, present on most desktops). Its regular and bold styles are used; a family without a bold style uses its regular one for both, and a variable font is set at weights 400 and 700. A name fontconfig does not know is skipped with a warning in the log, rather than replaced by a look-alike, and without `fc-match` only `Figtree` and font files work.
- The path to a `.ttf` or `.otf` file (also `.ttc` and `.otc` collections, which use their first font), with `~` for the home directory. A file whose name contains `Regular` takes its bold face from the file beside it with `Bold` in its place, such as `Poppins-Bold.ttf` next to `Poppins-Regular.ttf`; otherwise the one file serves for both.

```toml
display_font = "Inter"
display_fonts = ["Figtree", "Inter", "~/.local/share/fonts/Poppins-Regular.ttf"]
```

When `display_fonts` is unset, the list holds `Figtree` and `display_font`; a list without `display_font` gets it added at the front. In `ENCORE_DISPLAY_FONTS` the entries are separated by commas, so a file whose path contains a comma can only be listed in the configuration file. Entries that cannot be used are skipped, and an unusable startup font falls back to Figtree. The startup font loads before the window first draws; the other entries are looked up in the background, and switching to one still loading waits for it. The font chosen with `u` or on the Display page lasts until Encore closes, unless it is [saved as the default](#save-as-default).

### Text sizes
Some fonts render far larger than others at the same size, so an entry of `display_fonts` can be a table that gives its font its own text sizes. Tables and plain strings mix freely:

```toml
display_fonts = [
  "Figtree",
  { display_font = "Druk Wide Bold", lyrics_size = 0.7, title_size = 0.8 },
  { display_font = "Monument Extended", lyrics_size = 0.75, artist_size = 0.9, clock_size = 1.1 },
]
```

`display_font` names the font in any of the forms above and is required. The sizes are optional and independent of each other:

| Key | Text it sets |
| --- | --- |
| `title_size` | The song title. |
| `artist_size` | The artist name. In the Classic and Vibrant layouts the album beside it keeps its size. |
| `lyrics_size` | The lyrics in every flow, with the spacing between lines, and the "Searching lyrics…" note. |
| `clock_size` | The clock and the date above it. |

Every size is a multiplier of the element's default size, not a size in pixels, because the layouts derive their text from the window and exported clips render at other resolutions: `1.0` is the default and `0.7` is 70%. Integers work as well as decimals, and a size left out means `1.0`. The album, the elapsed and remaining times, the Up next card and the "Nothing playing" and waiting messages have no size here, except that the Encore Classic layout shows "Nothing playing" in the title's place and at its size; the interface font's text is never affected. Text that shrinks to fit its space, such as a long title, still does so from the scaled size.

Sizes follow the font. `u` applies the sizes of the entry it switches to once that font is installed, so a font still loading keeps the shown font and its sizes on screen, and so does one that turns out unusable. `display_font` picks the matching entry, ignoring case, with its sizes; a startup font that is not listed uses the default sizes. An unusable startup font falls back to Figtree, at the sizes of Figtree's own entry if it has one. When a font is listed twice, the first entry counts, sizes included.

A size that is not a number above `0` and at most `4` is skipped with a warning and that element keeps its default size. An unknown key in a table is ignored with a warning, a table without a usable `display_font` is skipped with a warning, and the rest of the list stands. An entry that is neither a string nor a table invalidates `display_fonts` as a whole.

Sizes exist only in the configuration file. `ENCORE_DISPLAY_FONTS` holds names alone, and when it is set the file's sizes do not apply; `ENCORE_DISPLAY_FONT` only picks the startup entry, so with the file's list its sizes still apply.

### Up next card
The [Up next card](layouts.md) has settings of its own, independent of the `display_fonts` entries:

```toml
up_next_font = "Inter"
up_next_size = 0.9
```

- `up_next_font` takes the forms of a display font entry. Left unset, the card follows the current display font, `u` included. Set, it stays when `u` changes the display font. A font that cannot be used is skipped with a warning in the log, and the card follows the display font.
- `up_next_size` multiplies the card's title and artist text, `1.0` being the default, above `0` and at most `4`; integers work too. Above `1.0` the cover, the spacing and the card's width grow with the text, up to the width of the window. Below it the card stays as it is and only the text shrinks. The `u` key leaves it alone.

In the Classic and Vibrant layouts a card that would meet the date and clock at the top of the window moves below them.
