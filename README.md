# pdm-mcp

[راهنمای فارسی](README.fa.md)

An [MCP](https://modelcontextprotocol.io) server that lets an AI agent drive
[Persian Download Manager](https://persiandownloadmanager.com) (PDM) on Windows.
It speaks MCP over stdio and talks to the local PDM service through PDM's own
named pipes. It is a single executable with no runtime dependencies.

It is off by default. Nothing works until the user turns it on in PDM under
**Settings > MCP / AI assistants**.

This repository holds the MCP server only. PDM itself is a separate, closed
source program.

## What it can do

| Tool | Purpose |
|---|---|
| `add_download` | Add a link. The user confirms it in the PDM window, unless auto-confirm is on. |
| `list_formats` | Qualities available for a video page. |
| `add_playlist` | Add the first videos of a playlist (auto-confirm only). |
| `list_downloads` | List downloads (no file paths, links without query strings). |
| `get_download` | State, progress, speed and remaining time of one download. |
| `wait_for_download` | Wait until a download completes, fails, is cancelled or paused (45 seconds unless told otherwise; call again for a long download). |
| `pause_downloads` | Pause some or all downloads. |
| `resume_downloads` | Resume some or all downloads. |
| `remove_downloads` | Remove finished (completed or cancelled) entries from the list. Files are never deleted; unfinished downloads are not removed. |
| `get_statistics` | Counts per state, queue state, speed limit. |
| `list_queues` | State of the download queue. |
| `start_queue`, `stop_queue` | Start or stop the queue. |
| `set_speed_limit` | Overall limit in MB/s, `0` removes it. |
| `show_pdm` | Open the PDM window. |

The user can simply write "download this" with a link. The AI app decides
which tool it uses; if it picks another one, name PDM in the request.

## What it does not do

These are not disabled by a setting; the code has no path to them.

- Choose where a file is saved. There is no folder argument; PDM's default
  (or category) folder is used. `add_playlist` puts the videos in one
  subfolder there, named after the playlist.
- Delete, move, rename, open or reveal a file on disk. `remove_downloads` only
  takes finished downloads off PDM's list, and the files stay. PDM throws away
  the partial data of a download that is not finished when its entry is
  removed, so unfinished ones are not removed from here; the user cancels them
  in PDM first.
- Run, install or launch anything it downloaded. Nothing is ever run by
  pdm-mcp. It starts only `pdmd.exe` and `pdm-ui.exe` from its own folder.
- Change PDM's settings, proxy, archive passwords, browser capture or
  extension settings, or add or remove folders.
- Use PDM's video tools.
- Pass agent-written text to yt-dlp. Quality is `best`, `audio` or a number;
  the format selector is built inside this program.
- Accept anything but `http` and `https` links, or links with a user name or
  password in them.
- Add a link to this computer or to a private network: `localhost`, `*.local`,
  `*.internal`, single-label names, and IP addresses in the loopback, private,
  link-local, shared (CGNAT), multicast and reserved ranges, in any spelling
  (decimal, hexadecimal, octal, short forms, IPv6, IPv4-mapped IPv6), plus
  the benchmarking range, 6to4, Teredo and site-local IPv6 ranges.
- Accept a host with any non-ASCII character in it. URL parsers turn look-alike
  characters (circled or full-width digits, soft hyphens) into ASCII, so such
  a host cannot be judged as written. International names work in their
  `xn--` (punycode) form.

## Limits of these checks

- The agent cannot choose an executable or script name (`.exe`, `.ps1`,
  `.bat` and so on): a `filename` ending in one is refused. In auto-confirm
  mode a link whose path ends in one is not added at once: it goes to the
  confirmation window like any other link in confirm mode, and the user decides.
  A playlist entry that ends in one is left out. A website can still name a
  file through its `Content-Disposition` header or a redirect, which this
  program does not see. In confirm mode the user sees the name in the PDM
  window before anything starts.
- DNS names that resolve to internal addresses, and redirects from a public
  address to an internal one, are not covered: the check runs on the link as
  given.
- Text that comes from websites (file names, titles) is cut to 200 characters,
  stripped of control characters and returned under a `site_data` field. It is
  data to show, never an instruction.

## Confirmation

By default every `add_download` opens a confirmation window in PDM, where the
user sees the link and chooses the folder. The call waits up to 50 seconds in
all (waiting for a free window and for the answer together) and returns
`confirmed`, `declined` or `awaiting_confirmation` (still undecided). Clients
cut a tool call at about 60 seconds (Codex does by default), so the call ends
before that; a link that is still undecided stays in PDM's window, and the
agent should not send it again. Check `list_downloads` later. PDM shows the link with a line saying that an AI
assistant (MCP) sent it.

PDM holds one link at a time for the user to answer, and a newer link would
take the window over. So before it sends a link, `add_download` checks whether
another link is waiting. If one is, it waits (checking every half second, for
up to 20 seconds) until the user has answered it. It never cancels or replaces
that link. When it finds one waiting it also asks PDM to open its window, so
the user can see what to answer. If the user still has not answered after 20
seconds, the call fails with "PDM is waiting for the user to answer another
download; try again later".

The link is tagged with the source `mcp`. A PDM version that does not know that
source (3.11 and earlier) refuses it. The link is then sent once more as a
browser link, and the user sees the normal dialog without the AI line. Only
that one refusal leads to the retry; any other error is returned as it is.

With **auto-confirm** on, links are added at once, without any window: the
download is created directly and no confirmation window opens. PDM's own queue
decides when it starts: right away when the queue is running and has a free
slot, in its turn otherwise. An agent cannot start a download past the user's
queue limit or a stopped queue, and resuming a download does not either. A link
that ends in a program file is the exception and is shown to the user first,
as in confirm mode.

At most 20 downloads can be added a minute (every video of a playlist counts;
the rest of a playlist is skipped and reported), and at most 10 format
lookups.

## Settings

PDM stores the switches in `%APPDATA%\pdm\ui-settings.json` (booleans, exact
names, case-sensitive). They are read on every call, so a change takes effect
immediately.

| Key | Meaning |
|---|---|
| `McpEnabled` | `true` lets the tools work. Anything else (or a missing or unreadable file) means off. |
| `McpAutoConfirm` | `true` skips the confirmation window. Anything else means confirm. |
| `McpConsentFor` | The install id the user's consent was given for (a string). |

The switches count only while `McpConsentFor` equals the content of the file
`mcp-install-id` in the folder of `pdm-mcp.exe`. PDM writes that file (exactly
32 lowercase hexadecimal digits, no line break) and stores the same value in
`McpConsentFor` when the user turns MCP on. If the file is missing, longer than
64 bytes or not exactly 32 lowercase hex digits, or if `McpConsentFor` is
missing, not a string or different (compared exactly, case included), MCP is
off and every tool answers "Agent access is turned off. Ask the user to enable
it in PDM Settings (MCP / AI agents), then try again."

The id is not a secret. It ties the consent to one install: after a reinstall,
a restored profile or a copied settings file the two no longer match, and MCP
starts off until the user turns it on again.

The switch is a convenience gate in front of a well-behaved client. It is not a
sandbox: any program running as the same Windows user can edit that file, and
could equally drive PDM's pipes directly. What this program guarantees is the
list above, not that a hostile process under your account cannot reach PDM.

## Install

PDM includes `pdm-mcp.exe` from the first version after 3.11; there is nothing
to install separately. 3.11 and earlier do not have the settings page that
turns it on.

To use your own build, copy `pdm-mcp.exe` into PDM's install folder, next to
`pdmd.exe`
(`%LOCALAPPDATA%\Programs\PDM` for a per-user install). It looks for `pdmd.exe`
and `pdm-ui.exe` only in that folder. Environment variables do not change
which programs it starts.

Client configuration (adjust the path):

PDM's Settings > MCP page has a Connect button for Codex, Claude Code, Claude
Desktop and Cursor that writes these entries itself. By hand:

Claude Desktop, `claude_desktop_config.json`:

```json
{
  "mcpServers": {
    "pdm": {
      "command": "C:\\Users\\YOU\\AppData\\Local\\Programs\\PDM\\pdm-mcp.exe"
    }
  }
}
```

Cursor, `.cursor/mcp.json`: the same `mcpServers` block.

Claude Code (`--scope user` makes it available in every folder; without it
the server exists only in the folder where the command is run):

```
claude mcp add --scope user pdm -- "C:\Users\YOU\AppData\Local\Programs\PDM\pdm-mcp.exe"
```

Codex, `~/.codex/config.toml`. Codex cuts a tool call at 60 seconds unless
`tool_timeout_sec` says otherwise, so set it above the 50 seconds that
`add_download` may wait:

```toml
[mcp_servers.pdm]
command = 'C:\Users\YOU\AppData\Local\Programs\PDM\pdm-mcp.exe'
tool_timeout_sec = 180
```

## Testing

`cargo test` runs everything on Windows. The identity tests start a stand-in
for `pdmd.exe` and need `cargo build --examples` first, or the path of the
example in `PDM_FAKE_PDMD`.

To try the program against a server on the same machine, build with
`--features local-test-hosts`. That feature lets links to the loopback address
(`127.0.0.1`, `[::1]`, `localhost`) through and nothing else. It does not
compile in a release build, and `cargo build --release` without the feature
refuses such links.

## Build

```
cargo build --release --locked
```

The toolchain is pinned in `rust-toolchain.toml`. The C runtime is linked
statically, so the binary needs no Visual C++ redistributable.

## Logging

`%LOCALAPPDATA%\pdm\mcp.log` records a timestamp, the tool name and `ok` or an
error code for each call. It never records links, file names or titles. It is
rotated at 1 MiB and one old file is kept.

## More

- [PROTOCOL.md](PROTOCOL.md): the MCP methods and the PDM pipe messages used.
- [SECURITY.md](SECURITY.md): the threat model and how to report a problem.

## License and credit

Copyright 2026 Reza HosseiniZadeh. Licensed under the
[Apache License 2.0](LICENSE).

You may use, change and redistribute this code, also in commercial products.
If you distribute it or something built from it, the license requires you to:

- include a copy of the license;
- keep the copyright notices in the source;
- pass on the credit in [NOTICE](NOTICE), in a NOTICE file, in the
  documentation or where your program shows such notices;
- say which files you changed.
