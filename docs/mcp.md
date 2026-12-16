# planck for AI agents (MCP)

`planck-cli mcp` runs planck as a [Model Context Protocol](https://modelcontextprotocol.io) server on standard
input and output, or over HTTP with `--listen` ([Over HTTP](#over-http)). An agent (Claude Code, Claude Desktop, Cursor, VS Code, …) can then open thermograms, run any of
the viewer's commands, read temperatures and measurements, and look at the picture. The agent's client supplies
the model; planck calls no model and needs no key.

```sh
planck-cli mcp                                          # the folder it is started in
planck-cli mcp --read-root ~/thermograms --write-root ~/thermograms/out
planck-cli mcp --read-root ~/thermograms --write-root ~/thermograms --open ~/thermograms/IR_0001.jpg
```

The agent reads thermograms and analyses only in the **read root** and writes exports, saved analyses and
templates only in the **write root**. Each one not given is the folder the server is started in. A server
started without one of the flags in the home folder, in a folder holding it (`/home`) or at the file system's root
(`/`, `C:\`) refuses to start (exit code 2), as that would open everything below; give the folders there. It
also refuses when it can't tell where the home folder is (`HOME`, on Windows `USERPROFILE`, unset or empty). Any
other folder is taken as it is, a system folder too: start it where the agent should work. A folder so taken is
also known by the shell's spelling of it (`PWD`), so a path through a link to the project works as through the
project's own path.

`--open` takes its path like any other `planck-cli` argument: a relative one is from the current folder. A path
an agent gives a tool is different: a relative one is from the root concerned.

The server is not started by hand: the agent is given the command and starts it itself. Claude Code starts it in
the project's folder, so one setup for your user serves every project, each reading and writing in its own
folder:

```sh
claude mcp add --scope user planck -- planck-cli mcp
```

For clients that read an `mcpServers` object (Claude Desktop, Cursor), and others that may start the server in
another folder (often the home folder, where it refuses to start), give the folders as absolute paths:

```json
{
  "mcpServers": {
    "planck": {
      "command": "/abs/path/planck-cli",
      "args": ["mcp", "--read-root", "/abs/path/thermograms", "--write-root", "/abs/path/out"]
    }
  }
}
```

The folders are set when the server starts, not taken from the client's MCP *roots*: these are deprecated as of
protocol version 2026-07-28, which asks servers to take folders from their configuration.

## Over HTTP

With `--listen`, the server speaks MCP's Streamable HTTP on `/mcp` instead of standard input and output, for a
client that connects to a running server rather than starting one. It needs a token, taken from the environment
(not the command line, where other users of the machine could read it):

```sh
# Once: a token in a file only you can read.
rm -f ~/.planck-mcp-token && (umask 077 && openssl rand -hex 32 > ~/.planck-mcp-token)
# In your shell's profile, so the server's terminal and the client's share it:
export PLANCK_MCP_TOKEN=$(cat ~/.planck-mcp-token)
# The server keeps running (Ctrl-C ends it): start it in a terminal of its own, or in the background.
planck-cli mcp --read-root ~/thermograms --write-root ~/thermograms/out --listen 127.0.0.1:8765
```

The client then reads the token from the same environment. In a project's `.mcp.json` (Claude Code expands
`${…}` from its environment when it starts):

```json
{
  "mcpServers": {
    "planck": {
      "type": "http",
      "url": "http://127.0.0.1:8765/mcp",
      "headers": { "Authorization": "Bearer ${PLANCK_MCP_TOKEN}" }
    }
  }
}
```

`claude mcp add --transport http planck http://127.0.0.1:8765/mcp --header "Authorization: Bearer $PLANCK_MCP_TOKEN"`
works too, but it puts the token on that command's line for a moment and stores it in the client's configuration
as plain text.

- **The token** is at least 32 characters of visible ASCII, and every request carries it
  (`Authorization: Bearer …`); without it the reply is `401`. Anyone holding it can use the folders as the agent
  can.
- **This machine only**, unless `--allow-remote` is given: an address other machines reach is refused, as plain
  HTTP sends the token unencrypted. To reach the server from elsewhere, use an SSH tunnel
  (`ssh -L 8765:127.0.0.1:8765 host`), or a reverse proxy with TLS **on the same machine**, forwarding to the
  listener on `127.0.0.1` (no `--allow-remote`) with a `Host` it accepts (below). `--allow-remote` exposes the
  plain-HTTP listener itself: use it only where the path to it is encrypted otherwise (a VPN, a tunnel).
- **Not from web pages:** a request with an `Origin` header is refused (`403`), and on a loopback address the
  `Host` must be `localhost`, `127.0.0.1`, `[::1]` or the address listened on, with the port (on port 80 also
  without it), so a page can't reach
  the server through DNS rebinding. A client that runs inside a browser engine and sends an `Origin` (some desktop
  apps' web views) is refused too; use the stdio transport there.
- **One client at a time:** `initialize` starts a new planck session (with `--open`'s file opened in it) and gives
  it an `Mcp-Session-Id`, which every later request carries; the previous session ends. A request without the id is
  refused (`400`), one with another id gets `404` (initialize again, without an id). `DELETE /mcp` ends the
  session. A reply the client can be seen not to get (it closed the connection, or ended its sending side, before the
  reply was ready; or writing it failed) is said again where it matters: the next reply names the open file, if one
  is open. A client that ends its sending side and still waits gets no reply.
- **One request per connection.** Connections are read side by side, and the requests handled one after another:
  a tool call that waits for background work (up to 10 seconds) holds the next request until it is answered. A
  request is answered as `application/json`; a notification, or a response to the server, gets `202`; anything
  else (such as a batch, no `"jsonrpc": "2.0"`, an id or method of the wrong type, a response without an id) gets
  `400` with a JSON-RPC error, and never reaches the session; the server sends nothing unasked, so
  `GET /mcp` is `405`. A body is at most 1 MiB, sent with `Content-Length` (given once, in digits).
- **Slow clients:** a client has 10 seconds to send a request's head, which is checked (`Host`, `Origin`, the
  token) before the body is read (a client that asks for `100 Continue` gets it then); then 30 seconds for the
  body and 30 to read the answer. A client too slow gets
  `408`. Up to 16 connections are kept: when all are taken, a new one closes the oldest that hasn't shown the token,
  so clients without it that hold connections open can't keep one with it out. While 32 connections' threads still
  run (those just closed, ending), the new one waits up to a second for one to end. When all have shown the token,
  or the threads haven't ended by then, it gets `503` (or, while 16 others are being told so, is closed
  unanswered). A program that opens
  connections without end, faster than a client sends its head, can still crowd that client out: no number of
  places withstands a flood. On this machine such a program can as well use up the processor or memory; from
  elsewhere, keep the server behind a tunnel or proxy that limits connections.
- stdout stays empty; the start-up line (with the address, also when port 0 picked one) goes to stderr.

## Folders it may use

The server refuses to start without both folders, and each must exist.

- **Read root:** thermograms are opened, analyses applied (`analysis.apply`), reference images compared
  (`measure.compare`), emissivity images imported (`mask.importEmissivity`), report templates read
  (`report.loadTemplate`) and a panorama's frames read (`stitch.run`'s `paths`) only from here.
- **Write root:** exports (`export.*`, `measure.saveProfile`), report templates (`report.saveTemplate`), panoramas
  (`stitch.run`'s `path`) and saved analyses (`analysis.save` with a path) go only here. A panorama opens once
  written, so only when the write root is also inside the read root; else `run_command` fails, saying the
  panorama was written but doesn't open (the tool `stitch_report` then gives what was made). `analysis.save` without a path writes `<file>.planck.json` beside the thermogram, so it works only when
  the thermogram's folder is inside the write root too. To allow this, give the same folder for both roots.

A relative path is taken from the root concerned. On Windows, for reading and writing alike, a last name with a `:`
(a drive, as in `sub\C:x.csv`, or a data stream, as in `x.csv:s`) is refused, and so is a path neither relative
to the root nor absolute, such as `C:out.csv` or `\out.csv`. Every path is resolved before the command runs, and one that
lands outside its root is refused. The command then gets the resolved path.

- **Reading:** links are followed and `..` removed, and the file reached must lie inside the read root.
- **`..` and links on the way:** a path is followed one part at a time, and may not step outside its root and come
  back: `../out/../in/t.png`, or a link leading out followed by `..`, is refused even when the file it ends at is
  inside. Climbing up to a folder the root lies in and directly back down by name (`../in/t.png`) is allowed. A root reached through a link works in either spelling: the one given at start-up or the resolved one.
  Names are compared as given, so on a case-insensitive disk the root must be spelled with its own case.
- **Writing:** what is checked is the name being written, not what it may point to. Its folder must resolve
  inside the write root. The name must be a plain file name (no trailing `/`) and must not be a link, not even one
  to a file inside the root. This includes the analysis saved beside a thermogram. Exports write the file in place;
  `analysis.save` writes a temporary file and renames it.
- **Hard links are not caught.** A file in the write root that is hard-linked to one elsewhere is the same file, so
  an export written over it changes that file too, with no change to the folders needed. Only someone with access
  to the folder can make such a link; the agent cannot. Keep the write root free of hard links you did not make.
- A path missing, outside its root, or whose folders cannot be walked gets the same refusal, so the replies tell
  nothing about what exists outside the roots. For a file to write, the refusal is about its folder (the file need
  not exist). A file inside the read root that cannot be read is reported as the system says.

What the session reads by itself is held to the read root too, with links resolved: the other thermograms of the
folder when browsing (`file.next`, `file.previous`, `file.openAt`) and their thumbnails, and the analysis beside a
file. A link that leads out of the root is left out of the folder's list. An analysis that does is not applied, and
the status says why.

Before writing, planck reads a file already at the destination (in the write root) to tell what it is, so as not
to replace what it must not. That can be much of the file (all of a camera's JPEG, up to 512 MiB), and the file may
lie outside the read root when the roots differ. The reply tells what kind of file it found (a saved analysis, a
camera's thermogram, a measurements export, or not), never its bytes. An existing entry that is not a plain file (a
FIFO, a device) is refused.

An export never writes over the open thermogram, a saved analysis (under any name, by what it holds), a file named
`.json` (but for an earlier measurements export, which a JSON measurements export replaces), or a thermogram a camera
wrote (by what it holds; a camera's JPEG over 512 MiB is not read, so not recognised, though planck cannot open one
that large either). Anything else already at its name is replaced, whatever it is: a note, a CSV, an earlier
export. `analysis.save` given a path replaces any file there but a thermogram or an image (by its first bytes) or one
with a thermogram's name: a note, a CSV, a PDF too. Without a path it writes beside the file, over the file's own
analysis only when that was applied (or with `replace`). So give the agent a write root for its output only
(`run_command` is marked as able to replace files). Each engine command that takes a `path` is listed in
`crates/mcp/src/access.rs` with what it does to that file. A test fails while a command is missing from that list,
and the server refuses such a command meanwhile.

The checks are of names at the time of the call. Someone else who can change these folders at the same moment
(for example by swapping a folder for a link) can still redirect the read or write that follows. The roots confine the
agent, not other users of the machine.

## Tools

| Tool | What it does |
|---|---|
| `list_commands` | Every command by id: what it does, where the viewer offers it, its parameters, and whether it can run now (and why not). `filter` narrows the list. |
| `run_command` | Runs one command (`id`, `params`), and waits up to 10 seconds for background work (the parallax fit, a folder search, an open, stitching a panorama): what it starts, and what earlier calls left running. The 10 seconds limit only that wait: time for the command's own work, such as writing an export to a slow disk, is added to it. Work still running continues between calls, and the reply says so. Stitching that ends during a later call is told as such ("from stitching started earlier: …", a failure to write or open the panorama included), not as that call's result. `file.next` and `file.previous` fail unless they opened another file (a panorama that stitching opened meanwhile doesn't count), and say whether the search ended, paused at its limit, or still runs. |
| `inspect` | The open file: format, size, temperature statistics, camera information, every view setting as the engine keeps it (mode, palette, range, colours and breaks, transparency, isotherm, edges, alignment, …), whether the breaks were placed by hand (`breaks_placed`) and the photo's alignment is kept with the analysis (`alignment_stored`: the file has a photo planck can read and stores a usable alignment for it, or it is a testo 883 file whose photo can be read and is 4:3 and whose lens's field of view is recorded and between 1° and 120°, or a testo 881 file whose photo can be read and is 4:3, for which planck assumes one fitted with the lens of the files it was fitted on), the parameters as planck holds them (`metadata.radiometry`: humidity as a fraction, where a saved analysis has percent), each measurement with its shape, whether it is the camera's own (`camera`), its local parameters (`parameters`: `emissivity`, `reflected`, `distance` as `measure.setParameters` takes them; `null` where it follows the image's), the parameters it is read with and where each comes from (`read_with`: `parameters`, each with `name`, `value` (as `params.set` takes it: humidity in percent), `source` (`file`, `changed` or `local`) and, where changed, the file's value `file`; `partly_local`, the measurements whose local parameters part of it is read with, `partly_masked`, the emissivity mask's regions, when there are any, and `partly_emissivity_image`, `true` when part of it is read with the emissivity image; `null` for finished temperatures), its reading (with those), and its share at risk of mould or condensation (`at_risk`, %, `null` without the inside climate), and the temperature differences between them (each side's measurement and statistic, the value in kelvin), the formulas (each name, its text as the viewer shows it, and its value, temperatures counted in `formula_unit`, the unit shown), the alarm thresholds (`thresholds`, as the measurements export writes them: limits in °C, or in `on`'s unit (fRsi, or K for `insideDifference`), and each measurement's verdict), each measurement's size on the object (`size`: its `area` in m², `length` in m or a spot's `pixel` width, with the distance it was worked out at; `null` without a scale) and the image's scale (`size`: the field of view and object distance, each with where it comes from, and the pixel's width, or why there is none; `byHand` with what `size.set` gave), the emissivity mask (`mask`: each region's `name`, `shape` and `parameters`, as saved), the emissivity image (`emissivity_image`: the file it came from as `name`, its `width` and `height`, how many `pixels` it gives an emissivity and their `min` and `max`; `null` without one), the notes (`notes`), a panorama's frames (`panorama_frames`: their names, as `temperature_at` names a pixel's; `null` for another image, or a panorama whose TIFF doesn't keep them) and the report page's layout (`report`, as saved; `null` for the built-in one, `docs/report.md`), the inside climate (`climate`: `air` °C, `humidity` % and `outside` °C as `climate.set` gave them or a sensor log gave them, `from`, naming that log (`null` by hand), its `dewPoint` °C, `null` below the formula's range, `frsiMin`, the minimum fRsi worked out as EN ISO 13788 does with the outside temperature, and `risk`: the `humidity` and `frsi` limits `risk.set` gave, the `critical` surface temperature °C and whether those at risk are `show`n; `null` without one), the sensor log loaded (`sensorLog`: its `name` and `path` (named from the read root, as `file` is), the `columns` and `maxGap` and `offset` as `climate.loadLog` took them, its `readings`, the lines passed over as `gaps`, its `first` and `last` reading's time and whether it has the `outside` air; `null` without one), the folder's thermograms (`folder`: a window of at most 1000 around the open one in a larger folder; the one at position *i* is `file.openAt` number `folder_from` + *i*, of `folder_count` in all) and the open one's number (`folder_index`), named from the read root as `file` is (as text: a name that is not UTF-8 shows replacement characters), the parallax fit's state (running, done, or failed and why: a fit's outcome is reported here, not as a background notification), and the file compared with it (`compared`: its `file`, named as `file` is, its temperature `stats` and its `measurements`' names and readings, read with its own sidecar, how the object lies in it against the file shown (`registration`: its `transform`, `dx` and `dy` moved right and down in its own pixels, `angle_deg` turned clockwise and `scale`, and what the search `found` (`score`, `identity_score`, `overlap`), `null` when given; `null` as they are; `compare.register`, `compare.registration`), and its `difference` from the file shown in kelvin over the pixels both measure (`pixels`, `mean`, `sd`, `min`, `max`, `median`, `p5`, `p95`), while shown (`compare.difference`) or once worked out (saved with `export.difference`); `null` before then; again, until it is worked out anew, after the file shown, the file compared, their parameters (local ones, the mask's and the emissivity image included), their uncertainties or the registration change while it isn't shown, or another file is compared (which stops showing it); and whenever no pixel has a temperature in both, shown or not; the file shown's measurements read on it through the registration (`shown_measurements`: each `name`, its `reading` there and its `change`, the file compared less the file shown in kelvin, of `min`, `max`, `mean` and `median`; `null` where it reads no pixel there), and whether it is the comparison the analysis keeps (`kept`); `null` without one; `compare.open`, `docs/compare.md`). The comparison the analysis keeps (`kept_comparison`, `compare.keep`), open or not: the `file` it names, from the read root as `file` is (as the analysis names it when that is outside the read root or reaches it by a way out of the root and back, as `compare.open` refuses: then it is not opened), its `registration` (`dx`, `dy`, `angle`, `scale`; `null` for none), whether the `difference` shows and whether it is `open`; `null` without one. `compare.open` with an `index` alone is not checked against the folder, as `file.openAt`'s isn't, and a search ending between `inspect` and the call may change what it names: to compare a file listed, give its `path`. A name listed with a replacement character can't be given as `path` (it may name another file, or none): give its `index` alone, inspecting again just before, since a folder search may change the numbers. `file.openAt` takes the listed name too (`name`, beside `index`): the index is then checked against the folder as it is now, and refused, nothing opened, when another file is at that number (a search may have changed the list). A name listed with a replacement character (one that is not UTF-8, or that holds one) cannot check an index, as others may list alike: such a call is refused. An index given alone is not checked: it opens the file at that number when the call runs, so inspect again first if a search may have changed the list since. |
| `temperature_at` | One thermal pixel's temperature (°C), its raw value where the file has one, its uncertainty when one was set, and `local_parameters_of`: the measurement whose local parameters read it (the one listed last where several cover it), `null` where the image's parameters read it (the file's, or as `params.set` changed them), and `mask`: the emissivity mask's region that reads it, `null` for none (a measurement's local parameters win over the mask), `emissivity_image`: the emissivity the emissivity image gives it where that reads it, `null` where none does (the mask and a measurement's local parameters win over it), `surface_humidity`: the inside air's relative humidity (%) at its surface with `climate.set`'s climate, `null` without one, and `frsi`: its temperature factor with the outside temperature, `null` without one (`docs/building.md`), and `panorama_frame`: in a panorama planck stitched, the frame whose temperature it holds, `null` elsewhere (`docs/stitching.md`). |
| `profile` | The temperatures along a line or polyline (`index` or `name`), and whether they reach its end (`complete`: a very long one is cut short, as in the viewer). |
| `histogram` | The temperatures of a measurement, or of the whole image, counted in equal bins. |
| `report` | The open file's report page (`docs/report.md`), as a PNG (or JPEG) image: the layout `inspect` gives as `report` (`null`: the built-in one), with its `notes`. As a PDF, the page is saved with `export.report` (a `.pdf` path in the write root). |
| `stitch_report` | What the last `stitch.run` of the session made (`docs/stitching.md`): the panorama's size and span, each frame placed (yaw, pitch, roll and field of view, degrees), the frames left out, each pair of frames matched (score, overlap, runner-up and the best's lead over it, accepted, residual after placing, and how much their temperatures disagree where both measured: median, 95th percentile and largest, kelvin), the field of view refined from a full circle (`fov_refined`: `given_deg`, `found_deg`, `turning_deg`; `null` unless `refineFov` was given), the lens distortion stitched with (`distortion`) and, estimated, how well the pairs agreed without and with it (`distortion_fit`; `null` unless `estimateDistortion`), and the notes. |
| `view` | The picture as the viewer composes it, as a PNG (or JPEG) image, once background work has ended (waiting up to 10 seconds, as `run_command`; the outcome of that work is reported before the picture, and any work still running is reported after it). |

New features reach agents without a change here when they are engine commands, settings of the view, or statistics
of a reading. A feature that produces another kind of data gets a field in `inspect` or a tool of its own (AGENTS.md,
rule 5). For what a saved analysis holds this is checked: each key the analysis reader takes
(`planck_engine::analysis::keys`) must have its place in `inspect`, or the test
`inspect_shows_everything_an_analysis_can_hold` fails.

The commands are the ones `planck-cli commands` lists and `planck-cli run --cmd` runs, by the same stable ids.
The viewer's own `ui.*` commands (ribbon, cards, theme) are not part of the engine, so they are not offered here.
Nor are analysis projects (`project.new`, `project.open`, `project.add`, `project.remove`, `project.close`):
a project lists files that are read and written later, past the checks the roots make on each call.

## Protocol

- **Transport:** newline-delimited JSON-RPC 2.0, one message per line; with `--listen`, Streamable HTTP (above).
- **Versions:** 2025-06-18, 2025-03-26 and 2024-11-05. A client asking for another gets the newest.
- **Message size:** at most 1 MiB, not counting the line end. A longer line is skipped unread and answered with a
  parse error.
- **Ids:** a request with a null id is refused as invalid, and nothing runs.
- **Batches:** not accepted.
- **Output:** stdout carries only replies. The start-up line and any warnings go to stderr.
- **End:** over standard input and output, the server ends when its input closes; with `--listen`, when it is
  stopped (Ctrl-C, or a signal such as `kill`).

Background work can outlive its call: a browse or an open past its wait ends between calls. Two rules keep
the agent's view of the session accurate. They are about tool replies (`tools/call` answered with a result): other replies (`initialize`, `ping`, the
lists, and a `tools/call` refused as a protocol error, such as an unknown tool) say nothing of it, and the next tool
reply does.

- the outcome of a search or an open (a file opened, a file not opened, a failure) is passed on once, as planck reported it, in the
  next tool reply: "from background work since the last call, taken in before this call ran", first in the reply, as
  that work was taken in (a file it opened made the open file) before the call did anything. Or, if it ended while a later command waited, "from
  background work started earlier" in that command's reply; a failure is labelled the same way, followed by
  ", a failure:". A failure of that work does not make the later command fail, except where the command took that
  work up as its own: a browse that took up a search still running the same way, or `file.openAt` of the file
  still being opened;
- every tool reply ends with "the open file is now X" (named from the read root) whenever the open file differs from
  the one the previous tool reply ended with, or was opened again, and with "no file is open now" once none is
  (after `file.close`). The first tool reply after `--open` names it too.

A command that drops a file still being opened without opening another (a browse, which goes from the file shown,
`file.openAt` of the file shown, or `file.close`), or ends a folder search still running from an earlier call, says so. Choosing
another file while one is still being read replaces that read: the newest choice is the one opened. A command
that only starts work in the background (`file.openAt`) replies "started"; so does choosing again the file still
being read, which takes that read up as its own.

A failed tool call is a tool result with `isError` set, which the model sees. A tool call that fails unexpectedly
(a bug) is answered with an internal error, and the session continues.

The server is a sans-I/O `Server::handle_line` in `crates/mcp` (L2), and `planck-cli mcp` only moves lines in and
out. The design follows the Craft apps' `<app>-cli mcp` with its read and write roots, and RustGIS's sans-I/O MCP
server (Apache-2.0). No code was taken from either.
