# Genius notes
The [Handwritten layout](layouts.md) can print what [Genius](https://genius.com) says about the song beside the lyrics: its About text and annotations on single lines. It needs a Genius access token; without one the feature is off.

## Setting up
1. Create an API client at [genius.com/api-clients](https://genius.com/api-clients) and get its client access token.
2. Put the token, and nothing else, into `~/.config/encore/genius-token` (`$XDG_CONFIG_HOME/encore/genius-token` when `XDG_CONFIG_HOME` is set), readable by you only. This creates the empty file with mode 600, to paste the token into with an editor:
   ```
   mkdir -p ~/.config/encore
   install -m 600 /dev/null ~/.config/encore/genius-token
   ```
3. Restart Encore.

The file is read once, when Encore starts, so adding, changing or removing it takes effect after a restart. To turn the feature off, remove the file and restart.

## Where the notes show
The notes are on the right half of the window, in the Handwritten layout, in windows wider than 1.2 times their height, while a song is playing or paused. 16:9 [clips](export.md#look) exported in the Handwritten style have them too, as the display does at the same position in the song, unless the **Genius notes** switch of the [Export page](export.md#look) is off; other clips have none.

- An **annotation** appears when the line it explains is sung, level with that line or higher when there is no room below, and stays until the next one, or until it has been read and the About text goes on. With an enlarged [Up next card](configuration.md#up-next-card) it can start lower than the line, because the card's place stays free. It is headed by the first line of the words it explains that is, at least by half, in the lyrics line it stands beside, or else by their first line.
- The **About** text, headed "About this song", opens the song and stays until the first annotation that comes after there was time to read it, or all through a song without annotations. It goes on, where it stopped, when an annotation has been read, if at least 8 seconds are left until the next one or the end of the song and its next sentence can be read in them. Without synced lyrics, or with lyrics hidden (`y`), it is the only note.

Every text stays for as long as it takes to read, at 18 characters a second and for 5 seconds at least, unless the song ends before. A text for which there is more time shows more sentences, up to a limit. A long text is cut after a sentence, or shortened, and set a little smaller if needed. In a window with too little room for it, nothing is shown.

Both kinds end with the credit "Genius". Clicking it opens the song's page on genius.com in the default browser, through `xdg-open`, and does not pause the song; under the pointer it is as clear as the text. In a clip, or when Genius gave no address for the song, it is plain text.

## Drawings in place of missing notes
When Genius has nothing for the song, the small drawings that pass the time [before the first line](layouts.md) take turns in the place of the notes, at about half their usual strength. That is the case when:
- the song was not found, or has no artist or title to look it up by;
- it has neither an About text nor an annotation that could be placed on the lyrics;
- it could not be asked for: without a connection, after too many requests, or because Genius refused the token.

There are none without a token, while the song or its lyrics are still looked up, or when there are texts that find no time to show. In [exported clips](export.md) and in windows without notes there are none either.

They begin 2 seconds after the drawing before the first line has gone, or 0.4 seconds into the song where there is none. Each has 40 seconds, then the next one follows, starting with the one after the song's own. When less than 15 seconds would be left for the last one, the one before it stays until the end of the song. When a later attempt finds texts, the drawing fades out before they appear. With motion off (`b`), the first drawing stands still for the whole song.

## Which annotations are used
Only annotations that the artist wrote or confirmed, or that Genius marks as accepted, are used, one for each annotated passage. Web addresses, picture captions and quotations introduced by a colon are left out of the texts.

Each annotation is placed by finding the words it explains in the song's [synced lyrics](lyrics.md). An annotation can be missing because:
- The lyrics differ from those on Genius. A passage of five words or fewer has to be there word for word (one slip of spelling is allowed from four words on); a longer one may differ in a quarter of its words.
- A passage of five words or fewer occurs in lines that read differently, so it is not clear which one is meant.
- Its line is sung while the opening About text is being read, which takes 5 to about 31 seconds.
- It comes too close to another one or to the end of the song. Each gets the time it takes to read its first sentences, 5 to about 23 seconds, before the next annotation and before the end of the song; where they compete, Encore shows as many as fit, preferring the artist's own and then the ones with more votes.

A passage that is sung more than once, such as a chorus, has its annotation at one of those places only, usually the first.

## Which song is used
A song needs an artist and a title; without a title tag, the file name is the title. Genius's title has to be the same apart from featured artists and endings such as "Remastered". Featured artists in brackets, as in "Tide (feat. Ilse)", never matter; without brackets, as in "Tide feat. Ilse", or after "with", they are part of the title unless the artist tag or Genius's credits name them, so "6 Ft Deep" is not "6 Ft Under". Genius's credits have to include the artists of the tag. When several songs fit, or the title is one like "Intro" or "Skit", the album decides. When it is still unclear, no notes are shown.

Some songs are missed for this reason, among them:
- An artist tag like "A featuring B" or "A vs. B".
- An artist with a comma in the name, together with another artist.
- A title like "Tide feat. Ilse" when neither the artist tag nor Genius names Ilse as an artist.

## What is sent
Encore's requests go to `api.genius.com` only, over HTTPS, with the token and the user agent `encore/<version>`. They are made in two cases only:
- While the Handwritten layout is on screen in a window wider than 1.2 times its height and a song is playing or paused: for that song and, once its lookup has ended, for the next one.
- While the [Export page](export.md#look) shows with the Handwritten style, 16:9 among the sizes and the **Genius notes** switch not turned off: for the clip's song, whatever layout is on screen and whatever is playing by then. The switch is on for every new clip. While the app window is closed or on another page, nothing is sent for the clip.

A lookup under way is finished when none of this holds any more, but songs that were still waiting for their turn are not looked up any more. Nothing is sent for a song whose saved answer is still in use.

A search sends the first artist of the artist tag and the title without featured artists and release notes. When several songs fit equally well, or the title is one like "Intro", up to three of them are asked for by their Genius ids, to compare their albums with the album tag. The About text and the annotations are then asked for by the song's Genius id.

When Genius refuses the token, nothing more is sent until Encore restarts, and cached answers are still shown. When Genius reports too many requests, nothing is sent for 10 minutes, for any song. After another failure, that song is asked for again no sooner than 2 minutes later.

Encore itself never contacts genius.com. Only a click on the credit does, by opening the song's page there in the browser.

## What is kept
Answers are saved in `~/.cache/encore/genius/` (`$XDG_CACHE_HOME/encore/genius/` when `XDG_CACHE_HOME` is set), one file per artist tag, title and album: the song's Genius id, the address of its page, the About text, and the annotations with the words they explain and their votes.

An answer is used for 30 days, or 7 days for a song that was not found; then the song is asked for again, and an older answer still shows if that fails. A saved answer without a record of the page's address is asked for again in the same way, whatever its age. The files are not removed automatically; the folder can be deleted safely. Without the token file, cached answers are not shown.

The names that sign the page do not come from these requests: they are [pasted on the Lyrics page](lyrics.md#performers) and need no token.
