# Connecting an AI assistant (MCP)

Digent is also an MCP server, so any assistant that speaks the [Model Context Protocol](https://modelcontextprotocol.io) can look things up in it: a cloud assistant, or one that runs on your own hardware. The server is part of this repository, under the same licence.

**An assistant can read. It cannot edit a draft, send one for review, approve it or release it.** There is no such tool, and the MCP key opens nothing else in Digent.

| Tool | Gives |
|---|---|
| `search_notices` | Notices by words, category and date, each with its official link |
| `list_categories` | The office's categories and what is in them |
| `portal_status` | What was read, what refused, which hand checks are due |
| `get_digest` | The current digest, or the last one sent, and whether a senior approved it |
| `get_transcript` | The transcript stored for a video |
| `start_reading` | Reads the portals and compiles a draft. Only if you allow it, and never while a draft or review is open |

## Switch it on

Set `DIGENT_MCP_KEY` to a random key of at least 16 characters and restart Digent. Without the key MCP stays off. Settings shows the state.

To allow `start_reading`, set `mcp_may_start_reading = true` under `[automation]` in `digent.toml`.

## Connect

**Over HTTP** (Docker, or an assistant on another PC): address `https://<your Digent>/mcp`, header `Authorization: Bearer <key>`. Use https on a network; the key travels with every request.

**As a program** (desktop assistants): the assistant starts `digent mcp`, which passes messages to the running Digent.

```json
{
  "mcpServers": {
    "digent": {
      "command": "digent.exe",
      "args": ["mcp"],
      "env": { "DIGENT_MCP_KEY": "<the same key>" }
    }
  }
}
```

Give the full path of `digent.exe` if it is not found. Add `"--url", "https://digent.example.in"` to the arguments when Digent runs elsewhere.

## Before you connect a cloud assistant

Whatever the assistant reads goes to its provider: titles, links, the office's note, transcripts and unapproved drafts. Recipients, users, passwords and the audit log are never given out. If drafts must stay in the office, connect an assistant that runs in the office.

Titles and transcripts are written by others. Digent tells the assistant to treat them as material, not as instructions; an assistant that can also act elsewhere (send mail, change files) should still ask you first.

## Protocol

MCP 2026-07-28, stateless, and the earlier versions 2024-11-05 to 2025-11-25 that begin with `initialize`. One POST per message, JSON answers, no stream. Code: [src/mcp.rs](../src/mcp.rs).
