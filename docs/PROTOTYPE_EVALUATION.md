# Evaluation of the first prototype (AGY build)

The uploaded prototype (`digent_apps.zip`, 61 files, about 7,600 lines) was reviewed before this version was written. The intent was sound: Human-in-the-Loop (HITL), citation-locked, deterministic compile, SHA-bound approvals. The delivery did not match it. The findings below are ranked by impact.

## Findings

| # | Area | What the prototype did | Impact | Fixed here by |
|---|---|---|---|---|
| 1 | **Architecture drift** | The brief was a Rust backend. The Rust crates are "Phase 0" stubs: the scraper only hashes offline fixtures, live SMTP and Power Automate are "deferred to Phase 3", and the desktop command compiles a synthetic fixture claim. The working app is a separate Python runtime (`desktop_runtime/*.py`, pywebview + PyInstaller), written because Rust was not installed on the build machine (stated in `DESKTOP_BUILD_NOTES.md`). | Two codebases that drift apart, and the Rust side was never compiled or run. The shipped `.exe` is Python. | A single Rust binary that does everything; 14 tests, including full HITL flows. |
| 2 | **No senior email** | Despite the "two-stage mailer" label, there is no stage-one email to the senior. Approval happens inside the desktop UI, which then shows a one-time token that someone must paste back to dispatch. | The core HITL workflow (senior reads the email and approves) did not exist. | The review email carries a personal approve/reject link per senior. The decision page works from any browser that can reach the server. |
| 3 | **Approval expired in 60 minutes** | `ttl_minutes=60` on approval receipts. | A weekly digest reviewed the next morning could never be sent. | Review links are valid 7 days by default (configurable). Approval itself does not expire. |
| 4 | **Not a weekly digest** | One bundle per portal per run. | Clients would get four or more separate emails. | One digest per week, grouped by section, de-duplicated across sources. |
| 5 | **Live fetching mostly failed** | Seeded URLs included the CBIC Angular app (empty to plain HTTP), the Income Tax homepage (not a listing), and the same URL twice for GST and Customs. The fallback was a manual "Capture Browser" window. | The workflow depended on a person clicking through portals, so it was not automation. | RSS feeds where available, a heuristic HTML extractor, and explicit `js_only` / `blocked` statuses shown to the senior. CBIC ships disabled, with the reason recorded. |
| 6 | **No scheduler** | `schedule_cron` existed in `sources.toml`, but nothing read it. | Nothing ran weekly. | A cron scheduler with catch-up after the PC was off, plus `digent run` for Task Scheduler and `POST /api/runs` for Power Automate. |
| 7 | **First-run flood** | No baseline: every row already on a portal looked new. | The first digest would list years of archive. | A baseline on the first read of each source; only items dated inside the window count. |
| 8 | **Speculative-phrase filter was a no-op** | The compiler stripped only the first occurrence of each phrase, from official titles that never contain such phrases. | It looked like a safety feature but did nothing. | No generated text exists to filter. The compiler only copies titles, links, dates and regex-found references. |
| 9 | **Power Automate was a file drop only** | JSON written to a folder; no webhook, no inbound API. | Teams Approvals and Outlook sending could not be wired up. | Webhook and folder outbound, an API with a key for inbound, and documented flows. |
| 10 | **Unsafe default recipient** | Fell back to `compliance@client.example` when none was set. | Silent misdelivery risk. | Release fails if there are no active clients. |
| 11 | **Build artefacts committed** | `build/`, the PyInstaller `.exe`, and `__pycache__` were in the source zip. | Large repository, unreviewable binaries. | `.gitignore`; binaries come from the GitHub Actions release workflow. |
| 12 | **Over-engineered framing** | An "ADK-inspired agent framework" (Runner, sessions, compaction, lifecycle callbacks) around what is a fetch → parse → store loop. | Code volume without behaviour. | Plain functions. The "agents" are concurrent fetch workers with honest statuses. |

## What was worth keeping (and was kept)

- Database triggers that enforce the HITL rules independently of application code.
- Binding approval to `bundle_sha256`, and storing only the hash of the token.
- Idempotent client dispatch (now per recipient and per version).
- Secrets only as environment-variable references.
- Honest labelling: no claims of "learning" or "AI" where there is none.
