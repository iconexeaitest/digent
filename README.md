# Digent: Digest Agent

Digent reads official government portals every week and compiles a digest of new notifications, circulars and orders. It emails that digest to a **senior reviewer**, and only after the senior approves does it go to clients.

It is built around one principle: **a human approves every client email.** The automation does the reading and the formatting. It does not write the content, and it cannot send anything to clients by itself.

```
 Portals ──▶ Fetch workers ──▶ Compiler ──▶ Senior review ──▶ Clients
 (RSS, HTML,  (parallel, honest   (no AI, no      (email link,     (SMTP or
  JSON APIs)   about blocks)      generated text)  app, or Power    Power Automate)
                                                   Automate)            │
                                                                        ▼
                                                              Google Drive archive
                                                              (your Apps Script)
```

- **One file, no runtime.** A single Rust binary that serves its own web UI and keeps its data in SQLite. It runs on Windows (`digent.exe`), Linux, macOS and Docker.
- **No AI slop.** Each line is either an official title with its link, a date, a reference number found in the source text (Notification No., G.S.R., RBI/…), or a note a person typed. Nothing is paraphrased.
- **Tamper-evident approvals.** Each senior decision is bound to the SHA-256 of the exact draft they saw. If the draft is edited, the review links already sent stop working. The database itself refuses changes to content after review, refuses sending without approval, and refuses edits to the audit log.
- **Honest coverage.** If a portal blocked the request, changed its layout or needs JavaScript, the senior's copy says so. A gap is never silently skipped.
- **Power Automate in both directions.** Digent can hand each event to a flow, and a flow can trigger runs and record approvals (for example from Teams Approvals).
- **Google Drive archive.** A short Apps Script you deploy in your own Google account files every approved digest (HTML and PDF) by year and month and logs each step in a Sheet.
- **Ask Digent.** A search box over every item Digent has read ("GST notifications in november", "21/2026") that also answers working questions ("what is G.S.R.", "why is MCA blocked") from an editable notes file. No AI service; nothing leaves the PC.

![This week](docs/images/app-home.png)

| Ask: search with filters read from the question | Ask: a working answer from the notes |
|---|---|
| ![Ask search](docs/images/app-ask-search.png) | ![Ask learn](docs/images/app-ask-learn.png) |

| Digest with client preview (live data, 19 Dec 2026) | What clients receive |
|---|---|
| ![Digest](docs/images/app-digest.png) | ![Client email](docs/images/review-email.png) |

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
cp .env.example .env          # set DIGENT_API_KEY and DIGENT_PUBLIC_URL
docker login ghcr.io          # the image is private while the repository is
docker compose up -d          # open http://localhost:8080
```

`docker-compose.yml` runs `ghcr.io/iconexeaitest/digent` (built by the Release workflow for every `v*` tag; pin one with `DIGENT_VERSION=v0.3.0`). Use `docker compose build` to build it locally instead. Inside the container Digent listens on `0.0.0.0:8080` (`DIGENT_BIND`), which is why `DIGENT_API_KEY` is required. `DIGENT_PUBLIC_URL` is the address written into review links, so set it to one your seniors can open. Configuration and data live in `./digent-config`: edit `digent.toml` there for SMTP, schedule and recipients, then `docker compose restart`.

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

**Portals Digent cannot read.** MCA and parts of the Income Tax Department site refuse automated requests. They stay in the coverage table as Blocked, and the office uses **Add item by hand** on the draft to include what it finds there. Hand-entered items carry over, are claimed on approval and are searchable like any other.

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

### What was tested live (19 Dec 2026)

Each portal was opened and the way its page gets its data was traced. The source type follows from that.

| Portal | How the page gets its data | Digent source | Result |
|---|---|---|---|
| CBIC (taxinformation.cbic.gov.in) | Angular app calling a JSON API: `/api/cbic-notification-msts/fetchNotificationByCategory/<tax>/<series>`, `/api/cbic-circular-msts/fetchAllCircularsByTaxId/<tax>`, `/api/cbic-instruction-msts` | `json`, one per series: Central Tax, Central Tax (Rate), Integrated Tax, Integrated Tax (Rate), GST circulars, GST instructions. Customs tariff, non-tariff and circulars ship disabled | Read: 529, 222, 37, 234, 282 and 44 rows. Newest Central Tax: 08/2026 of 25-11-2026 |
| GST portal (gst.gov.in) | News page loads `/fomessage/newsupdates` (JSON) | `json` | Read: 20 advisories |
| SEBI | Server-rendered circular listing (date, title, link) | `html` with `table#sample_1 tbody tr` | Read: 25 circulars. The RSS feed mixes in enforcement orders, so it ships disabled |
| Income Tax e-Filing | Server-rendered Drupal list | `html` with `div.view-content .views-row` | Read: 10 items with notification numbers |
| Income Tax Department (incometaxindia.gov.in) | Not reachable for automated requests in testing | disabled | e-Filing news carries the same CBDT notifications |
| RBI | Official RSS | `rss` | Read |
| MCA | Akamai answers HTTP 403 to every automated client, headless browsers included | `html`, kept enabled so it shows as Blocked | Add MCA items by hand; the Gazette of India (egazette.gov.in) is the lawful source to automate later |

