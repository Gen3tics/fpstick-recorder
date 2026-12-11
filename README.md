# FPStick Recorder

A small Windows program that records an Overwatch match and packs the frame and network timing for a run
page. It chooses, records, packs and sends. It draws no charts; the run page opens in the browser.

It is the recording half of FPStick (fpstick.com): FPS and tick, measured in a real match. The half that
judges a recording and draws the run page is not in this repository.

Status: beta. It records frame rate performance and, if switched on, game network stats. Inputs are not
recorded.

"Send" goes to fpstick.com over https, unless another address is typed into "Send to" on the last screen.
The server's certificate is checked against Mozilla's list of certificate authorities, which is built into
the program; nothing is sent to a server that cannot show a valid one. Plain http is taken only for a
server on the same PC or the same home network (addresses such as 192.168.x.x), never across the internet.

Not affiliated with or endorsed by Blizzard Entertainment or Intel. Running software beside a game is your
own decision under that game's terms; the sections below say exactly what this program reads.

## What it does when you press Record

1. Asks Windows for administrator rights, once. PresentMon cannot record without them.
2. Counts down five seconds, so you can get back into the game.
3. Starts Intel's PresentMon, unchanged, with the command the window shows. A sound says it has started.
4. Stops when the length you picked is over, when you press (or hold) your stop key, after 45 minutes,
   or when the game closes. A second sound says it has stopped.
5. Reads the file PresentMon wrote and packs the frame timing into `frames.fpsf` beside it.
6. Shows what would be sent and what stays on the PC. Nothing is sent before you press Send.

The stop key is read by asking Windows for that one key's state while a recording runs: ten times a second
if it has to be held, forty if a single press stops it. No other key is ever asked about (a digit also
counts on the number pad, so there it is two), and the recorder does not install a hook into the mouse's
or keyboard's input. A new stop key is learnt from a press in the recorder's own window ("Change"), the way any program
hears a key pressed in its window: a letter, a digit, an F key, a few named keys, or the mouse's wheel or
side buttons. (Until 0.1.2 "Change" asked Windows about every key in turn until one was down. That is also
how a keylogger listens, and it is gone since 0.1.3.)

## Game network stats

- **Packets.** Windows keeps its own record of every UDP packet a program sends or receives. The recorder
  listens to it while recording and keeps, for the game's process only, each packet's time, direction and
  size. It never sees what is in a packet. The times are on the same clock PresentMon stamps frames with.
- **Nothing is asked or sent in the background.** The recorder talks to a server on two occasions only, both a
  click of yours: Send, and "Check for a newer one" at the foot of the first screen. The check asks the server
  recordings are sent to (`/api/site`) which recorder version is current and carries nothing about you or
  the PC. A Send's answer names the current version too, so after a Send the recorder can say that a newer one
  is out without asking again. It never downloads or replaces anything itself: it opens the download in your
  browser.
- **Nothing is sent while recording.** Until 0.1.2 the recorder also looked up the way to the game's server
  and pinged three routers on it; that is gone since 0.1.3.
- **Addresses** are used while recording, to tell the server's packets from others. They are never written
  to a file.

## What is in a recording's folder (Documents\Recorder\<date and time>)

- `frames.csv`: PresentMon's own file. It stays on the PC.
- `frames.fpsf`: the packed frame timing. This is what Send sends.
- `udp.csv`, `net.json`: the network stats, if switched on. Remote ends are numbered; there are no
  addresses in them. Send packs the match server's rows of `udp.csv` (format FPSN1, described at the top
  of `framedata/src/net.rs`) and sends that with the frames: when each packet passed, which way, how
  large. Packets to other remote ends stay on the PC. (A recording made before 0.1.3 may also hold
  `ping.csv`, the route pings of that time; it is sent with such a recording.)
