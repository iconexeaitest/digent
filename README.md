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

- **A dashboard first.** Where the digest stands, what waits for whom, twelve weeks of notices by regulator, and which portals were read.
- **Three roles.** Admin, reviewer and worker, each with their own sign-in. The person who sends a draft for review cannot approve it.
- **One program.** Rust, with its own web pages and a SQLite database. An x64 Windows app with an installer, or a Docker container.
- **No AI slop.** Each line is either an official title with its link, a date, a reference number found in the source text (Notification No., G.S.R., RBI/…), or a note a person typed. Nothing is paraphrased.
- **Tamper-evident approvals.** Each senior decision is bound to the SHA-256 of the exact draft they saw. If the draft is edited, the review links already sent stop working. The database itself refuses changes to content after review, refuses sending without approval, and refuses edits to the audit log.
- **Honest coverage.** If a portal blocked the request, changed its layout or needs JavaScript, the senior's copy says so. A gap is never silently skipped.
- **Power Automate in both directions.** Digent can hand each event to a flow, and a flow can trigger runs and record approvals (for example from Teams Approvals).
- **Google Drive archive.** A short Apps Script you deploy in your own Google account files every approved digest (HTML and PDF) by year and month and logs each step in a Sheet.
- **Ask Digent.** A search box over every item Digent has read ("GST notifications in november", "21/2026") that also answers working questions ("what is G.S.R.", "why is MCA blocked") from an editable notes file. No AI service; nothing leaves the PC.

![Dashboard, live data of 29 December 2026](docs/images/dashboard.png)

| The draft | What the reviewer sees |
|---|---|
| ![Draft](docs/images/draft.png) | ![Review](docs/images/review.png) |

| Hand checks for MCA circulars | Ask Digent |
|---|---|
| ![Hand checks](docs/images/checks.png) | ![Ask](docs/images/ask.png) |

---


**New in 2.1**

- Your own categories (Economics, Geopolitics, Data Protection and any other), with filters on every page. Click a day on the dashboard map to list its notices.
- [YouTube channels](docs/YOUTUBE.md) under any category, with searchable transcripts and word-for-word quotations.
- [MCP server](docs/MCP.md): connect any AI assistant. It can read; approving and sending stay with people.
- Source links open the portal's own page. Income Tax notifications and circulars are weekly hand checks, because that site refuses automated readers.

## Quick start: Windows

1. Open [installers/Digent-2.1](installers/Digent-2.1), download `Digent-2.1-x64.zip` and unzip it.
2. Run `Digent-2.1-setup-x64.exe`. It needs no administrator rights. The program is not signed, so Windows may warn; the folder's README says how to check the download.
3. Open **Digent** from the desktop. The first page creates the admin.
4. In **Recipients**, add clients and at least one senior. In **Users**, give the senior a reviewer account.
5. On the **Dashboard**, press **Read portals now**, open the draft and send it for review.

Mail starts in **file mode**: emails are written to `data\mail-outbox\*.eml`, and you can open them in Outlook to see exactly what would be sent. Switch to real SMTP when you are happy (below).

Settings and data are in `%LOCALAPPDATA%\Digent`. The weekly run fires on Mondays at 07:30 IST while Digent is open. If the PC was off, it runs at the next start. To run without a window, start `digent-server.exe serve` with Task Scheduler.

## Quick start: Docker

```bash
cp .env.example .env
```

Set `DIGENT_API_KEY` in `.env` (`openssl rand -hex 24` makes one). On Linux, also run `mkdir digent-config` and set `DIGENT_UID` and `DIGENT_GID` to the output of `id -u` and `id -g`. Then:

```bash
docker compose up -d --build
```

Open <http://localhost:8080>. The first page asks for the key once, so nobody else on the network can claim a fresh install. The container has a read-only file system, no privileges, no shell, and can be reached only from this PC until you set `DIGENT_PORT_BIND=0.0.0.0`. Settings and data are in `./digent-config`. `tests/compose.sh` checks all of this.

## Users and roles

| | Worker | Reviewer | Admin |
|---|---|---|---|
| Dashboard, digests, Ask, help | yes | yes | yes |
| Read portals, edit a draft, hand checks, send for review | yes | no | yes |
| Approve or reject | no | yes | yes |
| Release an approved digest | yes | yes | yes |
| Add sources and client addresses | yes | no | yes |
| Senior reviewers, users, settings | no | no | yes |
| Audit log | no | yes | yes |

Nobody approves a draft they sent for review themselves. An admin who works alone can switch that rule off under Users; the audit log records it.

Forgotten admin password: `digent-server.exe reset-password NAME`, or `docker compose run --rm digent reset-password NAME`.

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

**MCA.** The MCA site refuses automated programs (HTTP 403). Digent does not disguise itself to get in. It takes MCA's notifications (Companies Act rules, G.S.R. and S.O.) from the Gazette of India, where they are legally published. General Circulars are not published in the Gazette, so **Hand checks** asks a person once a week to open the MCA page, and paste what is new. A period without that check says so on the reviewer's copy.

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

### What was tested live (29 Dec 2026)

Each portal was opened and the way its page gets its data was traced. The source type follows from that.

