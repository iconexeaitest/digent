# Digent

Weekly digest of Indian government notifications. A single Rust binary (axum, SQLite, embedded UI in `ui/`). A senior approves every digest before any client receives it.

## Commands
- Test: `cargo test --locked` (CI runs this on Linux, Windows and macOS)
- Build: `cargo build --release`
- Run: `digent serve` (default), `digent run [--submit]`, `digent check`, `digent init`
- A `v*` tag triggers the release workflow (binaries and Docker image). Do not tag unless asked.

## Where things are
`fetch.rs`, `extract.rs`, `pipeline.rs`, `scheduler.rs` read the portals; `compiler.rs` builds the payload; `hitl.rs`, `recipients.rs` approval state; `mailer.rs`, `automation.rs` delivery; `web.rs`, `db.rs`, `app.rs` server and store; `bot.rs` with `knowledge.toml` answers questions. Read `docs/ARCHITECTURE.md` before changing the state machine.

## Invariants (change only if I ask for that change by name)
- No client send without an approval bound to the SHA-256 of that exact draft.
- The database triggers that enforce approval and the append-only audit log stay.
- The compiler writes no generated text: official titles, links, dates, regex-found references, a person's note, the disclaimer.
- A portal that blocks the request is reported as Blocked. Do not work around CAPTCHAs, firewalls or logins (MCA answers 403).
- Secrets come from environment variables only.

## Working rules
- Do what was asked; list other ideas at the end.
- Run the tests for what you changed, once, and the full suite once at the end.
- For changes to approval, delivery or the database schema, add a test for the refused case as well as the allowed one.
- Report what changed, what you assumed and what you did not test.
