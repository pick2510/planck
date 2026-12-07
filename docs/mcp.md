# planck for AI agents (MCP)

`planck-cli mcp` runs planck as a [Model Context Protocol](https://modelcontextprotocol.io) server on standard
input and output. An agent (Claude Code, Claude Desktop, Cursor, VS Code, …) can then open thermograms, run any of
the viewer's commands, read temperatures and measurements, and look at the picture. The agent's client supplies
the model; planck calls no model and needs no key.

```sh
planck-cli mcp --read-root ~/thermograms --write-root ~/thermograms/out
planck-cli mcp --read-root ~/thermograms --write-root ~/thermograms --open ~/thermograms/IR_0001.jpg
```

`--open` takes its path like any other `planck-cli` argument: a relative one is from the current folder. A path
an agent gives a tool is different: a relative one is from the root concerned.

You don't start the server yourself. You tell the agent how to start it, and the agent runs it:

```sh
claude mcp add planck -- planck-cli mcp --read-root /abs/path/thermograms --write-root /abs/path/out
```

For clients that read an `mcpServers` object (Claude Desktop, Cursor):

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

Use absolute paths: clients may start the server in another working folder.

## Folders it may use

The server refuses to start without both folders, and each must exist.

- **Read root:** thermograms are opened, analyses applied (`analysis.apply`) and reference images compared
  (`measure.compare`) only from here.
- **Write root:** exports (`export.*`, `measure.saveProfile`) and saved analyses (`analysis.save` with a path) go
  only here. `analysis.save` without a path writes `<file>.planck.json` beside the thermogram, so it works only when
  the thermogram's folder is inside the write root too. Give the same folder for both if that is what you want.

A relative path is taken from the root concerned. Every path is resolved before the command runs, and one that
lands outside its root is refused. The command then gets the resolved path.

- **Reading:** links are followed and `..` removed, and the file reached must lie inside the read root.
- **Writing:** what is checked is the name being written, not what it may point to. Its folder must resolve
  inside the write root. The name must be a plain file name (no trailing `/`) and must not be a link, not even one
  to a file inside the root. This includes the analysis saved beside a thermogram. Exports write the file in place;
  `analysis.save` writes a temporary file and renames it.

What the session reads by itself is held to the read root too, with links resolved: the other thermograms of the
folder when browsing (`file.next`, `file.previous`, `file.openAt`) and their thumbnails, and the analysis beside a
file. A link that leads out of the root is left out of the folder's list. An analysis that does is not applied, and
the status says why. To write, a path must not exist yet, or must resolve inside the write root. A link there, even
one to nothing, is refused, so nothing is written through it.

planck never writes a thermogram, over MCP or otherwise. Each engine command that takes a `path` is listed in
`crates/mcp/src/access.rs` with what it does to that file. A test fails while a command is missing from that list,
and the server refuses such a command meanwhile.

The checks are of names at the time of the call. Someone else who can change these folders at the same moment
(swapping a folder for a link, say) can still redirect the read or write that follows. The roots confine the
agent, not other users of the machine.

## Tools

| Tool | What it does |
|---|---|
| `list_commands` | Every command by id: what it does, where the viewer offers it, its parameters, and whether it can run now (and why not). `filter` narrows the list. |
| `run_command` | Runs one command (`id`, `params`), and waits up to 10 seconds for the background work it starts (the parallax fit, a folder search). Work still running goes on between calls, and the reply says so. An error from work started earlier is reported as such, not as this command's failure. The 10 seconds hold for the whole call, a search continued past its limit included. `file.next` and `file.previous` fail unless another file was opened, and say whether the search ended, paused at its limit, or still runs. |
| `inspect` | The open file: format, size, temperature statistics, camera information, every view setting as the engine keeps it (mode, palette, range, colours and breaks, transparency, isotherm, edges, alignment, …), and each measurement with its shape and reading. |
| `temperature_at` | One thermal pixel's temperature (°C), its raw value where the file has one, and its uncertainty when one was set. |
| `profile` | The temperatures along a line or polyline (`index` or `name`). |
| `histogram` | The temperatures of a measurement, or of the whole image, counted in equal bins. |
| `view` | The picture as the viewer composes it, as a PNG (or JPEG) image. |

New features reach agents without a change here when they are engine commands, settings of the view, or statistics
of a reading. A feature that produces another kind of data gets a field in `inspect` or a tool of its own (AGENTS.md,
rule 5).

The commands are the ones `planck-cli commands` lists and `planck-cli run --cmd` runs, by the same stable ids.
The viewer's own `ui.*` commands (ribbon, cards, theme) aren't part of the engine, so they aren't offered here.

## Protocol

- **Transport:** newline-delimited JSON-RPC 2.0, one message per line.
- **Versions:** 2025-06-18, 2025-03-26 and 2024-11-05. A client asking for another gets the newest.
- **Message size:** at most 1 MiB, not counting the line end. A longer line is skipped unread and answered with a
  parse error.
- **Ids:** a request with a null id is refused as invalid, and nothing runs.
- **Batches:** not accepted.
- **Output:** stdout carries only replies. The start-up line and any warnings go to stderr.
- **End:** the server ends when its input closes.

A failed tool call is a tool result with `isError` set, which the model sees. A tool call that fails unexpectedly
(a bug) is answered with an internal error, and the session goes on.

The server is a sans-I/O `Server::handle_line` in `crates/mcp` (L2), and `planck-cli mcp` only moves lines in and
out. The design follows the Craft apps' `<app>-cli mcp` with its read and write roots, and RustGIS's sans-I/O MCP
server (Apache-2.0). No code was taken from either.
