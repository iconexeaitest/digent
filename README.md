# Digent: Digest Agent

Digent reads official government portals every week and compiles a digest of new notifications, circulars and orders. It emails that digest to a **senior reviewer**, and only after the senior approves does it go to clients.

It is built around one principle: **a human approves every client email.** The automation does the reading and the formatting. It does not write the content, and it cannot send anything to clients by itself.

```
 Portals ──▶ Fetch workers ──▶ Compiler ──▶ Senior review ──▶ Clients
 (RSS/HTML)   (parallel, honest   (no AI, no      (email link,     (SMTP or
              about blocks)       generated text)  app, or Power    Power Automate)
                                                   Automate)
```

- **One file, no runtime.** A single Rust binary that serves its own web UI and keeps its data in SQLite. It runs on Windows (`digent.exe`), Linux, macOS and Docker.
- **No AI slop.** Each line is either an official title with its link, a date, a reference number found in the source text (Notification No., G.S.R., RBI/…), or a note a person typed. Nothing is paraphrased.
- **Tamper-evident approvals.** Each senior decision is bound to the SHA-256 of the exact draft they saw. If the draft is edited, the review links already sent stop working. The database itself refuses changes to content after review, refuses sending without approval, and refuses edits to the audit log.
- **Honest coverage.** If a portal blocked the request, changed its layout or needs JavaScript, the senior's copy says so. A gap is never silently skipped.
- **Power Automate in both directions.** Digent can hand each event to a flow, and a flow can trigger runs and record approvals (for example from Teams Approvals).

| Senior's review email (live portal data, Dec 2026) | Senior's decision page |
|---|---|
| ![Review email](docs/images/review-email.png) | ![Decision page](docs/images/senior-review-page.png) |

![Operator app: draft](docs/images/app-draft.png)

---

## Quick start: Windows

