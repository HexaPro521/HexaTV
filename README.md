# HexaTV

A light player for live television from the internet (IPTV), for Windows, Linux, Android, Android TV and the browser.
It has no channels of its own: you bring a list from your provider, or one that is free to watch.

## What it does
- Opens M3U lists, from a link or from a server with user name and password. Several lists at once.
- Stays quick with 100,000 channels: groups, search, favourites, and what you watched lately.
- **Set up with a phone:** the TV shows a code and a short address. Open it on a phone in the same Wi-Fi, paste the link there, and
  the channels come up on the TV.
- The guide (XMLTV, also zipped): what is on now and next, and a timetable. It is read in pieces, so very large ones work.
- **Sleep** turns the channel off after 30, 60, 90 or 120 minutes. In the last minute, any key or touch keeps it on.
- **Last** goes back to the channel before.
- If a channel stops, it tries again by itself, and also the other common form of the address (`.ts` and `.m3u8`).
- A link such as `https://hexapro521.github.io/HexaTV/#add&list=https%3A%2F%2F…` opens the website with a list.

## Keys
Arrows and Enter (OK) do everything. Enter starts a channel, and once more makes it large; there, up and down change the channel and
right goes to the last channel and
Escape (Back) goes back. Numbers choose a channel by its place. `F` large, `S` favourite, `L` last channel, `M` silent, `+` `-` volume.

## Limits
- Linux and macOS: channels open in mpv or VLC, one of which has to be installed.
- Browsers: many providers do not let websites read their lists or play their channels, and a secure website cannot open plain
  `http`. The apps have no such limits.
- No recording, no channel pictures, no subtitles or choice of sound track yet.
- Lists and passwords are kept on the device only, and are not encrypted there.
- **Choices** under Lists: start with the last channel, and move the times of a guide that is an hour off.

## Licence

HexaTV is free and open source under the [BSD Zero Clause License](LICENSE): use it, change it, share it or sell it, for any
purpose. Naming the author is welcome, but not needed. Libraries and fonts by other people keep their own licences, which are
in [THIRD-PARTY.txt](THIRD-PARTY.txt); pass that file on with the app.
