# Architecture

One Rust binary with six parts:

| Part | Module | Responsibility |
|---|---|---|
| Backend | `web.rs`, `db.rs`, `app.rs` | axum HTTP server, embedded UI, SQLite store with HITL triggers |
| Workers | `fetch.rs`, `extract.rs`, `pipeline.rs`, `scheduler.rs` | Parallel fetch (4 at a time, 3 attempts), RSS/HTML/JSON extraction, bundled intermediates for portals with broken chains, baseline logic, weekly cron with catch-up |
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
| The audit log cannot be rewritten | — | `trg_audit_no_update`, `trg_audit_no_delete` |
| Link scanners cannot approve | GET shows a page; only POST decides | — |
| Rejections must say why | `decide` | — |
| Network exposure needs a key | `serve` refuses a non-loopback bind without `DIGENT_API_KEY` | — |
| Secrets stay out of files | config names env vars only | — |

## What the compiler will and will not write

It **will** output: the official title (whitespace collapsed; "NEW" badges, file-size labels and trailing "Download" removed), the link, the date found next to the link, a reference number matched by a fixed regex, the source name, a human's note, and a fixed disclaimer.

It **will not** output: summaries, paraphrases, "key takeaways", impact ratings, or any sentence that is not in the source or typed by a person. If an office later wants AI summaries, add them as a clearly labelled field that the senior sees in review. Never mix them into the official titles.

## Why a localhost web UI instead of a desktop shell

The same binary then works as a Windows double-click app, a Linux service, and a Docker container, with no WebView2, Tauri toolchain or Python runtime to install. Seniors on the office network use the same server through their review links.
