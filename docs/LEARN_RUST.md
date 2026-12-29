# Learn Rust from Digent

For someone who can follow a spreadsheet formula but has not written Rust. You will read real pieces of this program, in an order where each uses only what came before. Give it an evening; run the exercises as you go.

Every block headed with a file name is copied from that file, and `cargo test` fails if the two ever differ.

## 1. Set up and run it

1. Install Rust from <https://rustup.rs>. On Windows, say yes when it offers the Visual Studio build tools.
2. Get the code and start it:

```bash
git clone -b v2 https://github.com/iconexeaitest/digent.git
```

```bash
cd digent
```

```bash
cargo run
```

`cargo` is Rust's one tool for everything. The first build takes a few minutes because it also builds the libraries listed in `Cargo.toml`. Later builds take seconds.

| Command | Use |
|---|---|
| `cargo check` | Is the code correct? Fastest answer. |
| `cargo run` | Build and start |
| `cargo test` | Run the tests |
| `cargo clippy` | Suggestions from a strict reviewer |

## 2. Where things are

| File | Job |
|---|---|
| `src/main.rs` | The front door, six lines |
| `src/lib.rs` | Reads settings, opens the database, starts the web server |
| `src/fetch.rs`, `src/egazette.rs` | Visit the portals |
| `src/extract.rs` | Pick titles, dates and links out of a page |
| `src/pipeline.rs` | One weekly run, start to finish |
| `src/hitl.rs` | Draft, review, approval, release |
| `src/auth.rs` | Users, roles, passwords |
| `src/web.rs` | Every web address the browser can call |

Start with the front door:

```rust
// src/main.rs
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    digent::cli().await
}
```

`fn main` is where the program starts. `-> anyhow::Result<()>` says it ends either well (with nothing to report) or with an error. Leave `async` and `.await` for section 9.

## 3. A struct is a row with named columns

```rust
// src/extract.rs
pub struct ExtractedItem {
    pub title: String,
    pub url: String,
    pub published: Option<NaiveDate>,
    pub reference: Option<String>,
}
```

One notice from a portal. Each field has a type after the colon, fixed forever: a title can never hold a date by accident. `pub` lets other files use it.

## 4. Option: a blank cell you cannot forget

Many portals print no date. In a spreadsheet you would leave the cell empty, and some formula would later go wrong quietly. Rust has no hidden blanks. `Option<NaiveDate>` is either `Some(date)` or `None`, and the compiler refuses code that uses the date without dealing with `None`.

You deal with it by name, with `match`, or by asking a question such as `is_some_and`.

## 5. An enum is a list of allowed values

```rust
// src/hitl.rs
pub enum Decision {
    Approve,
    Reject,
}
```

A decision is one of two things. There is no third value and no spelling mistake. Text from outside must first be turned into one:

```rust
// src/hitl.rs
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "approve" | "approved" => Some(Self::Approve),
            "reject" | "rejected" => Some(Self::Reject),
            _ => None,
        }
    }
```

`match` compares from top to bottom. `|` means or. `_` catches everything else. The last expression, with no semicolon, is the answer of the function; Rust seldom needs the word `return`.

`match` must cover every case. If someone adds `Decision::Postpone`, every `match` that forgot it stops compiling. The compiler hands you the list of places to update.

**Try it.** Add `"ok" => Some(Self::Approve),` as a new line, then run `cargo check`. It passes. Think about whether a senior's "ok" should release a digest to clients, then undo it.

## 6. Result and `?`: errors are values

Reading a file or a database can fail. Such functions return `Result`: `Ok(value)` or `Err(reason)`. Here is Digent running several database steps as one:

```rust
// src/db.rs
    pub fn tx<T>(&self, f: impl FnOnce(&rusqlite::Transaction) -> Result<T>) -> Result<T> {
        let mut guard = self.conn.lock().map_err(|_| anyhow::anyhow!("database lock poisoned"))?;
        let tx = guard.transaction()?;
        let out = f(&tx)?;
        tx.commit()?;
        Ok(out)
    }
```

The `?` after a step means: if this failed, stop here and hand the error to whoever called me. Read the body again with that in mind. If `f` fails, `commit` is never reached and the database undoes everything. It is double entry for code: both sides are posted or neither is.

Two more words appear here. `let` names a value. `let mut` names one that may change; without `mut` it cannot.

## 7. Ownership and borrowing

This is the part people find hard, so take the idea first. Every value has exactly one owner. When the owner goes out of scope, the value is cleaned up. Others may borrow it:

- `&value`: may look. Any number of readers at once.
- `&mut value`: may change. Only one at a time, and no readers meanwhile.

It works like a physical file in an office. Many people can read it on the table; one person at a time may write in it, and nobody reads while they do.

```rust
// src/extract.rs
    pub fn key(&self) -> String {
        let mut h = Sha256::new();
        h.update(self.url.trim().as_bytes());
        h.update(b"|");
        h.update(self.title.to_lowercase().as_bytes());
        hex::encode(h.finalize())
    }
```

`&self` borrows the notice: the function looks at its link and title and leaves it untouched. `h` is owned here, so it may change (`mut`), and it is gone when the function ends. The new `String` is handed to the caller, who becomes its owner. This key is how Digent knows next week that it has already seen a notice.