1. Download `digent-windows-x64.zip` from the Releases page and unzip it, for example to `C:\Digent`.
2. Double-click `digent.exe`. On first start it creates `digent.toml` and `sources.toml` beside itself and opens `http://localhost:8080`.
3. In the app:
   - **Recipients**: add at least one senior reviewer and your clients.
   - **Sources**: press **Edit / Test** on each source to confirm it reads the portal (see [Sources](#sources)).
   - **This week**: press **Read portals now**, open the draft, and press **Send to senior for review**.
4. Out of the box, mail is in **file mode**: emails are written to `data\mail-outbox\*.eml`, and you can open them in Outlook to see exactly what would be sent. When you are happy, switch to real SMTP (below).

Keep it running: leave the window open, or start it at logon with Task Scheduler (`digent.exe serve`, "Start in" = the folder). The weekly run fires Mondays at 07:30 IST by default. If the PC was off at that time, it runs at the next start.

## Quick start: Docker

```bash
cp .env.example .env          # set DIGENT_API_KEY (and SMTP password if used)
docker compose up -d
```

The first start writes `digent-config/digent.toml`. Edit it: set `server.bind = "0.0.0.0:8080"` and set `server.public_url` to an address your seniors can open, then run `docker compose restart`. Binding to a network address without `DIGENT_API_KEY` is refused on purpose.

## Build from source

```bash
cargo build --release          # target/release/digent
cargo test                     # unit tests + full HITL flow tests
```

---

## The approval workflow

| State | What it means | Who moves it on |
|---|---|---|
| **Draft** | Compiled from new items. Editable: untick items, add a note. | Office: *Send to senior for review* |
| **Awaiting senior** | Content locked. Each senior has a personal link. | Senior: approve or reject (email link, app, or Power Automate) |
| **Approved** | Recorded with name, time, note and version hash. | Automatic, or office: *Release to clients*, depending on `on_approval` |
| **Rejected** | The reason is recorded. | Office: *Prepare a revision*, which creates a new Draft |
| **Sent** | Delivered. Each client receives each version at most once. | — |

The review email contains the digest exactly as clients will see it, plus a table of which portals were and were not read. Its **Approve** and **Reject** links open a confirmation page. Nothing happens on a click alone, so mail scanners that pre-open links (Outlook Safe Links, Defender) cannot approve by accident. A link works once and expires after `review_link_valid_hours` (7 days by default). Recalling the draft, editing it, or a newer draft replacing it all revoke the link.

`[digest] on_approval` chooses what approval does:

- `send`: release to clients straight away (default).
- `hold`: approval is recorded, and the office presses *Release to clients*.
- `record_only`: the senior forwards the email personally, and the office marks it as forwarded.

**First run and "what counts as new".** The first time Digent reads a page, everything already listed counts as history, except items whose own date falls inside the current week. Later runs report anything not seen before. A source whose URL changes takes a fresh baseline. Items that are not approved (for example a rejected week) roll into the next draft for up to 31 days.

## Mail settings

Edit `[smtp]` in `digent.toml`. The password is **never** written in the file. Set it as an environment variable:

```powershell
setx DIGENT_SMTP_PASSWORD "your-app-password"     # Windows, then restart Digent
```

| Provider | host | port | security | Notes |
|---|---|---|---|---|
| Gmail / Google Workspace | smtp.gmail.com | 587 | starttls | Needs an App Password (2-step verification on) |
| Microsoft 365 | smtp.office365.com | 587 | starttls | SMTP AUTH is often disabled by the tenant. Use the Power Automate route instead. |
| Zoho Mail (India) | smtp.zoho.in | 465 | tls | |

Set `transport = "smtp"`, restart, and use **Settings → Send a test email**.

## Power Automate

See [docs/POWER_AUTOMATE.md](docs/POWER_AUTOMATE.md) for step-by-step flows:

1. **Digent → Outlook / Teams**: Digent posts `digest.review_requested`, `digest.approved`, `digest.rejected` and `digest.release` to a flow's HTTP trigger URL (set in `DIGENT_PA_WEBHOOK_URL`), or writes them as JSON files into a OneDrive-synced folder (`automation.outbox_dir`).
2. **Teams Approvals → Digent**: the flow runs *Start and wait for an approval*, then calls `POST /api/digests/{id}/decision` with the version hash.
3. **Scheduled trigger**: a flow (or Windows Task Scheduler) calls `POST /api/runs` with `{"submit": true, "wait": true}`, or runs `digent.exe run --submit`.

## Sources

Sources are seeded once from `sources.toml`. After that, you manage them on the **Sources** tab, where **Test** shows exactly what would be extracted, without saving anything.

- Prefer `kind = "rss"` wherever a portal offers a feed (RBI and SEBI do). Feeds rarely break.
- For a web page, the automatic mode keeps links that read like regulatory documents or point at PDFs. If it picks up menu links, set **Item selector** (for example `table tbody tr`) and filters (for example drop `tender|recruitment`).
- Some portals (for example CBIC's taxinformation site) are JavaScript applications. Plain HTTP sees an empty page, so Digent reports **Needs feed URL** rather than pretending.
- Digent identifies itself with an honest User-Agent and makes one request per source per run. It does not get around CAPTCHAs, firewalls or logins.

## API

Every endpoint is under `/api`. When `DIGENT_API_KEY` is set, send it as `X-Api-Key: <key>` or `Authorization: Bearer <key>`.

| Method | Path | Purpose |
|---|---|---|
| GET | `/api/status` | Current digest, last run, next scheduled run, config summary |
| POST | `/api/runs` | Read all sources and compile. Body `{"submit": bool, "wait": bool}` |
| GET | `/api/digests` · `/api/digests/{id}` | List or read digests (payload, deliveries, history) |
| GET | `/api/digests/{id}/preview?audience=client\|review&format=html\|text` | Rendered email |
| POST | `/api/digests/{id}/submit` · `/recall` · `/resend-review` | Review lifecycle |
| POST | `/api/digests/{id}/decision` | `{"decision":"approve\|reject","digest_sha256":"…","reviewer":"…","note":"…"}` |
| POST | `/api/digests/{id}/release` · `/mark-forwarded` · `/revise` | After the decision |
| GET/POST/DELETE | `/api/sources`, `/api/sources/test`, `/api/recipients` | Configuration |
| GET | `/api/audit` · `/healthz` | Audit trail · liveness |

## Command line

```
digent [--config digent.toml] serve        # web app + scheduler (default)
digent run [--submit]                      # one run, then exit (Task Scheduler / cron)
digent init                                # write digent.toml and sources.toml
digent check                               # validate configuration
```

## Data and audit

Everything lives in the `data` folder: `digent.db` (SQLite), `snapshots/` (a raw copy of each page read, named by its SHA-256, so every item can be traced to the page it came from), and `mail-outbox/` in file mode. Back up the folder to back up everything.

## Docs

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): components, the state machine and the safeguards
- [docs/POWER_AUTOMATE.md](docs/POWER_AUTOMATE.md): flow recipes
- [docs/PROTOTYPE_EVALUATION.md](docs/PROTOTYPE_EVALUATION.md): what went wrong in the first prototype and how this version fixes it

## License

MIT. Digent reproduces titles and links from public government sites. Check each portal's terms before redistributing, and always read the source document before acting on it.
