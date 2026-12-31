# Lowglow

A small native Spotify player: glass panels over an aurora tinted by the album cover, lyrics that
light up word by word, beat-matched crossfades, and fourteen full-screen scenes. No embedded browser.

A home page brings together recent songs, picks from your likes, mixes and playlists.
Profiles show someone's public playlists, artist pages show top songs, releases and the songs
you like, and both have a follow button.
Right-click a song to play it next, queue it, save it or go to its artist. The queue also shows what
was played last. On Windows, media keys and the system's media popup work.

Also: ten-band equalizer with effects, mini player, sleep timer, local files (MP3, FLAC, OGG, WAV,
M4A), Discord status, a yearly recap and six languages.

Needs Spotify Premium (except for local files) and a GPU with OpenGL 3.3.

    lowglow            # sign in with your browser
    lowglow --demo     # offline demo, no account

| Key | Does |
| --- | --- |
| Space, N, P | play/pause, next, previous |
| ← → / ↑ ↓ | seek 5 s / volume |
| Ctrl+K or / | search, or paste a Spotify link |
| M | mini player (drag it anywhere) |
| L | lyrics |
| F, then V | full screen, next scene |
| Esc | back |

## Get it (Windows)

Download [Lowglow-0.6.1.exe](https://github.com/2020Suckedalot/lowglow/raw/main/download/Lowglow-0.6.1.exe)
and run it. **Settings > Add to desktop** gives it a fixed place and an icon. When a newer version is
out, an **Update now** button appears; one click fetches it from this page, checks it and restarts.

## If songs stay silent

Spotify refuses playback keys to some accounts when another app asks with its own player, even with
Premium ([librespot #1649](https://github.com/librespot-org/librespot/issues/1649)). Lowglow then
opens **Settings > Spotify's own player**, which walks you through using
[Soloist](https://github.com/spotify/soloist), Spotify's official player for this purpose:

1. Download it from Spotify (one button).
2. Make a key at <https://developer.spotify.com/dashboard/soloist> and paste it. Keep it private.
3. In the Spotify app, on the same network, open the devices list and pick **Lowglow** once.

Lowglow then controls Soloist. Soloist makes the sound itself, so the equalizer, effects and
crossfade do not apply. On Windows the visuals listen to Soloist's sound (or, if Windows does not allow that, to what the speakers play; nothing is recorded); elsewhere they move on
their own. Soloist is not part of Lowglow, has its own terms, and each build of it expires after 90
days; Lowglow then asks you to download the new one.

What went wrong is written to `lowglow.log` next to the login (Settings > Open log folder). It holds no passwords or keys.

## Build

    cargo build --release                                  # Linux needs libasound2-dev; macOS is untested
    cargo build --release --target x86_64-pc-windows-gnu --target-dir target/win   # Windows, from Linux with mingw-w64

macOS: put the project on GitHub and run the "Build" workflow, or run the first command on a Mac.

## Release

Raise `version` in `Cargo.toml`, build for Windows and run `./release.sh`. It puts the build in
`download/` with `latest.txt` (version, SHA-256, size), which running copies look at when they start
and every six hours. Commit and push to publish it.

## Discord status

Discord needs an application to show the status under. Create one (free) at
<https://discord.com/developers/applications>; its name is what friends see. Copy its Application ID
into Settings > Discord status and switch it on.

## Good to know

- Your year counts what you play in Lowglow, from the day you start. It is a plain text file
  (`history.tsv`) next to the login and is never uploaded.
- Small album pictures are kept in the `covers` folder next to the login; the oldest go first.
- Local files: your Music folder, plus anything dropped onto the window. Lyrics come from the file's
  tags or a `.lrc` file beside it.

- Playback uses [librespot](https://github.com/librespot-org/librespot), an unofficial Spotify client
  library. Spotify does not endorse it, and its terms may not allow it. Use it at your own risk.
- Sign-in happens on Spotify's site. Lowglow never sees the password; a reusable login is kept in
  `%APPDATA%\lowglow`, `~/Library/Application Support/lowglow` or `~/.local/share/lowglow`.
- Lyrics come from Spotify, then from lrclib.net, which receives the song's title, artist, album and
  length. Both time whole lines, so the timing of single words is an estimate.
- Not affiliated with Spotify. Fonts: Inter (OFL), icons: Lucide (ISC), emoji: Twemoji
  (artwork CC BY 4.0, font Apache 2.0); licences are in `assets/`.