| Portal | How the page gets its data | Digent source | Result |
|---|---|---|---|
| CBIC (taxinformation.cbic.gov.in) | Angular app calling a JSON API: `/api/cbic-notification-msts/fetchNotificationByCategory/<tax>/<series>`, `/api/cbic-circular-msts/fetchAllCircularsByTaxId/<tax>`, `/api/cbic-instruction-msts` | `json`, one per series: Central Tax, Central Tax (Rate), Integrated Tax, Integrated Tax (Rate), GST circulars, GST instructions. Customs tariff, non-tariff and circulars ship disabled | Read: 529, 222, 37, 234, 282 and 44 rows. Newest Central Tax: 08/2026 of 25-11-2026 |
| GST portal (gst.gov.in) | News page loads `/fomessage/newsupdates` (JSON) | `json` | Read: 20 advisories |
| SEBI | Server-rendered circular listing (date, title, link) | `html` with `table#sample_1 tbody tr` | Read: 25 circulars. The RSS feed mixes in enforcement orders, so it ships disabled |
| Income Tax e-Filing | Server-rendered Drupal list | `html` with `div.view-content .views-row` | Read: 10 items with notification numbers |
| Income Tax Department (incometaxindia.gov.in) | Not tested: the test network could not reach it | disabled | e-Filing news and the Gazette carry CBDT notifications |
| RBI | Official RSS, two feeds | `rss` | Read: 10 and 5 items |
| ICAI | Server-rendered list | `html` | Read: 13 announcements |
| Gazette of India (egazette.gov.in) | Search form by ministry and date | `egazette`, one for MCA and one for CBDT | Read: 5 and 30 gazettes |
| MCA (mca.gov.in) | Akamai answers HTTP 403 to automated programs | `manual` | Weekly hand check for General Circulars |

### Source types

- `rss`: a feed. Use one wherever a portal offers it.
- `json`: the data endpoint a portal's own page calls. Map the fields in `[sources.json]`: `items` (path to the list), `title`, `date`, `reference`, `url` and `filter`. Templates take `{field}`, `{nested.field}` or `{first|fallback}`; a filter such as `isActive!=N; tax.id=1000001` keeps only matching rows. CBIC returns its whole history on every call; Digent records it as history on the first read and reports only what appears later.
- `egazette`: the Gazette of India, by ministry and department.
- `manual`: a page a person checks once a week, with paste-in.
- `html`: a listing page. Set **Item selector** for the rows; without it a heuristic keeps links that read like regulatory documents or point at PDFs.

Digent identifies itself with an honest User-Agent and makes one request per source per run. It does not get around CAPTCHAs, firewalls or logins.

### CBIC and the Gazette on Linux and Docker

These servers send their own certificate but not the intermediate that links it to a trusted root. Windows fetches the missing certificate by itself; OpenSSL does not. Digent ships the missing certificates (see [certs](certs/README.md)), so both work everywhere with full TLS checks. For another portal with the same fault, set `[fetch] extra_ca_file` to a PEM file.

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

Every endpoint is under `/api`. People sign in; Power Automate sends the key from `DIGENT_API_KEY` as `X-Api-Key: <key>` or `Authorization: Bearer <key>`. The key can start runs, prepare and release digests, and record the decision of a known reviewer. It cannot change users, sources, recipients or settings.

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
digent reset-password NAME                 # set a new password
digent health                              # exit code 0 when the server answers
```

## Data and audit

Everything lives in the `data` folder: `digent.db` (SQLite), `snapshots/` (a raw copy of each page read, named by its SHA-256, so every item can be traced to the page it came from), and `mail-outbox/` in file mode. Back up the folder to back up everything.

## Security

- Passwords are stored as Argon2id hashes. Five wrong ones lock the name for 15 minutes. Sessions end after 60 idle minutes or 12 hours.
- Every change needs a token of the signed-in page; requests from other sites are refused. The pages load nothing from other servers.
- A source address that leads to a private or local network is refused, also after a redirect.
- Each audit entry carries the hash of the one before it. **Audit log** checks the chain and names the first entry that was changed.
- Secrets come from environment variables only. Over the internet, put Digent behind a reverse proxy with https.

## Docs

- [Build plan of 2.0](docs/BUILD_PLAN_V2.html), [test cases](docs/test-report/) and [test report](docs/test-report/) for 2.1
- [User guide](docs/guide/) (Word)
- [docs/LEARN_RUST.md](docs/LEARN_RUST.md): learn Rust from Digent's own code

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): components, the state machine and the safeguards
- [docs/POWER_AUTOMATE.md](docs/POWER_AUTOMATE.md): flow recipes
- [docs/GOOGLE_DRIVE.md](docs/GOOGLE_DRIVE.md): Drive archive through Apps Script
- [docs/PROTOTYPE_EVALUATION.md](docs/PROTOTYPE_EVALUATION.md): what went wrong in the first prototype and how this version fixes it

## Credits

The CBIC API paths were first documented by [vimarsh244/vidhikosh](https://github.com/vimarsh244/vidhikosh). The Sectigo intermediate's identity was cross-checked with the note in [Italian-Builders-Org/DoveVannoINostriSoldi](https://github.com/Italian-Builders-Org/DoveVannoINostriSoldi), which ran into the same missing-certificate problem on another site.

## License

MIT. Digent reproduces titles and links from public government sites. Check each portal's terms before redistributing, and always read the source document before acting on it.