When you do need a second copy, you say so with `.clone()`. Copies are never made behind your back.

## 8. Closures and iterators

Digent locks a user name for 15 minutes after five wrong passwords. Old entries are swept out with one line:

```rust
// src/auth.rs
        m.retain(|_, (_, at)| at.elapsed() < LOCK_FOR);
```

`|_, (_, at)| ...` is a small function without a name, a closure. `retain` calls it for each entry and keeps those where it answers true. `_` means "I do not need this one".

Lists work the same way, as a chain of steps, much like a filter followed by a formula column. This finds the next Monday 07:30:

```rust
// src/scheduler.rs
pub fn next_run(app: &AppRef) -> Option<DateTime<Utc>> {
    if !app.cfg.schedule.enabled {
        return None;
    }
    let s = parse_cron(&app.cfg.schedule.cron).ok()?;
    s.upcoming(app.tz).next().map(|d| d.with_timezone(&Utc))
}
```

`upcoming` is an endless list of future times. Asking for `next()` computes only the first. `map` changes what is inside the `Option` and leaves `None` alone. `?` works on `Option` too: no valid schedule, answer `None`.

## 9. Doing many things while waiting

Reading a portal is mostly waiting. An `async fn` can pause at each `.await` and let other work go on. Digent reads a page piece by piece and stops if it grows suspiciously large:

```rust
// src/fetch.rs
pub async fn read_limited(mut resp: reqwest::Response) -> anyhow::Result<Vec<u8>> {
    let mut out = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| anyhow::anyhow!("reading body: {}", describe_reqwest_error(&e)))? {
        if out.len() + chunk.len() > MAX_BODY {
            anyhow::bail!("the page is larger than {} MB; Digent stopped reading", MAX_BODY / 1024 / 1024);
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}
```

`while let Some(chunk)` repeats as long as there is another piece. `bail!` leaves at once with an error. Several of these run side by side during a weekly run, started in `run_inner` in `src/pipeline.rs`.

Work that runs side by side must share the database and settings safely. `Arc` is a shared owner that counts its holders, and `Mutex` is the key to a room only one may enter:

```rust
// src/app.rs
pub type AppRef = Arc<App>;
```

If you forget the lock, the program does not compile. In most languages you would find out in production.

## 10. Follow one click

You press Read portals now. The browser sends a request, and `src/web.rs` has a table of addresses and functions. A small one:

```rust
// src/web.rs
async fn audit_verify(State(app): State<AppRef>) -> R<Json<Value>> {
    Ok(Json(json!(app.db.with(crate::db::verify_audit).map_err(ise)?)))
}
```

The web library reads the parameter list and supplies what each function asks for, here the shared `App`. What it returns is turned into JSON.

Before any such function runs, `authorise` in the same file checks who is asking and `allowed` in `src/auth.rs` checks the role. Open `allowed` now. It is one `match`, ending in `_ => false`: whatever is not listed is refused.

## 11. Tests sit beside the code

At the end of most files is a block marked `#[cfg(test)]`. It is left out of the program you ship.

```rust
// src/auth.rs
    #[test]
    fn password_rules() {
        assert!(check_password_rules("short", "asha").is_err());
        assert!(check_password_rules("password1234", "asha").is_err());
        assert!(check_password_rules("aaaaaaaaaaaaaaaa", "asha").is_err());
        assert!(check_password_rules("asha-likes-mango", "asha").is_err());
        assert!(check_password_rules("mango ledger river kite", "asha").is_ok());
    }
```

Run only this one:

```bash
cargo test password_rules
```

## 12. Exercises

1. **Warm-up.** In `clean_title` in `src/extract.rs`, find how "(PDF, 240 KB)" is removed from titles. Write a test for a title of your own.
2. **A stricter password.** Raise `MIN_PASSWORD` in `src/auth.rs` to 14 and run the tests. Which ones notice?
3. **Let the compiler lead.** Add `Observer` to `enum Role`. Run `cargo check` and fix what it lists, one message at a time. An observer should only read. The compiler cannot check that for you: some lines in `allowed` end in `true` for everybody, and one of them lets people release a digest. Find it, fix it, and write the test.
4. **A new answer.** Add an entry to `knowledge.toml`, delete the copy in your data folder, restart and ask for it. No Rust needed, and a good way to see data and code kept apart.
5. **Harder.** In `src/dashboard.rs`, change `WEEKS` from 12 to 8, then follow the number to the screen through `ui/charts.js`.

## 13. Reading compiler messages

They are long because they are helpful. Read the first line, then the line starting with `help:`. It often contains the exact correction. For a code such as `E0382`, run `rustc --explain E0382`.

| Message | Usually means |
|---|---|
| `borrow of moved value` | You gave the value away, then used it. Borrow with `&`, or `.clone()`. |
| `expected String, found &str` | Text you own against text you borrow. Add `.to_string()`, or `&` the other way. |
| `non-exhaustive patterns` | A `match` forgot a case. |
| `cannot borrow as mutable` | Write `let mut`. |

## 14. Next

- *The Rust Programming Language*, the official book, free: <https://doc.rust-lang.org/book/>
- Rustlings, small exercises in the terminal: <https://github.com/rust-lang/rustlings>
- [ARCHITECTURE.md](ARCHITECTURE.md) for why Digent is built this way
