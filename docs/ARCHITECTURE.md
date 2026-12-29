# Architecture

One Rust library and two programs: `digent` (server and command line) and `digent-desktop` (the Windows window around it).

| Part | Module | Responsibility |
|---|---|---|
| Backend | `web.rs`, `db.rs`, `app.rs` | axum HTTP server, embedded UI, SQLite store with HITL triggers |
| Security | `auth.rs`, `guard.rs` | Users, roles, sessions, lock-out; refusal of private network addresses |
| Desktop | `desktop.rs` | One window (WebView2) on a server that only this PC can reach |
| Dashboard | `dashboard.rs` | Figures for the first page |
| Workers | `fetch.rs`, `egazette.rs`, `intake.rs`, `extract.rs`, `pipeline.rs`, `scheduler.rs` | Parallel fetch (4 at a time, 3 attempts), RSS/HTML/JSON extraction, bundled intermediates for portals with broken chains, baseline logic, weekly cron with catch-up |
| Compiler | `compiler.rs` | Deterministic payload, SHA-256, HTML and text renderings |
| Human-in-the-loop | `hitl.rs`, `recipients.rs` | State machine, review tokens, decisions, release |
| Delivery | `mailer.rs`, `automation.rs` | SMTP or `.eml` file outbox; Power Automate webhook or folder; Google Apps Script archive (never blocks a release) |
| Ask | `bot.rs`, `knowledge.toml` | Rule-based question reading, FTS5 search over `items`, notes from `knowledge.toml`, `bot_log` of unanswered questions |

## Run sequence

```
scheduler / "Read portals now" / POST /api/runs / `digent run`
  └─ pipeline::run  (one at a time: run_lock)
       ├─ fetch_source × N   (JoinSet + Semaphore(4))
       │    └─ status: ok | empty | blocked | js_only | error
       ├─ store_outcome      (INSERT OR IGNORE by item key; baseline rules; raw snapshot to disk)
       ├─ compile            (candidates = not baseline, not yet approved, seen ≤ 31 days)
       │    └─ insert_draft  (supersedes older Draft / PendingReview; revokes their links)
       └─ submit (scheduled runs with auto_submit)
            ├─ one token per senior (only its SHA-256 is stored)
            ├─ review email per senior
            └─ digest.review_requested event
```

## Safeguards and where they are enforced

| Rule | Application code | Database trigger |
|---|---|---|
| Content cannot change after review starts | `save_draft_payload` checks Draft | `trg_digest_frozen` |
| Only a pending digest can be approved or rejected | `decide` | `trg_digest_approve_only_from_review` |
| Only an approved digest can be marked Sent | `release`, `mark_forwarded` | `trg_digest_send_only_when_approved` |
| A client delivery needs an approved digest with the same hash | `release` | `trg_client_dispatch_needs_approval` |
| Each client gets each version once | skip already-delivered channels | partial unique index `uq_client_dispatch` |
| A decision binds to the exact version | `decide` compares `digest_sha256` (constant time) | token row stores the hash |
| A link works once, can be revoked, expires | single `UPDATE … WHERE used_at IS NULL AND revoked = 0 AND expires_at > now` | — |
| The person who submitted cannot approve | `decide` compares user and email | — |
| Each role does only its own work | `allowed` in `auth.rs`; unknown routes are refused | — |
| A change made to the audit log outside Digent is found | `verify_audit` recomputes the hash chain | — |
| The audit log cannot be rewritten | — | `trg_audit_no_update`, `trg_audit_no_delete` |
| Link scanners cannot approve | GET shows a page; only POST decides | — |
| Rejections must say why | `decide` | — |
| Network exposure needs a key | `serve` refuses a non-loopback bind without `DIGENT_API_KEY` | — |
| Secrets stay out of files | config names env vars only | — |

## What the compiler will and will not write

It **will** output: the official title (whitespace collapsed; "NEW" badges, file-size labels and trailing "Download" removed), the link, the date found next to the link, a reference number matched by a fixed regex, the source name, a human's note, and a fixed disclaimer.

It **will not** output: summaries, paraphrases, "key takeaways", impact ratings, or any sentence that is not in the source or typed by a person. If an office later wants AI summaries, add them as a clearly labelled field that the senior sees in review. Never mix them into the official titles.

## Why a window around a web page

The same pages serve the Windows app, the reviewer's browser and Docker. On Windows, `digent-desktop` starts the server on 127.0.0.1 and shows it with WebView2, which is part of Windows 11 and of current Windows 10. Where WebView2 is missing, Digent opens in the default browser and says so.

## MCA

mca.gov.in answers automated programs with HTTP 403 (Akamai). Ways to get past that work by pretending to be a person's browser: hiding the automation flag, copying a browser's TLS fingerprint, renting home connections. Digent does none of these. An office that signs compliance work should not depend on a disguise, and each one breaks when the firewall is updated. The Gazette is the legal publication of the same notifications and can be read openly.