- `run.json`: when it was recorded, the command that ran, what you chose (the mode, and the map for a 5v5
  or 6v6 match or the import code for a custom game), the CPU model, graphics card model, the graphics driver's version (read from Windows' registry: NVIDIA's own
  number such as 621.01 for an NVIDIA card; for other cards the maker's number if the driver wrote one, else
  Windows' version of the driver), how much memory
  is fitted and the screen mode read from the PC, and the graphics settings from the game's own settings
  file (`Documents\Overwatch\Settings\Settings_v0.ini`, the sections named "Render"), read when the
  recording starts and again when it ends. Send includes the lines of that section (about 45, such as
  texture detail, effects quality, the frame cap and the window mode), so that runs made at different
  graphics settings are not compared as if they were alike. No other section of that file is read. The
  game writes only settings that differ from its defaults, so a setting that is missing is at its default.
  After Send it also holds the run page's address and the key that deletes the run there.

## Your runs

The window has two tabs, "Record" and "Your runs". "Your runs" lists every recording kept in `Documents\Recorder`, newest first:
when it was made, how long it ran, the mode and map you chose, and whether it was sent. For a run that
was sent, "Open run page" opens its page again (with its delete key, so the page offers Delete even in a
browser that has never seen the run) and "Copy link" copies the page's address without the key, to give
to someone else. The list is read from the `run.json` files alone; no server is asked. Deleting a
recording's folder takes it off the list and does not delete the run from the site.

## Building

Rust (stable) is all it needs: `cargo build --release` in this folder. The tests run anywhere:
`cargo test`, and `cargo test --manifest-path framedata/Cargo.toml` for the reader and packer.

`framedata` is the part that reads PresentMon's file and packs it (format FPSF1, described at the top of
`framedata/src/pack.rs`; the network timing is format FPSN1, in `framedata/src/net.rs`). The server that
judges a recording uses the same crate to unpack it, so the two agree on the formats by construction.

Other commands, for checking: `recorder info`, `recorder pack IN.csv OUT.fpsf`, and `recorder nettest`,
which sends five packets to this PC itself and checks that the network record reports each one exactly.

## Licence

MIT or Apache-2.0, at your choice: see `LICENSE-MIT` and `LICENSE-APACHE`.
PresentMon is Intel's, under the MIT licence. It is not part of this repository and is not shipped with the
recorder: the recorder starts the PresentMon that is installed on the PC.

## What it costs while recording

While the game is being recorded the recorder does only what the recording needs.

- **The window** is drawn once in a paused state and not again; no timer, no counters.
- **The recording thread** is asleep in Windows, waiting on PresentMon's process. It wakes 10 times a second to
  ask whether the stop key is down (40 times if a single press stops it). It runs below ordinary priority.
- **The stop key is asked for, not listened for.** A hook would sit in the path of every mouse and keyboard
  event; raw input would wake the recorder for every mouse report.
- **Game network stats:** Windows is asked for the four UDP events only, so other programs' traffic never
  reaches the recorder. The thread that reads them runs below ordinary priority; the events are stamped by
  Windows when they happen, so reading them late changes nothing. Nothing is written to disk until the
  recording has ended.
- Lists are sized for half an hour before the recording starts, so nothing is moved in memory during play.

Measured on the first PC (Ryzen 7 9850X3D) over 20 seconds of recording a test window, from Windows' count
of processor cycles (the command-line recorder, whose own loop adds 4 wake-ups a second the window does not have):

| | Processor time in 20 s | Wake-ups a second |
|---|---|---|
| Frames, stop key held for a second | 1.8 ms (0.009 % of one core) | 12 |
| Frames, stop key pressed once | 3.5 ms | 35 |
| Frames and network, two routers pinged (until 0.1.2) | 21 to 24 ms (0.11 %) | 55 |

Nearly all of that last figure was the pings, which are gone since 0.1.3; frames and network without pings
has not been measured again.

The system timer step stayed at 15.625 ms before, during and after: the recorder does not raise the timer
resolution. PresentMon's own cost is not in these figures, and none of this was measured with the game running.
