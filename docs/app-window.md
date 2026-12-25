# The app window
Everything besides the now playing display itself is in one window that opens over it: the songs around the current one, the display's settings, lyrics, clip export, the keyboard shortcuts and some facts about Encore. The display keeps running behind it.

## Opening and closing
- `Tab` opens the window on the page it showed last, at first Home, and closes it again.
- With the mouse, move the pointer: a menu button appears in the top-left corner of the display and opens the window on a click. It goes 2 seconds after the last movement, unless the pointer rests on it.
- `Shift`+`y` opens the Lyrics page, `e` Export, `?` Shortcuts and `d` About. While the window is open these keys switch to their page, or close the window when that page shows already. `1` to `6` switch between the pages in the order of the navigation.
- `Tab`, `Esc` or a click outside the window closes it. That click does not play or pause the song.

The other [keyboard shortcuts](../README.md#keyboard-shortcuts) work while the window is open, with these exceptions:

- On the Lyrics and Export pages, the keys that change the display, and `f`, `c` and `q`, do nothing. The Lyrics page also has [keys of its own](lyrics.md#the-lyrics-page).
- While a text field has the keyboard, only `F11` works, and `Esc` leaves the field.
- In the [sync view](lyrics.md#sync-view) of the Lyrics page, only `Tab`, `Shift`+`y`, `F11` and the view's own keys work. `Esc` goes back to the editor, and a click outside the window does nothing.

## Navigation
The panel on the left lists the pages: **Home**, **Display**, **Lyrics**, **Export**, **Shortcuts** and **About**. At its foot are **Fullscreen** (**Leave fullscreen** while Encore fills the screen) and **Quit Encore**.

A click on the logo at the top folds the panel to its icons, which leaves more room for the page, and another click unfolds it. The choice lasts until Encore closes. When Encore's own window is narrow, the panel starts folded, and where there is no room for the names it stays folded.

## Controls
The bar below the page is the same on every page:

- Previous song, play or pause, and next song.
- The current song with its position. Click or drag along the line at its foot to seek; under the pointer the line gets thicker and the song's length shows below the position.
- Shuffle and repeat, in the accent colour while they are on.
- The [volume](players.md#volume) of the player. A click on the button opens a slider, and turning the mouse wheel over the button or the slider changes the volume by 5 percent a step. `Esc` closes an open slider before it closes the window.

In a narrow window the bar leaves out the title and artist first, then the volume, then shuffle and repeat, and at last the cover, the position and the line to seek.

## Look
The window is see-through: the display shows faintly behind it, blurred and tinted. The tint and the accent colour come from the album cover, also while the display takes its colours from the artist image. With [album colours](layouts.md#album-colours) off, or without a cover, the window is grey.

**Window theme** on the Display page makes the window dark or light, or has it follow the cover: light while the cover is bright, dark otherwise. The menu button and the notifications follow the same theme, the layouts and exported clips do not.

Notifications are in the bottom-right corner, or at the top while the window is open.

## Pages

### Home
The cover of the current song, with those of the songs around it: up to two on each side, fewer where the page is narrow. The next songs are on the right and the ones before on the left. A click on a song that is in MPD's queue plays it.

- With MPD's shuffle on, only the next song is known. The songs on the left are then those that played since Encore started, and so they are when MPD removes songs after playing (`consume`).
- MPRIS players do not tell what comes next. Only songs that played since Encore started show, and a click does not play them.

While nothing plays, the page says what Encore is waiting for.

### Display
The settings of the display, which change at once and do the same as their keys:

- **Layout**, **Lyrics** and **Display font**. The Lyrics section offers the alignment, flow or way of writing that the layout has. A font that was not found cannot be chosen.
- **Window theme**: **Dark**, **Light** or **Follow cover**.
- **Picture**: **Album colours**, **Moving backdrop** (**Moving handwriting** in the Handwritten layout) and **Artist background**, which is set for each layout on its own.
- **On the display**: **Date and clock**, **Skip buttons** and **Mouse cursor**. While the cursor is off, it still shows while the window is open, and together with the menu button when the mouse moves.

A setting that the layout does not use is disabled and says why. Changes last until Encore closes; **Save as default** keeps them for the next start (see [Save as default](configuration.md#save-as-default)).

### Lyrics
Finds, edits, times and saves the lyrics of the current song: see [The Lyrics page](lyrics.md#the-lyrics-page).

### Export
Makes a video clip of a part of the current song: see [Exporting lyric clips](export.md).

### Shortcuts
A drawn keyboard on which every key that Encore uses has an icon and a word for what it does. Point at a key and the line below says in full what it does, with `Shift` too. The groups below the keyboard (Playback, Display, Lyrics, Export and App) light up their keys while you point at them, and a click keeps a group lit until the next click on it. Where the page is too narrow for words, the keys have icons alone and the full list stands below them, and in a small window there is only the list.

### About
Encore's version, and what helps to find out why something does not show: the size of Encore's window and its frame rate, the player followed, the song and its files, the lyrics found, and the source, MPD address and music folder in use. The address never includes a password.
