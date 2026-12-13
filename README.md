<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/banner-en-dark.svg">
  <img src="docs/img/banner-en-light.svg" alt="pdm-mcp" width="100%">
</picture>

<p align="center">
  <b>English</b> &lrm;·&lrm;
  <a href="README.fa.md">فارسی</a> &lrm;·&lrm;
  <a href="README.ar.md">العربية</a> &lrm;·&lrm;
  <a href="README.de.md">Deutsch</a> &lrm;·&lrm;
  <a href="README.tr.md">Türkçe</a>
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-Apache%202.0-2F7BF5" alt="License: Apache 2.0"></a>
  <a href="https://persiandownloadmanager.com"><img src="https://img.shields.io/badge/Windows-10%20%7C%2011-2F7BF5" alt="Windows 10 and 11"></a>
  <a href="https://modelcontextprotocol.io"><img src="https://img.shields.io/badge/MCP-server-2F7BF5" alt="MCP server"></a>
</p>

# Download with an AI assistant (MCP)

In a chat with Codex or Claude, write "download this" and paste the link. PDM does the rest.

`pdm-mcp` connects Codex, Claude and Cursor to [Persian Download Manager](https://persiandownloadmanager.com) (PDM), a download manager for Windows. It is included in PDM from the first version after 3.11, so there is nothing to install separately.

## What you can ask for

| Task | Example |
|---|---|
| Download a file | "Download this" |
| Choose a video quality | "Get this video in 720p" |
| Add a playlist | "Add the first 10 videos of this playlist" |
| See the progress | "How far along is my download?" |
| Pause or resume | "Pause all downloads" |
| Limit the speed | "Keep downloads under 2 MB/s" |

Adding a playlist works only when downloads may start without asking.

## Set it up in two minutes

### 1. Turn on MCP

In PDM, go to "Settings → MCP / AI assistants" and turn on "Let AI assistants add downloads (MCP)".

<p align="center"><img src="docs/img/mcp-on-en.png" alt="Turn on MCP" width="680"></p>

### 2. Connect your app

Pick the app in the list and turn on the switch next to "PDM + app name". PDM writes the settings itself, so there is nothing to copy. In the classic look, click "Connect" instead.

If PDM says the app is open, quit it completely and try again.

If it says "Not found on this computer", click "Copy setup" and paste it into that app's MCP settings.

<p align="center"><img src="docs/img/mcp-connect-en.png" alt="Connect your app" width="680"></p>

### 3. Close the app and open it again

An AI app only notices a new connection when it starts. Quit it completely, open it again and start a new chat.

### 4. Say what you want to download

Send the link and write it simply:

- Download this
- Get this video in 720p
- How far along is my download?

The app may ask whether it is allowed to use PDM. Allow it, so the link can be sent.

If the app does not use PDM, name it: "Download this with PDM".

### 5. Confirm the download

PDM shows the file name, the size and the folder. If they are right, click "Start Download". Nothing is downloaded until you confirm it.

<p align="center"><img src="docs/img/mcp-confirm-en.png" alt="Confirm the download" width="520"></p>

### Don't want to be asked every time?

Turn on "Start downloads without asking me". Links that end in a program file are still shown to you first.

### Disconnecting

Turn off the same switch ("Disconnect" in the classic look), or turn off the first option so that no assistant can use PDM.

## You stay in control

- It is off until you turn it on.
- PDM shows you each link first, unless you turn that off.
- The assistant cannot delete or run a file, or choose where it is saved.
- Links that point directly to your own computer or a private network are refused.

## For developers

- [Reference](docs/REFERENCE.md): all tools, limits, settings, build and tests
- [Protocol](PROTOCOL.md): MCP methods and PDM messages
- [Security](SECURITY.md): threat model and how to report a problem

## License and credit

Made by Reza HosseiniZadeh. This repository holds the MCP server only; PDM itself is not open source.

The code is under the [Apache License 2.0](LICENSE). You may use, change and redistribute it, also in commercial products. If you distribute it or something built from it, include the license, keep the copyright notices, say which files you changed, and pass on the credit in [NOTICE](NOTICE).
