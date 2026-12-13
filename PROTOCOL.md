# Protocol notes

## MCP

Newline-delimited JSON-RPC 2.0 on stdin/stdout, one message per line, at most
1 MiB per line. stdout carries nothing but protocol messages; diagnostics go to
stderr.

| Method | Notes |
|---|---|
| `initialize` | Echoes the client's `protocolVersion` when it is one of `2025-03-26`, `2025-06-18`, `2025-11-25`, otherwise answers with `2025-11-25`. Capabilities: `tools` only. |
| `notifications/initialized` | Accepted, no reply. |
| `notifications/cancelled` | Ends the wait in progress (`add_download` confirmation, `wait_for_download`) when `params.requestId` is that request's id; that request then gets no reply. A cancellation naming any other request is ignored. |
| `ping` | Answered with `{}`. |
| `tools/list` | Always lists all tools, even while the switch is off. |
| `tools/call` | Result is one text content item holding compact JSON. Tool failures are results with `isError: true`; an unknown tool or malformed call is a JSON-RPC error. |

Anything else is answered with `-32601`. Batch arrays are rejected with
`-32600`. `tools/*` before `initialize` is rejected with `-32600`.

## PDM pipes

| Pipe | Use |
|---|---|
| `\\.\pipe\pdm-daemon-ipc-v1` | One request and one reply per connection. |
| `\\.\pipe\pdm-daemon-events-v1` | A `subscribe_events` request, then a stream of events. |

Frame: a 4-byte little-endian length followed by that many bytes of JSON, at
most 1 MiB. A request is `{"protocol_version":1,"request_id":N,"method":"...","payload":{...}}`.
A reply is `{"status":"ok","request_id":N,"result":{...}}` or
`{"status":"error","request_id":N,"error":{"code":"...","message":"..."}}`.

Methods used: `add_download`, `cancel_capture`, `get_active_capture`,
`list_downloads`, `get_download`, `pause_download`, `resume_download`,
`pause_all`, `resume_all`, `remove_download` (always `delete_file: false`,
`delete_mode: "none"`), `get_app_snapshot`, `get_queue_status`,
`get_queue_control_status`, `suspend_queue`, `resume_queue`,
`set_speed_limit`, `probe_media_formats`, `probe_playlist`,
`add_downloads_batch`, `add_playlist_downloads`, `subscribe_events`.

Events used: `download_progress` (speed), and `download_completed`,
`download_failed`, `download_cancelled`, `download_paused`, `download_removed`
to wake a wait early. Delivery is best effort, so a wait also re-reads the
download every few seconds.

## Time limits

Clients cut a tool call after about 60 seconds (Codex's default is 60). One
`add_download` call therefore ends within 50 seconds: the wait for a free
dialog takes at most 20 seconds, and the wait for the user's answer gets what
is left. When the user has not answered by then the result is
`awaiting_confirmation` with the `capture_id`; the link stays in PDM and is not
withdrawn. `wait_for_download` waits 45 seconds when `timeout_seconds` is not
given (the argument keeps its range, 1 to 1800).

## Confirmation without an event for it

No event ties a pending link to the download made from it. The wait therefore
reads state: it polls `get_active_capture` until the link it created is no
longer the pending one, then looks in `list_downloads` for a download of the
same link created after it and with an id higher than any that existed before
the link was sent. Found means confirmed. Not found means declined, and the
link is withdrawn with `cancel_capture` so that it cannot be confirmed later.

## The source of a link

`add_download` is sent with `"source": "mcp"`. PDM shows its confirmation
dialog for that source, with a line saying the link was sent by an AI
assistant.

A PDM version that does not know the source parses it into a fixed list and
answers with the error code `INVALID_REQUEST` and a message that names the
unknown value (``unknown variant `mcp` ``). Only an answer with that code and
that text counts. Then the request is sent once more with
`"source": "chrome"`, and the user sees the usual dialog.

Any other error, from any other code or with any other message, is not retried.

## Auto-confirm adds no pending link

In auto-confirm mode `add_download` does not create a pending link, so PDM
never opens its confirmation window for it. A plain file is sent as
`add_downloads_batch` with one link, `"source": "mcp"`, `"hold": false` and the
file name (if any) under `filenames`, keyed by the link. The daemon keeps only
the trimmed link as the key, and the link sent here is already in that form. A
video page (with `quality`) is sent as `add_playlist_downloads` with one item
and `number_files: false`, the same call `add_playlist` uses. The first id of
`added` is the download id; when none was created the call fails.
The source is a free string for both calls, so an older PDM accepts it.

A link that ends in a program file does not take this path. It is sent like a
link in confirm mode (`add_download`, then the wait for the user's answer).

## One pending link at a time

PDM keeps a single pending link, and a new one replaces it. Before every
`add_download` the server calls `get_active_capture`. A non-null `capture`
means a link is waiting for the user. The server then starts `pdm-ui.exe
--capture` once, so that a window is on screen, polls every 500 ms for up to
20 s and sends nothing meanwhile; it never calls `cancel_capture` for a link it
did not create. If the link is still there after 20 s the call fails with
"PDM is waiting for the user to answer another download; try again later". A
moment in which PDM cannot be reached does not end the wait. Auto-confirm
adds and `add_playlist` do not create pending links, so they do not wait.

## Consent of an install

Every tool call first reads `ui-settings.json` and the `mcp-install-id` file in
the folder of `pdm-mcp.exe`. The switches count only when the file holds exactly
32 lowercase hex digits (at most 64 bytes are read) and `McpConsentFor` in the
settings is a string equal to it. Otherwise nothing is sent to PDM and the call
fails with "Agent access is turned off. Ask the user to enable it in PDM
Settings (MCP / AI agents), then try again." The id is not a secret; it binds
the consent to one install.
