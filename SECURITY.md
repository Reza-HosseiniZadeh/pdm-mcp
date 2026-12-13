# Security

## Threat model

The program is started by an AI client on the user's machine and acts for the
user with the user's rights. The agent, and any web page or file the agent has
read, are not trusted. The design limits what a misled agent can do through
this program:

- The tool set is fixed. There is no tool that writes to a chosen path, deletes
  or opens a file, changes settings or runs anything. Nothing downloaded is
  ever run by this program.
- Arguments are checked strictly: unknown keys, wrong types, over-long values
  and control characters are refused. Links must be `http` or `https` without
  credentials. File names are reduced to a plain leaf name.
- The agent cannot choose an executable or script extension in a file name. In
  auto-confirm mode a link whose path ends in one is not added at once but
  shown to the user in the PDM window, since nobody would see the name
  otherwise. A website can still name a file through
  `Content-Disposition` or a redirect; in confirm mode the user sees the name in
  the PDM window.
- Links to this computer and to private networks are refused (loopback,
  private, link-local, shared, multicast and reserved IPv4 and IPv6 ranges in
  any spelling, `localhost`, `*.local`, `*.internal`, single-label names). Hosts
  must be plain ASCII (international names in `xn--` form), because URL parsers
  map look-alike characters onto ASCII. DNS names that resolve to internal
  addresses, and redirects from a public address to an internal one, are not
  covered: the check runs on the link as given.
- Downloads land in PDM's own default folder. By default the user confirms each
  link in the PDM window first.
- `remove_downloads` only removes finished (completed or cancelled) entries and
  never deletes files. Unfinished downloads are left alone, because PDM
  discards their partial data when the entry is removed.
- Tool descriptions are fixed text. Titles and file names that come from
  websites are cut to 200 characters, stripped of control characters and
  returned only under a `site_data` field.
- Responses never contain full file paths, and links are shown without query
  strings or fragments. Error messages from PDM that could hold a link or a
  local path are dropped.
- Added downloads are limited to 20 per minute per process; every video of a
  playlist counts. Format lookups are limited to 10 per minute.
- Agent-started resumes and new downloads respect the user's queue limit and a
  stopped queue.

## Talking to PDM

Before sending anything on a PDM pipe the program checks who serves it. The
server process must be the `pdmd.exe` in the same folder as `pdm-mcp.exe`
(compared by full image path) and must run as the same Windows user, and the
pipe object itself must be owned by that user. If any check fails nothing is
sent. The pipe is opened so that the server cannot
impersonate the caller.

The program starts only `pdmd.exe` and `pdm-ui.exe` from its own folder.
Environment variables and command-line arguments cannot point it elsewhere.

## Limits

- The on/off and auto-confirm switches live in a file the user can edit, and so
  can any other program running as that user. They are a convenience gate, not
  a sandbox.
- The switches count only while the settings name this install: PDM writes a
  random id to `mcp-install-id` next to `pdm-mcp.exe` and stores the same value
  as `McpConsentFor`. The id is not a secret. It ties the consent to one
  install, so a reinstall, a restored profile or a copied settings file starts
  with MCP off. A program running as the same user can read the id and write
  both files.
- A process running as the same user can use PDM's pipes directly and does not
  need this program.
- Binaries are not code-signed.

## Reporting a problem

Please do not open a public issue for a security problem. Use **Report a
vulnerability** on the Security tab of this repository; the report stays
private.
