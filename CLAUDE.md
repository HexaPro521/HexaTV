# HexaTV

HexaTV plays live television (IPTV) for Windows, Linux, Android, Android TV and the browser, written in Rust with egui/eframe.
It is one of the Hexa apps, which look and work alike. `README.md` says what it can do.

## Code
- `m3u.rs`: the list of channels; all words are in one long text. `epg.rs`: the guide, read piece by piece.
- `source.rs`: links and logins, and what the page for phones (`setup.html`) sends. `setup.rs`: the small server of that page.
- `fetch.rs`: downloads in pieces. `player.rs`: the player of each system. `ui.rs`: the window; `remote.rs`: arrows in dialogs.
- `desktop.rs` starts it on a computer, `web.rs` with `web/bridge.js` in the browser and Android. `web/hls.js` is hls.js (light).
- Android: the player, the downloads (`/net`) and the page for phones are in `Software\Shared\android` (`MainActivity.java`).

## Rules
- It must stay light and quick with 100,000 channels: nothing may go through all of them for each picture, and lists on the
  screen draw only the rows that are seen.
- Never keep a whole guide in the memory. Always ask for compressed answers: some servers cannot send large guides otherwise.
- In the browser and on Android the picture is behind the window. Only `hole` stays unpainted; everything else gets a background.
- The page for phones is open only while its address is on the screen, and answers only to its code.
- Only http and https addresses reach a player. Links hold passwords: never log them, never send them anywhere else.
- Rows and the buttons at the top use `Sense::CLICK`, so that egui's own focus stays out of the way of `keys`.
- No channels or links to channels come with the app.
- Everything must work with arrows, Enter and Back, by touch at 390 x 844, and with a mouse.
- The look comes from `vendor/hexa-ui`, a copy of the shared `Software\Shared\hexa-ui`. Never edit the copy: change the
  shared one and run `Software\Shared\sync.ps1`. Without that folder, leave the shared look as it is and say so.
- For colours use `hexa_ui::Palette`. Dark is the default and greys stay neutral.

## Checks
- Run `cargo test` before every commit and, after touching `#[cfg]` lines or web code, build the website (`web/build.sh`).
- `tests/ui.rs` leaves pictures in `target/tmp/shots`. With `HEXATV_STREAM` (address of a list) it plays real channels.
- `HEXATV_GUIDE` and `HEXATV_LIST` (files) make `a_real_guide` read a real guide.

## Releases
- Releases and the website are made only with `Software\release.ps1`. Raise the version in `Cargo.toml` first.
- Commit every finished change once its tests pass. Push and publish only when asked.
- The `target` folder holds only build output.
- The code is public, under 0BSD (`LICENSE`): commit no private data, addresses or keys. After changing a library or font, run
  `python -X utf8 Shared/licence/make.py <App>` in the `Software` folder, which renews `THIRD-PARTY.txt`.