### Source types

- `rss`: a feed. Use one wherever a portal offers it.
- `json`: the data endpoint a portal's own page calls. Map the fields in `[sources.json]`: `items` (path to the list), `title`, `date`, `reference`, `url` and `filter`. Templates take `{field}`, `{nested.field}` or `{first|fallback}`; a filter such as `isActive!=N; tax.id=1000001` keeps only matching rows. CBIC returns its whole history on every call; Digent records it as history on the first read and reports only what appears later.
- `html`: a listing page. Set **Item selector** for the rows; without it a heuristic keeps links that read like regulatory documents or point at PDFs.

Digent identifies itself with an honest User-Agent and makes one request per source per run. It does not get around CAPTCHAs, firewalls or logins.

### CBIC on Linux and Docker

CBIC's server sends its own certificate but not the Sectigo intermediate that links it to a trusted root. Windows fetches the missing certificate by itself; OpenSSL does not. Digent ships that intermediate (`certs/`, verified against the Sectigo R46 root, valid to 2036) and adds it to its HTTP client, so CBIC works everywhere with full TLS checks. For another portal with the same fault, set `[fetch] extra_ca_file` to a PEM file.

## Ask Digent

The box at the top of every page. It reads a question in three ways:

| You type | Digent does |
|---|---|
| `what is pending`, `last run`, `status` | Summary of drafts, reviews, the last run and portals that were not read |
| `what is G.S.R.`, `difference between notification and circular`, `why is MCA blocked`, `how do I approve` | Answer from `knowledge.toml` |
| `GST notifications in november`, `RBI last 30 days`, `21/2026`, `e-invoice` | Full-text search (SQLite FTS5) over every item read, with regulator, period, document type and reference number taken from the question |

Questions it cannot answer are listed on the Ask page. To add or correct an answer, copy `knowledge.toml` into the data folder and edit it; an entry with the same `id` replaces the built-in one.

## Google Drive

[docs/GOOGLE_DRIVE.md](docs/GOOGLE_DRIVE.md) walks through deploying `integrations/google-apps-script/Code.gs` as a web app in your own Google account. Set `DIGENT_GAS_URL` (the web app URL) and `DIGENT_GAS_SECRET` (any long random string, also saved in the script's properties). Digent then posts review requests, decisions and releases; the script saves each approved digest as HTML and PDF in `Digent/<year>/<month>/` and logs every event in a "Digent log" Sheet. A Drive failure is logged on the digest but never holds up a client release.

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
| POST | `/api/digests/{id}/items` | Add an item by hand to a Draft: `{"category","title","url","reference","published"}` |
| POST | `/api/ask` · GET `/api/ask/unanswered` · `/api/ask/knowledge` | Ask Digent |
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
- [docs/GOOGLE_DRIVE.md](docs/GOOGLE_DRIVE.md): Drive archive through Apps Script
- [docs/PROTOTYPE_EVALUATION.md](docs/PROTOTYPE_EVALUATION.md): what went wrong in the first prototype and how this version fixes it

## Credits

The CBIC API paths were first documented by [vimarsh244/vidhikosh](https://github.com/vimarsh244/vidhikosh). The Sectigo intermediate's identity was cross-checked with the note in [Italian-Builders-Org/DoveVannoINostriSoldi](https://github.com/Italian-Builders-Org/DoveVannoINostriSoldi), which ran into the same missing-certificate problem on another site.

## License

MIT. Digent reproduces titles and links from public government sites. Check each portal's terms before redistributing, and always read the source document before acting on it.
