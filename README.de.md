<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/banner-de-dark.svg">
  <img src="docs/img/banner-de-light.svg" alt="pdm-mcp" width="100%">
</picture>

<p align="center">
  <a href="README.md">English</a> &lrm;·&lrm;
  <a href="README.fa.md">فارسی</a> &lrm;·&lrm;
  <a href="README.ar.md">العربية</a> &lrm;·&lrm;
  <b>Deutsch</b> &lrm;·&lrm;
  <a href="README.tr.md">Türkçe</a>
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-Apache%202.0-2F7BF5" alt="License: Apache 2.0"></a>
  <a href="https://persiandownloadmanager.com/de"><img src="https://img.shields.io/badge/Windows-10%20%7C%2011-2F7BF5" alt="Windows 10 and 11"></a>
  <a href="https://modelcontextprotocol.io"><img src="https://img.shields.io/badge/MCP-server-2F7BF5" alt="MCP server"></a>
</p>

# Mit einem KI-Assistenten herunterladen (MCP)

Schreiben Sie im Chat mit Codex oder Claude „Lade das herunter“ und fügen Sie den Link ein. Den Rest erledigt PDM.

`pdm-mcp` verbindet Codex, Claude und Cursor mit [Persian Download Manager](https://persiandownloadmanager.com/de) (PDM), einem Download-Manager für Windows. Ab der ersten Version nach 3.11 ist es in PDM enthalten, Sie müssen nichts extra installieren.

## Was Sie sagen können

| Aufgabe | Beispiel |
|---|---|
| Eine Datei herunterladen | „Lade das herunter“ |
| Die Videoqualität wählen | „Lade dieses Video in 720p“ |
| Eine Playlist hinzufügen | „Füge die ersten 10 Videos dieser Playlist hinzu“ |
| Den Fortschritt sehen | „Wie weit ist mein Download?“ |
| Pausieren oder fortsetzen | „Pausiere alle Downloads“ |
| Das Tempo begrenzen | „Begrenze die Downloads auf 2 MB/s“ |

Playlists lassen sich nur hinzufügen, wenn Downloads ohne Nachfrage starten dürfen.

## In zwei Minuten eingerichtet

### 1. MCP einschalten

Öffnen Sie in PDM „Einstellungen → MCP / KI-Assistenten“ und schalten Sie „KI-Assistenten dürfen Downloads hinzufügen (MCP)“ ein.

<p align="center"><img src="docs/img/mcp-on-de.png" alt="MCP einschalten" width="680"></p>

### 2. Ihre App verbinden

Wählen Sie die App in der Liste und schalten Sie den Schalter neben „PDM + Name der App“ ein. PDM trägt die Einstellungen selbst ein, Sie müssen nichts kopieren. In der klassischen Ansicht klicken Sie stattdessen auf „Verbinden“.

Meldet PDM, dass die App geöffnet ist, beenden Sie sie vollständig und versuchen Sie es noch einmal.

Steht dort „Auf diesem Computer nicht gefunden“, klicken Sie auf „Einrichtung kopieren“ und fügen Sie den Text in die MCP-Einstellungen der App ein.

<p align="center"><img src="docs/img/mcp-connect-de.png" alt="Ihre App verbinden" width="680"></p>

### 3. App schließen und neu öffnen

Eine KI-App bemerkt eine neue Verbindung nur beim Start. Beenden Sie sie vollständig, öffnen Sie sie erneut und beginnen Sie einen neuen Chat.

### 4. Sagen, was heruntergeladen werden soll

Senden Sie den Link und schreiben Sie einfach:

- Lade das herunter
- Lade dieses Video in 720p
- Wie weit ist mein Download?

Die App fragt möglicherweise, ob sie PDM verwenden darf. Erlauben Sie es, damit der Link gesendet wird.

Verwendet die App PDM nicht, nennen Sie den Namen: „Lade das mit PDM herunter“.

### 5. Den Download bestätigen

PDM zeigt Dateiname, Größe und Speicherort. Stimmt alles, klicken Sie auf „Download starten“. Ohne Ihre Bestätigung wird nichts heruntergeladen.

<p align="center"><img src="docs/img/mcp-confirm-de.png" alt="Den Download bestätigen" width="520"></p>

### Sie möchten nicht jedes Mal gefragt werden?

Schalten Sie „Downloads starten, ohne mich zu fragen“ ein. Links, die auf eine Programmdatei enden, werden Ihnen weiterhin zuerst angezeigt.

### Verbindung trennen

Schalten Sie denselben Schalter aus (klassische Ansicht: „Trennen“) oder schalten Sie die erste Option aus. Dann kann kein Assistent PDM verwenden.

## Sie behalten die Kontrolle

- Die Funktion ist aus, bis Sie sie einschalten.
- PDM zeigt Ihnen jeden Link zuerst, sofern Sie das nicht abschalten.
- Der Assistent kann keine Datei löschen oder ausführen und den Speicherort nicht wählen.
- Links, die direkt auf Ihren Computer oder ein privates Netzwerk zeigen, werden abgelehnt.

## Für Entwickler

- [Referenz](docs/REFERENCE.md): alle Werkzeuge, Grenzen, Einstellungen, Build und Tests (Englisch)
- [Protokoll](PROTOCOL.md): MCP-Methoden und PDM-Nachrichten (Englisch)
- [Sicherheit](SECURITY.md): Bedrohungsmodell und Meldung von Problemen (Englisch)

## Lizenz und Namensnennung

Entwickelt von Reza HosseiniZadeh. Dieses Repository enthält nur den MCP-Server; PDM selbst ist nicht Open Source.

Der Code steht unter der [Apache-Lizenz 2.0](LICENSE). Sie dürfen ihn verwenden, ändern und weitergeben, auch in kommerziellen Produkten. Wenn Sie ihn oder etwas darauf Aufbauendes weitergeben, legen Sie die Lizenz bei, behalten Sie die Urheberrechtshinweise, nennen Sie die geänderten Dateien und geben Sie die Namensnennung aus [NOTICE](NOTICE) weiter.
