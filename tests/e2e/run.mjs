// Browser and API tests of the whole program.
//   node tests/e2e/run.mjs <digent program> <output folder>
// Needs playwright (or playwright-core with CHANNEL=msedge). Starts and stops its own copies of Digent.
import { spawn, spawnSync } from "node:child_process";
import { createRequire } from "node:module";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import CASES from "./cases.mjs";
import { portal, GST, LAW, FEED, COPIED, iso, VIDEOS, TRANSCRIPT, YT_KEY } from "./portal.mjs";
const require = createRequire(import.meta.url);
let pw; for (const m of ["playwright", "playwright-core", ...(process.env.NODE_PATH || "").split(path.delimiter).map((d) => path.join(d, "playwright"))]) { try { pw = require(m); break; } catch {} }
const BIN = path.resolve(process.argv[2]), OUT = path.resolve(process.argv[3]);
fs.rmSync(OUT, { recursive: true, force: true });
fs.mkdirSync(OUT, { recursive: true });
const root = fs.mkdtempSync(path.join(os.tmpdir(), "digent-e2e-"));
const KEY = "dummy-automation-key", MCP = "dummy-assistant-key-2026", PW = { asha: "mango ledger river kite", ravi: "copper window seven maple", meena: "bright anchor violet stone" }, TEMP = "temporary-pass-2026";

// ----- Digent under test ----------------------------------------------------
async function digent(name, port, { priv, sources, from, keys = {} }) {
  const dir = path.join(root, name);
  if (from) fs.cpSync(from, dir, { recursive: true }); else fs.mkdirSync(dir);
  const cfg = fs.readFileSync(new URL("../../digent.example.toml", import.meta.url), "utf8")
    .replaceAll("8080", String(port)).replace("open_browser = true", "open_browser = false").replace('firm_name = "Your Firm Name"', 'firm_name = "Menon and Rao"')
    .replace("[fetch]", `[fetch]\nyoutube_api = "${P}/yt"\nallow_private_hosts = ${priv}`).replace(/allow_private_hosts = false\s*#.*\n/, "\n");
  fs.writeFileSync(path.join(dir, "digent.toml"), cfg);
  if (sources) fs.writeFileSync(path.join(dir, "sources.toml"), sources);
  const env = { ...process.env, DIGENT_API_KEY: KEY, DIGENT_MCP_KEY: "", DIGENT_YOUTUBE_KEY: "", ...keys, DIGENT_NO_BROWSER: "1", NO_PROXY: "127.0.0.1,localhost", no_proxy: "127.0.0.1,localhost" };
  const p = spawn(BIN, ["-c", path.join(dir, "digent.toml"), "serve"], { cwd: dir, env, stdio: ["ignore", fs.openSync(path.join(dir, "log.txt"), "w"), fs.openSync(path.join(dir, "log.txt"), "a")] });
  process.on("exit", () => p.kill());
  const base = `http://localhost:${port}`;
  for (let i = 0; i < 80; i++) { if (p.exitCode !== null) throw new Error("stopped at once: " + fs.readFileSync(path.join(dir, "log.txt"))); try { if ((await fetch(base + "/healthz")).ok) break; } catch { await sleep(150); } if (i === 79) throw new Error("did not start: " + fs.readFileSync(path.join(dir, "log.txt"))); }
  return { dir, base, port, stop: () => new Promise((ok) => { if (p.exitCode !== null || p.signalCode) return ok(); p.once("exit", ok); p.kill(); }) };
}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const srv = await portal(), P = `http://127.0.0.1:${srv.address().port}`;
const src = (id, name, category, kind, url, more = "") => `[[sources]]\nid = "${id}"\nname = "${name}"\ncategory = "${category}"\nkind = "${kind}"\nurl = "${url}"\n${more}\n`;
const SOURCES = src("feed", "Reserve Bank feed (test)", "RBI / FEMA", "rss", P + "/feed.xml") +
  src("law", "Securities data (test)", "SEBI", "json", P + "/api", `page_url = "https://www.sebi.gov.in/legal/circulars.html"\n[sources.json]\nitems = "data"\ntitle = "{title}"\ndate = "when"\nurl = "${P}/law/{id}"`) +
  src("refuse", "Portal that refuses (test)", "Customs", "html", P + "/refuse") + src("app", "Portal built in the browser (test)", "Customs", "html", P + "/app") +
  src("mca-notifications", "MCA: General Circulars", "Corporate Laws", "assisted", "https://www.mca.gov.in/content/mca/global/en/acts-rules/ebooks/circulars.html") +
  src("other-check", "State portal (test)", "GST", "assisted", "https://www.example.gov.in/list");

// ----- API client -------------------------------------------------------------
class Client {
  constructor(base) { this.base = base; this.cookie = ""; this.csrf = ""; }
  async raw(method, p, body, headers = {}) {
    const r = await fetch(this.base + p, { method, redirect: "manual", headers: { ...(this.cookie && { Cookie: this.cookie }), ...(this.csrf && { "X-CSRF-Token": this.csrf }), ...(body !== undefined && { "Content-Type": "application/json" }), ...headers }, body: body === undefined ? undefined : typeof body === "string" ? body : JSON.stringify(body) });
    const c = r.headers.get("set-cookie"); if (c) { this.setCookie = c; this.cookie = c.split(";")[0]; }
    const t = await r.text(); let j; try { j = JSON.parse(t); } catch { j = t; }
    return { s: r.status, b: j, h: r.headers };
  }
  async ok(method, p, body) { const r = await this.raw(method, "/api" + p, body); if (r.s !== 200) throw new Error(`${method} ${p}: ${r.s} ${r.b?.error || ""}`); return r.b; }
  async login(u, p) { this.csrf = ""; const r = await this.raw("POST", "/api/auth/login", { username: u, password: p }); this.csrf = (await this.raw("GET", "/api/auth/state")).b.csrf || ""; return r; }
}
const KEYED = (c) => ({ raw: (m, p, b) => c.raw(m, "/api" + p, b, { "X-Api-Key": KEY }) });
// ----- running cases -------------------------------------------------------------
const results = [], shotsOf = {}, only = process.env.ONLY;
let current = null;
// What each case asked Digent and what it answered; shown where a case has no screen of its own.
let trace = [];
const plainFetch = globalThis.fetch;
globalThis.fetch = async (u, o = {}) => { const a = await plainFetch(u, o); const url = new URL(u); let body = ""; try { body = (await a.clone().text()).slice(0, 400); } catch {}
  trace.push([o.method || "GET", url.pathname.replace(/[\w-]{30,}/g, "…"), a.status, /^\{"error"/.test(body) ? JSON.parse(body).error : ""]); return a; };
const esc = (t) => String(t).replace(/[&<>"]/g, (c) => `&#${c.charCodeAt(0)};`);
async function record(id, title, observed) {
  const pg = await person({ viewport: { width: 1000, height: 200 } }), rows = trace.slice(-16);
  await pg.setContent(`<style>body{font:15px Arial;margin:24px;color:#1a1a1a}h1{font-size:18px}td{padding:5px 14px 5px 0;border-top:1px solid #ddd;vertical-align:top}p{color:#595959}code{font:14px monospace}</style><h1>${id} ${esc(title)}</h1><p>Recorded by the test: what it asked Digent, and the answer${rows.length < trace.length ? ` (last ${rows.length} of ${trace.length})` : ""}</p><table>${rows.map((x) => `<tr><td><code>${x[0]}</code><td><code>${esc(x[1])}</code><td><b>${x[2]}</b><td>${esc(x[3])}`).join("")}</table><p>Result: ${esc(observed)}</p>`);
  await pg.screenshot({ path: path.join(OUT, `record-${id}.png`), fullPage: true }); await pg.context().close(); (shotsOf[id] ||= []).push({ file: `record-${id}.png`, caption: "Requests and answers recorded by the test" });
}
const must = (cond, msg) => { if (!cond) throw new Error(msg); };
async function test(id, fn) {
  const c = CASES.find((x) => x[0] === id); if (!c) throw new Error("no case " + id);
  current = id; trace = []; const t = Date.now(); let status = "Pass", observed = "";
  try { observed = (await fn()) || ""; } catch (e) { status = "Fail"; observed = e.message.split("\n")[0]; try { await page.screenshot({ path: path.join(OUT, id + "-failed.png") }); } catch {} }
  if (status === "Pass" && !shotsOf[id]) await record(id, c[2], observed);
  results.push({ id, area: c[1], title: c[2], steps: c[3], expected: c[4], status, observed, ms: Date.now() - t, shots: shotsOf[id] || [] });
  console.log(`${status === "Pass" ? "ok  " : "FAIL"} ${id} ${c[2]}${status === "Fail" ? "\n     " + observed : ""}`);
}
const browser = await pw.chromium.launch({ channel: process.env.CHANNEL || undefined });
const noise = [], foreign = new Set();
async function person(opts = {}) {
  const ctx = await browser.newContext({ viewport: { width: 1360, height: 850 }, deviceScaleFactor: 2, locale: "en-IN", timezoneId: "Asia/Kolkata", colorScheme: "light", ...opts });
  const pg = await ctx.newPage();
  pg.on("console", (m) => { if (["error", "warning"].includes(m.type())) noise.push([current, m.text()]); });
  pg.on("pageerror", (e) => noise.push([current, "script error: " + e.message]));
  pg.on("request", (r) => { const u = new URL(r.url()); if (/^https?:$/.test(u.protocol) && !/^(localhost|127\.0\.0\.1)$/.test(u.hostname)) foreign.add(r.url()); });
  return pg;
}
let page = await person();
async function shot(name, caption, pg = page, opts = {}) {
  await pg.waitForTimeout(250);
  const f = name + ".png"; await pg.screenshot({ path: path.join(OUT, f), ...opts });
  if (current) (shotsOf[current] ||= []).push({ file: f, caption });
}
const go = async (h, sel, pg = page) => { await pg.goto(D.base + "/" + h); await pg.waitForSelector(sel); };
async function signIn(pg, u) { await pg.goto(D.base + "/"); await pg.waitForSelector("#u"); await pg.fill("#u", u); await pg.fill("#p", PW[u]); await pg.click("form button"); await pg.waitForSelector(".dash"); }
const outbox = () => { const d = path.join(D.dir, "data", "mail-outbox"); return fs.existsSync(d) ? fs.readdirSync(d).map((f) => decode(fs.readFileSync(path.join(d, f), "utf8"))) : []; };
const decode = (s) => s.replace(/=\r?\n/g, "").replace(/=([0-9A-F]{2})/g, (_, h) => String.fromCharCode(parseInt(h, 16)));
const to = (m) => (m.match(/^To: (.*)$/m) || [])[1] || "";

const D = await digent("main", 8191, { priv: true, sources: SOURCES, keys: { DIGENT_MCP_KEY: MCP, DIGENT_YOUTUBE_KEY: YT_KEY } });
const G = await digent("guard", 8192, { priv: false, sources: SOURCES });
const A = new Client(D.base), R = new Client(D.base), W = new Client(D.base);
let draft, linkTo;
const current_ = async () => (await A.ok("GET", "/digests")).find((d) => d.status !== "Superseded");

await test("AUTH-02", async () => {
  const n = new Client(D.base), out = [];
  for (const p of ["short", "password1234", "asha-likes-mango"]) { const r = await n.raw("POST", "/api/auth/setup", { username: "asha", name: "Asha", email: "", password: p }); must(r.s === 400, `${p} gave ${r.s}`); out.push(r.b.error); }
  return out.join("; ");
});
await test("AUTH-01", async () => {
  await page.goto(D.base + "/"); await page.waitForSelector("#n");
  await page.fill("#n", "Asha Menon"); await page.fill("#u", "asha"); await page.fill("#m", "asha@firm.test"); await page.fill("#p", PW.asha); await page.fill("#p2", PW.asha);
  await shot("setup", "First start: the admin is created");
  await page.click("form button"); await page.waitForSelector(".dash");
  await shot("dashboard-empty", "The empty dashboard names the first step");
  await A.login("asha", PW.asha);
  return "Admin created, dashboard shown";
});
await test("AUTH-03", async () => { const r = await new Client(D.base).raw("POST", "/api/auth/setup", { username: "eve", name: "Eve", email: "", password: "purple tractor nine lamps" }); must(r.s === 409 || r.s === 403, "gave " + r.s); must((await A.ok("GET", "/users")).length === 1, "a second user exists"); return `${r.s}: ${r.b.error}`; });
await test("USER-01", async () => {
  await go("#/users", "#add-user");
  for (const [n, u, r] of [["Ravi Rao", "ravi", "reviewer"], ["Meena Iyer", "meena", "worker"]]) {
    await page.click("#add-user"); await page.fill("dialog #n", n); await page.fill("dialog #un", u); await page.fill("dialog #em", u + "@firm.test"); await page.check(`dialog input[value=${r}]`); await page.fill("dialog #pw", TEMP);
    if (u === "ravi") await shot("user-add", "Adding the reviewer");
    await page.click("dialog .btn.primary"); await page.waitForSelector("dialog", { state: "detached" });
  }
  await page.waitForSelector("text=Meena Iyer"); await page.waitForTimeout(4600); await shot("users", "Users with their roles");
  return (await A.ok("GET", "/users")).map((u) => `${u.username}: ${u.role}`).join(", ");
});
const RP = await person(), WP = await person();
await test("USER-02", async () => {
  const c = new Client(D.base); await c.login("meena", TEMP);
  const early = await c.raw("GET", "/api/digests"); must(early.s === 403, "API was open: " + early.s);
  for (const [pg, u] of [[RP, "ravi"], [WP, "meena"]]) {
    await pg.goto(D.base + "/"); await pg.waitForSelector("#u"); await pg.fill("#u", u); await pg.fill("#p", TEMP); await pg.click("form button"); await pg.waitForSelector("#o");
    if (u === "meena") await shot("first-password", "The worker must choose an own password", pg);
    await pg.fill("#o", TEMP); await pg.fill("#p", PW[u]); await pg.fill("#p2", PW[u]); await pg.click("form button"); await pg.waitForSelector(".dash");
  }
  await R.login("ravi", PW.ravi); await W.login("meena", PW.meena);
  return `Before the change: ${early.s}, ${early.b.error}. Afterwards both work`;
});
await test("USER-03", async () => { const me = (await A.ok("GET", "/users")).find((u) => u.username === "asha"); const a = await A.raw("POST", "/api/users/" + me.id, { name: me.name, email: me.email, role: "worker", active: true }), b = await A.raw("POST", "/api/users/" + me.id, { name: me.name, email: me.email, role: "admin", active: false }); must(a.s >= 400 && b.s >= 400, `${a.s} ${b.s}`); return a.b.error; });
await test("USER-04", async () => {
  const u = await A.ok("POST", "/users", { username: "guest", name: "Guest", email: "", role: "worker", password: TEMP }); const g = new Client(D.base); await g.login("guest", TEMP); must((await g.raw("GET", "/api/auth/state")).b.user, "not signed in");
  await A.ok("POST", "/users/" + u.id, { name: "Guest", email: "", role: "worker", active: false }); const s = await g.raw("GET", "/api/status"); must(s.s === 401, "still " + s.s); return "Session answered 401 straight after";
});
await test("AUTH-04", async () => {
  await A.ok("POST", "/users", { username: "locked", name: "Lock Test", email: "", role: "worker", password: TEMP });
  const pg = await person(); await pg.goto(D.base + "/"); await pg.waitForSelector("#u"); await pg.fill("#u", "locked");
  for (let i = 0; i < 5; i++) { await pg.fill("#p", "wrong-password-" + i); await Promise.all([pg.waitForResponse("**/api/auth/login"), pg.click("form button")]); await pg.waitForSelector("form button:not([disabled])"); }
  await pg.fill("#p", TEMP); const [r] = await Promise.all([pg.waitForResponse("**/api/auth/login"), pg.click("form button")]); must(r.status() === 429, "gave " + r.status()); await pg.waitForSelector(".notice.bad"); await shot("locked", "Locked after five wrong passwords", pg); const why = (await r.json()).error; await pg.context().close(); return why;
});
await test("SRC-01", async () => {
  await go("#/sources", "#add"); await shot("sources", "The source list"); await page.click("#add"); await page.waitForSelector("dialog .pick"); await shot("source-kinds", "Three ways to add a source");
  await page.click("dialog [data-k=wizard]"); await page.fill("#wz-url", P + "/circulars"); await page.click("dialog .btn.primary"); await page.waitForSelector("#wz-s");
  await page.fill("#w1", "GST circulars (test)"); await page.fill("#w2", "GST"); await shot("wizard", "What Digent found on the page"); const seen = await page.locator("#wz-s tr").count(); must(seen === GST.length, seen + " rows");
  await page.click("dialog .btn.primary"); await page.waitForSelector("text=GST circulars (test)"); return `${seen} dated circulars found, menu links left out`;
});
await test("SRC-02", async () => {
  await page.click("#add"); await page.click("dialog [data-k=wizard]"); await page.fill("#wz-url", P + "/refuse"); await page.click("dialog .btn.primary"); await page.waitForSelector("dialog .notice"); await shot("wizard-refused", "A page that refuses automated readers"); const t = await page.locator("dialog .notice").innerText(); must(/refus/i.test(t), t); await page.click("dialog [data-x]"); return t.replace(/\s+/g, " ");
});
await test("SRC-03", async () => {
  await page.click('[data-edit="law"]'); await page.click("#f-test"); await page.waitForSelector("#f-out table"); await page.locator("#f-out").scrollIntoViewIfNeeded(); await shot("source-test", "Testing a source"); const n = await page.locator("#f-out tr").count(); await page.click("dialog [data-x]"); must(n === LAW.length, n + " rows"); const s = (await A.ok("GET", "/sources")).find((x) => x.id === "law"); must(!s.last_run_at, "it was stored"); return `${n} items shown, nothing stored`;
});
await test("SRC-04", async () => {
  const text = (await A.raw("GET", "/api/sources/export")).b; must(/GST circulars \(test\)/.test(text), "export lacks the new source"); await A.ok("DELETE", "/sources/app"); must(!(await A.ok("GET", "/sources")).some((s) => s.id === "app"), "not deleted"); const r = await A.ok("POST", "/sources/import", { text }); must((await A.ok("GET", "/sources")).some((s) => s.id === "app"), "not back"); return `${r.imported.length} sources imported, the deleted one is back`;
});
await test("RUN-01", async () => {
  await go("#/", "#run2, #run"); await page.click("#run"); await page.waitForSelector(".subject a", { timeout: 40000 }); draft = await current_(); must(draft.included === 2 + 2 + FEED.length, "included " + draft.included);
  await page.waitForTimeout(4700); await shot("dashboard", "The dashboard after a run"); await shot("dashboard-full", "The whole dashboard", page, { fullPage: true }); return `Draft with ${draft.included} items from three portals`;
});
await test("RUN-02", async () => {
  const c = Object.fromEntries((await A.ok("GET", "/digests/" + draft.id)).payload.coverage.map((x) => [x.source_id, x.status])); must(c.refuse === "blocked" && c.app === "js_only" && c.feed === "ok" && c.law === "ok", JSON.stringify(c)); await page.locator("table.cover").scrollIntoViewIfNeeded(); await shot("coverage", "Portal coverage with one refusal and one page that needs a browser"); return Object.entries(c).map(([k, v]) => `${k}: ${v}`).join(", ");
});
await test("RUN-04", async () => { const s = (await A.ok("GET", "/sources")).find((x) => x.id === "feed"); must(/may no longer be on the list/.test(s.last_error || ""), "no warning"); await go("#/sources", "table"); await shot("sources-warning", "The source list after the run, with the warning"); return s.last_error; });
await test("RUN-03", async () => { const r = await A.ok("POST", "/runs", { wait: true }); must(r.new_items === 0 && r.included_items === draft.included, JSON.stringify(r)); draft = await current_(); return `New items: ${r.new_items}. Draft still ${r.included_items}`; });
await test("DASH-01", async () => {
  const d = await A.ok("GET", "/dashboard"), sum = {}; Object.values(d.map.days).forEach((x) => Object.entries(x).forEach(([k, n]) => (sum[k] = (sum[k] || 0) + n))); const first = d.map.first, want = { GST: GST.filter(([, n]) => iso(n) >= first).length, SEBI: LAW.length, "RBI / FEMA": FEED.length };
  for (const k in want) must(sum[k] === want[k], `${k}: ${sum[k]} instead of ${want[k]}`); await go("#/", "table.heat"); await page.locator("table.heat").scrollIntoViewIfNeeded(); await page.locator("table.heat tbody td button").first().hover(); await shot("heatmap", "Notices by category and week, with the detail on pointing"); return Object.entries(sum).map(([k, n]) => `${k} ${n}`).join(", ") + ", as served";
});
await test("DRAFT-01", async () => {
  await WP.goto(D.base + "/#/digest/" + draft.id); await WP.waitForSelector("[data-item]"); await shot("draft", "The draft and what clients will get", WP); const before = (await W.ok("GET", "/digests/" + draft.id)).digest_sha256;
  await Promise.all([WP.waitForResponse(/items\/\d+$/), WP.locator("[data-item]").first().uncheck()]); await WP.waitForTimeout(600); const d = await W.ok("GET", "/digests/" + draft.id); must(d.digest_sha256 !== before && d.included === draft.included - 1, "unchanged"); const gone = d.payload.sections.flatMap((s) => s.items).find((i) => !i.included).title;
  const prev = await W.raw("GET", `/api/digests/${draft.id}/preview?audience=client`); must(!prev.b.includes(gone), "still in the preview"); return `${d.included} of ${d.total} included, version changed`;
});
await test("DRAFT-02", async () => {
  await WP.fill("#note", "Our office is closed on Friday."); await WP.click("#save-note"); await WP.waitForTimeout(500); await WP.click("[data-do=additem]"); await WP.fill("#ai-c", "Corporate Laws"); await WP.fill("#ai-t", "Companies (Accounts) Amendment Rules, 2026"); await WP.fill("#ai-d", iso(1)); await WP.fill("#ai-u", "https://egazette.gov.in/WriteReadData/2026/278961.pdf"); await WP.fill("#ai-r", "G.S.R. 1068(E)"); await shot("item-add", "Adding an item by hand", WP); await WP.click("dialog .btn.primary"); await WP.waitForSelector("dialog", { state: "detached" });
  const bad = await W.raw("POST", `/api/digests/${draft.id}/items`, { category: "GST", title: "Bad link item", url: "javascript:alert(1)", published: "", reference: "" }); must(bad.s === 400, "bad link gave " + bad.s); const p = (await W.raw("GET", `/api/digests/${draft.id}/preview?audience=client`)).b; must(p.includes("closed on Friday") && p.includes("Companies (Accounts)"), "missing in preview"); return "Both in the client preview. javascript: link: " + bad.b.error;
});
await test("CHECK-01", async () => {
  await WP.goto(D.base + "/#/checks"); await WP.waitForSelector("[data-src]"); await shot("checks", "Hand checks due", WP); const card = WP.locator('[data-src="mca-notifications"]');
  await card.locator("[data-paste]").evaluate((el, html) => { const d = new DataTransfer(); d.setData("text/html", html); d.setData("text/plain", "General Circular"); el.dispatchEvent(new ClipboardEvent("paste", { clipboardData: d, bubbles: true, cancelable: true })); }, COPIED);
  await card.locator("[data-save]").waitFor(); must((await card.locator("[data-i]").count()) === 2 && (await card.locator("[data-i]:checked").count()) === 1, "rows or ticks wrong"); await card.locator("[data-save]").scrollIntoViewIfNeeded(); await shot("check-paste", "The pasted MCA list; the circular of this period is ticked", WP);
  await card.locator("[data-save]").click(); await WP.waitForSelector("text=Hand check recorded"); const d = await W.ok("GET", "/digests/" + draft.id), it = d.payload.sections.flatMap((s) => s.items).find((i) => /Relaxation of additional fees/.test(i.title)), c = d.payload.coverage.find((x) => x.source_id === "mca-notifications"); must(it && /09\/2026/.test(it.reference || it.title) && c.status === "checked", "not in the draft"); return `"${it.title}" joined the draft. Coverage: ${c.error}`;
});
await test("CHECK-02", async () => { await WP.waitForTimeout(600); await WP.locator('[data-src="other-check"] [data-none]').click(); await WP.click("dialog .btn.primary"); await WP.waitForSelector("dialog", { state: "detached" }); await WP.waitForTimeout(500); const s = (await W.ok("GET", "/dashboard")).portals.filter((p) => p.due).length; must(s === 0, s + " still due"); await WP.evaluate(() => scrollTo(0, 0)); await shot("checks-done", "Both hand checks are recorded", WP); return "Recorded. No hand check is due any more"; });
await test("ROLE-01", async () => {
  const sha = (await W.ok("GET", "/digests/" + draft.id)).digest_sha256, t = [["POST", `/digests/${draft.id}/decision`, { decision: "approve", digest_sha256: sha, reviewer: "ravi@firm.test" }], ["GET", "/users"], ["GET", "/audit"], ["POST", "/settings/security", { second_person: false }], ["DELETE", "/sources/law"], ["POST", "/recipients", { role: "senior", text: "meena@firm.test" }], ["POST", "/mail/test", { to: "x@firm.test" }]];
  for (const [m, p, b] of t) { const r = await W.raw(m, "/api" + p, b); must(r.s === 403, `${m} ${p} gave ${r.s}`); } return t.length + " calls, all 403";
});
await test("ROLE-02", async () => {
  const t = [["POST", "/runs", {}], ["POST", `/digests/${draft.id}/note`, { note: "x" }], ["POST", `/digests/${draft.id}/items`, { category: "GST", title: "Some title", url: "https://a.gov.in/x" }], ["POST", `/digests/${draft.id}/submit`, {}], ["POST", "/intake/check", { source_id: "mca-notifications", listed: 0, items: [] }], ["POST", "/sources", {}], ["GET", "/users"]];
  for (const [m, p, b] of t) { const r = await R.raw(m, "/api" + p, b); must(r.s === 403, `${m} ${p} gave ${r.s}`); } return t.length + " calls, all 403";
});
await test("ROLE-03", async () => {
  const menu = async (pg) => { await pg.goto(D.base + "/#/"); await pg.waitForSelector(".dash"); return (await pg.locator("#nav a").allInnerTexts()).map((s) => s.trim()); }; const w = await menu(WP), r = await menu(RP); await shot("dashboard-worker", "The worker's dashboard", WP); await shot("dashboard-reviewer", "The reviewer's dashboard", RP);
  must(!w.includes("Audit log") && !w.includes("Users") && w.includes("Hand checks") && r.includes("Audit log") && !r.includes("Users") && !r.includes("Hand checks"), JSON.stringify({ w, r })); return `Worker: ${w.join(", ")}. Reviewer: ${r.join(", ")}`;
});
await test("REV-08", async () => { const r = await A.raw("POST", `/api/digests/${draft.id}/release`, {}); must(r.s === 409, "gave " + r.s); return r.b.error; });
await test("REV-01", async () => {
  await A.ok("POST", "/recipients", { role: "senior", text: "Ravi Rao <ravi@firm.test>\nLeela Das <leela@firm.test>" }); await A.ok("POST", "/recipients", { role: "client", text: "one@client.test\ntwo@client.test\npaused@client.test" }); const p = (await A.ok("GET", "/recipients")).find((x) => x.email === "paused@client.test"); await A.ok("POST", "/recipients/" + p.id, { active: false });
  await go("#/recipients", "#add-client"); await shot("recipients", "Senior reviewers and clients"); await WP.goto(D.base + "/#/digest/" + draft.id); await WP.waitForSelector("[data-do=submit]"); await WP.click("[data-do=submit]"); await WP.waitForSelector("text=The content is locked"); await shot("submitted", "Sent for review: the content is locked", WP);
  const mails = outbox(); linkTo = Object.fromEntries(mails.map((m) => [to(m).match(/[\w.]+@[\w.]+/)?.[0], (m.match(/http:\/\/localhost:\d+\/review\/[\w-]+/) || [])[0]])); must(linkTo["ravi@firm.test"] && linkTo["leela@firm.test"] && linkTo["ravi@firm.test"] !== linkTo["leela@firm.test"], JSON.stringify(Object.keys(linkTo))); const e = await W.raw("POST", `/api/digests/${draft.id}/note`, { note: "late change" }); must(e.s === 409, "edit gave " + e.s); return `Two emails with different links. A late edit: ${e.b.error}`;
});
await test("REV-02", async () => {
  const pg = await person({ viewport: { width: 1100, height: 900 } }); await pg.goto(linkTo["leela@firm.test"]); await pg.waitForSelector("form"); await shot("review", "The page behind the emailed link", pg); must((await R.ok("GET", "/digests/" + draft.id)).status === "PendingReview", "status changed"); await pg.context().close(); return "Digest shown, status unchanged";
});
await test("REV-03", async () => {
  const pg = await person({ viewport: { width: 1100, height: 900 } }); await pg.goto(linkTo["leela@firm.test"]); const sha = (await R.ok("GET", "/digests/" + draft.id)).digest_sha256; const post = (note) => fetch(linkTo["leela@firm.test"], { method: "POST", headers: { "Content-Type": "application/x-www-form-urlencoded" }, body: new URLSearchParams({ decision: "reject", digest_sha256: sha, note }) }); const no = await post(""); must(no.status === 400, "without reason: " + no.status);
  await pg.check("input[value=reject]"); await pg.fill("textarea", "Please leave out the test item."); await pg.click("form button"); await pg.waitForLoadState(); await shot("review-rejected", "After rejecting from the link", pg); await pg.context().close(); must((await R.ok("GET", "/digests/" + draft.id)).status === "Rejected", "not rejected");
  await WP.goto(D.base + "/#/digests"); await WP.waitForSelector("table"); await WP.goto(D.base + "/#/digest/" + draft.id); await WP.waitForSelector("[data-do=revise]"); await shot("rejected", "The office sees the reason", WP); await WP.click("[data-do=revise]"); await WP.waitForSelector("[data-do=submit]"); draft = await current_(); must(draft.revision === 2, "revision " + draft.revision); return "Refused without a reason (400). Rejected with one. Revision 2 opened";
});
await test("REV-04", async () => { const r = await fetch(linkTo["leela@firm.test"]); const t = await r.text(); must(r.status === 410 && !t.includes("<iframe"), "gave " + r.status); const p = await fetch(linkTo["leela@firm.test"] + "/preview"); must(p.status === 403, "preview gave " + p.status); const used = await person(); await used.goto(linkTo["leela@firm.test"]); await shot("review-used", "The same link opened again", used); await used.context().close(); const again = await fetch(linkTo["leela@firm.test"], { method: "POST", headers: { "Content-Type": "application/x-www-form-urlencoded" }, body: new URLSearchParams({ decision: "approve", digest_sha256: "0".repeat(64), note: "" }) }); must(again.status >= 400, "a second decision gave " + again.status); return `Page 410 without the digest, preview 403, second decision ${again.status}`; });
await test("REV-05", async () => { await A.ok("POST", `/digests/${draft.id}/submit`, {}); const d = await A.ok("GET", "/digests/" + draft.id), r = await A.raw("POST", `/api/digests/${draft.id}/decision`, { decision: "approve", digest_sha256: d.digest_sha256 }); must(r.s === 403, "gave " + r.s); await go("#/digest/" + draft.id, ".notice"); await shot("own-digest", "The sender is told that someone else has to approve"); must((await A.ok("GET", "/digests/" + draft.id)).status === "PendingReview", "status changed"); return r.b.error; });
await test("REV-06", async () => { const r = await R.raw("POST", `/api/digests/${draft.id}/decision`, { decision: "approve", digest_sha256: "0".repeat(64) }); must(r.s === 409, "gave " + r.s); must(!outbox().some((m) => /client\.test/.test(to(m))), "a client email exists"); return r.b.error; });
await test("REV-07", async () => {
  await RP.goto(D.base + "/#/digest/" + draft.id); await RP.waitForSelector("[data-do=approve]"); await RP.click("[data-do=approve]"); await RP.waitForSelector("dialog"); await shot("approve", "Approving in the app", RP); await RP.click("dialog .btn.primary"); await RP.waitForSelector("text=Released on"); await shot("sent", "Approved and released", RP);
  const c = outbox().filter((m) => /client\.test/.test(to(m))), who = c.map((m) => to(m).match(/\w+@client\.test/)[0]).sort(); must(who.join() === "one@client.test,two@client.test", who.join()); must(c.every((m) => m.includes("Relaxation of additional fees") && m.includes("closed on Friday")), "content differs"); await go("#/", ".dash"); await shot("dashboard-done", "The dashboard when the week is done"); return `Sent to ${who.join(" and ")}. The paused client got none`;
});
await test("PA-01", async () => {
  const k = KEYED(new Client(D.base)); const id = (await k.raw("POST", "/digests/compile", {})).b.id; must(id, "compile failed"); await k.raw("POST", `/digests/${id}/items`, { category: "GST", title: "Item for the automation test", url: "https://www.example.gov.in/a.pdf", published: iso(0), reference: "" }); await k.raw("POST", `/digests/${id}/submit`, {}); const sha = (await k.raw("GET", "/digests/" + id)).b.digest_sha256, body = (reviewer) => ({ decision: "approve", digest_sha256: sha, reviewer });
  const no = await k.raw("POST", `/digests/${id}/decision`, body("stranger@else.test")); must(no.s === 403, "unknown gave " + no.s); const yes = await k.raw("POST", `/digests/${id}/decision`, body("leela@firm.test")); must(yes.s === 200, "known gave " + yes.s + " " + yes.b.error); return `${no.b.error}. Listed senior: ${yes.b.status}`;
});
await test("PA-02", async () => { const k = KEYED(new Client(D.base)), t = [["GET", "/users"], ["GET", "/audit"], ["GET", "/recipients"], ["POST", "/recipients"], ["POST", "/settings/security"], ["POST", "/users"]]; for (const [m, p] of t) { const r = await k.raw(m, p, m === "POST" ? {} : undefined); must(r.s === 403, `${p} gave ${r.s}`); } const w = await new Client(D.base).raw("GET", "/api/digests", undefined, { "X-Api-Key": "wrong" }); must(w.s === 401, "wrong key gave " + w.s); return t.length + " calls, all 403. Wrong key: 401"; });
// ----- categories, filters, YouTube -------------------------------------------------
const first12 = () => { const d = new Date(iso(0) + "T00:00:00Z"); d.setUTCDate(d.getUTCDate() - ((d.getUTCDay() + 6) % 7) - 77); return d.toISOString().slice(0, 10); };
let draft2, moved, video;
const byCat = async (q = "") => (await A.ok("GET", "/notices?" + q)), chip = (n, pg = page) => pg.locator(`[data-chip="${n}"]`);
await test("LINK-01", async () => {
  await go("#/sources", "table"); const links = await page.locator("table.list tbody tr td:first-child > a").evaluateAll((l) => l.map((a) => a.href)); must(links.includes("https://www.sebi.gov.in/legal/circulars.html") && !links.some((u) => /\/api$|feed\.xml$/.test(u)), links.join());
  const own = fs.readFileSync(new URL("../../sources.toml", import.meta.url), "utf8"), g = await A.ok("POST", "/sources/test", { id: "x", name: "x", category: "GST", kind: "json", url: "https://a.gov.in/api/x", page_url: "javascript:alert(1)", json: { items: "", title: "{t}" } }).then(() => "accepted", (e) => e.message);
  must(/page_url = "https:\/\/taxinformation\.cbic\.gov\.in\/content-page\/explore-notification"/.test(own) && /url = "https:\/\/www\.incometaxindia\.gov\.in\/circulars"/.test(own), "shipped list"); must(/400/.test(g), "a script address as page: " + g); await shot("sources-links", "The source list, by category"); return `${links.length} links checked. A script address as page: refused`;
});
await test("CAT-01", async () => {
  await WP.goto(D.base + "/#/categories"); await WP.click("#cat-add"); await WP.fill("dialog #cn", "Labour Law"); await shot("category-add", "Adding a category", WP); await WP.click("dialog .btn.primary"); await WP.waitForSelector("text=Labour Law");
  await WP.click('[data-rename="Labour Law"]'); await WP.fill("dialog #cn", "Labour Laws"); await WP.click("dialog .btn.primary"); await WP.waitForSelector('[data-rename="Labour Laws"]'); const at = async () => (await W.ok("GET", "/categories")).findIndex((c) => c.name === "Labour Laws"), was = await at();
  await WP.click(`[data-shift="${was}"][data-by="-1"]`); await WP.waitForTimeout(500); must((await at()) === was - 1, "not moved"); const twice = await W.raw("POST", "/api/categories", { name: "labour laws" }); must(twice.s === 409, "twice gave " + twice.s); await WP.waitForTimeout(4600); await shot("categories", "The office's categories", WP); return `Place ${was + 1} to ${was}. The same name again: ${twice.b.error}`;
});
await test("CAT-02", async () => { const g = await A.raw("POST", "/api/categories/remove", { name: "GST" }), w = await W.raw("POST", "/api/categories/remove", { name: "Labour Laws" }), r = await R.raw("POST", "/api/categories", { name: "Another" }); must(g.s === 409 && w.s === 403 && r.s === 403, [g.s, w.s, r.s].join()); await A.ok("POST", "/categories/remove", { name: "Labour Laws" }); must(!(await A.ok("GET", "/categories")).some((c) => c.name === "Labour Laws"), "still there"); return g.b.error; });
await test("FIL-01", async () => {
  await go("#/", ".dash"); await chip("GST").click(); await page.waitForSelector('[data-chip="GST"][aria-pressed="true"]'); must((await page.evaluate(() => document.activeElement.dataset.chip)) === "GST", "focus lost"); await shot("filter-area", "The dashboard for GST: one cell a day", page, { fullPage: true });
  const n = (await page.locator("table.heat tbody td button").allInnerTexts()).reduce((a, b) => a + +b, 0), want = GST.filter(([, x]) => iso(x) >= first12()).length + 1; /* and the item PA-01 added */ must((await page.locator("table.heat tbody tr").count()) === 7 && n === want, `${n} instead of ${want}`); const cov = await page.locator("table.cover tbody tr").count(), src = (await A.ok("GET", "/sources")).filter((s) => s.category === "GST").length; must(cov === src, cov + " sources");
  await chip("").click(); await page.waitForSelector("[data-by=day]"); await page.click("[data-by=day]"); await page.waitForSelector('[data-by=day][aria-pressed="true"]'); must((await page.locator("table.heat tbody tr").count()) === 7, "no days"); await shot("filter-days", "All areas, day by day"); await page.click("[data-by=category]"); return `${n} GST circulars on the map, ${cov} source(s) in the coverage`;
});
await test("FIL-02", async () => {
  await chip("GST").click(); await page.waitForSelector('[data-chip="GST"][aria-pressed="true"]'); const b = page.locator("table.heat tbody td button").first(), key = await b.getAttribute("data-cell"), n = +(await b.innerText()); await b.click(); await page.waitForSelector("#picked"); must((await page.locator("#picked .feed li").count()) === n, "list differs"); await shot("filter-cell", "Clicking a day lists its notices");
  await page.click("#picked a.small"); await page.waitForSelector("#nf"); const day = key.split("|")[1]; must((await page.inputValue("#n1")) === day && (await page.inputValue("#n2")) === day && (await page.locator("table.list tbody tr").count()) === n, "Notices differs");
  await go("#/", "table.heat"); await page.locator(`[data-cell="${key}"]`).focus(); if (await page.locator("#picked").count()) { await page.keyboard.press("Enter"); await page.waitForSelector("#picked", { state: "detached" }); } await page.keyboard.press("Enter"); await page.waitForSelector("#picked"); await page.click("#unpick"); await page.waitForSelector("#picked", { state: "detached" }); await chip("").click(); return `${n} notice(s) of ${day}, by mouse and by keyboard`;
});
await test("YT-01", async () => {
  await go("#/sources", "#add"); await page.click("#add"); await page.click("dialog [data-k=youtube]"); await page.fill("dialog #yt", "economy explained"); await page.click("dialog .btn.primary"); await page.waitForSelector("dialog [name=pick]"); await page.fill("dialog #yc", "Economics"); await shot("youtube-add", "Choosing the channel and its category"); await page.click("dialog .btn.primary"); await page.waitForSelector("text=Economy Explained (test) (YouTube)");
  const s = (await A.ok("GET", "/sources")).find((x) => x.kind === "youtube"); must(s.category === "Economics" && /youtube\.com\/channel\/UC/.test(s.url), JSON.stringify(s)); must((await A.ok("POST", "/sources/channels", { q: "@EconomyExplained" })).length === 1, "handle"); await A.ok("POST", "/runs", { wait: true }); draft2 = await current_(); const d = await A.ok("GET", "/digests/" + draft2.id), sec = d.payload.sections.find((x) => x.category === "Economics"); must(sec?.items.length === VIDEOS.filter(([, n]) => n < 7).length, "videos in the draft: " + sec?.items.length); return `${sec.items.length} new videos in the section Economics; the month-old one stayed out`;
});
await test("FIL-03", async () => {
  await go("#/notices", "#nf"); await shot("notices", "Everything on record"); const all = await byCat(); for (const [c, n] of Object.entries(all.by_category)) must((await byCat("category=" + encodeURIComponent(c))).total === n, c); must(Object.values(all.by_category).reduce((a, b) => a + b, 0) === all.total, "sum");
  await chip("SEBI").click(); await page.waitForSelector('[data-chip="SEBI"][aria-pressed="true"]'); await page.fill("#nq", "insider"); await page.click("#nf .btn"); await page.waitForFunction(() => location.hash.includes("q=insider")); await page.waitForFunction(() => document.querySelectorAll("table.list tbody tr").length === 1); await shot("notices-filter", "Category and words together"); const bad = await A.raw("GET", "/api/notices?from=yesterday"); must(bad.s === 400, "bad date gave " + bad.s);
  must((await byCat("source=feed&from=" + iso(2) + "&to=" + iso(1))).total === 2, "source and dates"); return Object.entries(all.by_category).map(([k, n]) => `${k} ${n}`).join(", ") + `. A wrong date: ${bad.b.error}`;
});
await test("FIL-04", async () => {
  const it = (await A.ok("GET", "/digests/" + draft2.id)).payload.sections.find((s) => s.category === "Economics").items.find((i) => /trade/.test(i.title)); await go("#/notices?category=Economics", "[data-move]"); await page.selectOption(`[data-move="${it.item_id}"]`, "Geopolitics"); await page.waitForSelector("text=Moved to Geopolitics"); const secs = async (id) => (await A.ok("GET", "/digests/" + id)).payload.sections.find((s) => s.items.some((i) => i.item_id === it.item_id)).category; must((await secs(draft2.id)) === "Geopolitics", "draft did not follow");
  await go("#/digest/" + draft2.id, "[data-chip]"); await chip("Geopolitics").click(); await page.waitForTimeout(300); must((await page.locator(".items li").count()) === 1, "digest filter"); await shot("digest-filter", "The digest, filtered to one section"); await chip("").click(); const none = await A.raw("POST", `/api/notices/${it.item_id}/category`, { name: "No such" }); must(none.s === 400, "unknown gave " + none.s); moved = { it, secs }; return "The draft followed at once. An unknown category: " + none.b.error;
});
await test("YT-02", async () => {
  const v = (await A.ok("GET", "/digests/" + draft2.id)).payload.sections.find((s) => s.category === "Economics").items[0]; await WP.goto(D.base + "/#/digest/" + draft2.id); await WP.click(`[data-text="${v.item_id}"]`); await WP.fill("dialog #tx", TRANSCRIPT); await shot("transcript", "Pasting a transcript", WP); await WP.click("dialog .btn.primary"); await WP.waitForSelector("dialog", { state: "detached" });
  await go("#/notices?q=liquidity+conditions", ".excerpt"); await shot("transcript-search", "Found by words spoken in the video"); const t = await page.locator(".excerpt").innerText(); must((await page.locator("table.list tbody tr").count()) === 1 && /liquidity conditions/.test(t), t); const other = (await byCat("category=GST")).items[0].id, no = await W.raw("POST", `/api/notices/${other}/transcript`, { text: "words" }), rv = await R.raw("POST", `/api/notices/${v.item_id}/transcript`, { text: "" }); must(no.s === 400 && rv.s === 403, `${no.s} ${rv.s}`); video = v; return `${t}. ${no.b.error}`;
});
await test("YT-03", async () => {
  await WP.goto(D.base + "/#/digest/" + draft2.id); await WP.click(`[data-text="${video.item_id}"]`); await WP.waitForSelector("#tx-q"); await WP.locator("#tx").evaluate((x) => { const a = x.value.indexOf("The committee"), b = x.value.indexOf("present level.") + 14; x.focus(); x.setSelectionRange(a, b); }); await WP.click("#tx-q"); await WP.waitForSelector("blockquote"); await WP.waitForTimeout(4600); await WP.locator("blockquote").scrollIntoViewIfNeeded(); await shot("quote", "The quotation in the draft and in the email", WP);
  const said = "The committee has kept the policy repo rate unchanged at its present level.", mail = async () => (await W.raw("GET", `/api/digests/${draft2.id}/preview?audience=client`)).b; must((await mail()).includes(said), "not in the email"); const no = await W.raw("POST", `/api/digests/${draft2.id}/items/${video.item_id}`, { quote: "The committee has cut the policy repo rate by fifty basis points." }); must(no.s === 400 && !(await mail()).includes("fifty basis"), "gave " + no.s); return `Quoted: "${said}" Invented words: ${no.b.error}`;
});
await test("YT-04", async () => { const g = new Client(G.base); await g.raw("POST", "/api/auth/setup", { username: "asha", name: "Asha", email: "", password: PW.asha }); await g.login("asha", PW.asha); const r = await g.raw("POST", "/api/sources/channels", { q: "economy" }); must(r.s === 400 && /DIGENT_YOUTUBE_KEY/.test(r.b.error), JSON.stringify(r.b)); return r.b.error; });

// ----- AI assistants --------------------------------------------------------------------
const NOW = "2026-07-28", META = { "io.modelcontextprotocol/protocolVersion": NOW, "io.modelcontextprotocol/clientInfo": { name: "digent-tests", version: "1" }, "io.modelcontextprotocol/clientCapabilities": {} };
const mcp = async (method, params = {}, { key = MCP, base = D.base, headers = {}, old } = {}) => { const r = await fetch(base + "/mcp", { method: "POST", headers: { "Content-Type": "application/json", Accept: "application/json, text/event-stream", ...(key && { Authorization: "Bearer " + key }), ...(!old && { "MCP-Protocol-Version": NOW, "Mcp-Method": method, ...(params.name && { "Mcp-Name": params.name }) }), ...headers }, body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params: old ? params : { ...params, _meta: META } }) }); return { s: r.status, b: await r.json().catch(() => null) }; };
const tool = async (name, args = {}, o) => (await mcp("tools/call", { name, arguments: args }, o)).b;
await test("MCP-01", async () => {
  const disc = await mcp("server/discover"), init = await mcp("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "t", version: "1" } }, { old: true }); must(disc.b.result.supportedVersions.includes(NOW) && init.b.result.protocolVersion === "2025-06-18", JSON.stringify([disc, init]).slice(0, 300)); const list = (await mcp("tools/list")).b.result.tools.map((t) => t.name), old = (await mcp("tools/list", {}, { old: true })).b.result.tools.map((t) => t.name); must(list.join() === old.join(), "lists differ");
  const s = (await tool("search_notices", { category: "GST", limit: 50 })).result.structuredContent; must(s.total === (await byCat("category=GST")).total && s.items.every((i) => i.url), "search differs"); const d = (await tool("get_digest", { which: "current" })).result.structuredContent; must(d.status === "Draft" && d.approved === false && !JSON.stringify(d).includes("client.test"), JSON.stringify(d).slice(0, 200)); const none = (await tool("search_notices", { category: "Nope" })).result; must(none.isError && /choose from/.test(none.content[0].text), "no advice"); const tr = (await tool("get_transcript", { notice_id: video.item_id })).result.structuredContent.text; must(tr.includes("repo rate"), "transcript"); return `Tools: ${list.join(", ")}`;
});
await test("MCP-02", async () => {
  const tools = (await mcp("tools/list")).b.result.tools; must(tools.every((t) => t.annotations.readOnlyHint === true) && !tools.some((t) => /approve|send|release|submit|start/.test(t.name)), "a tool can change something"); for (const n of ["approve_digest", "release", "submit", "start_reading"]) { const r = await tool(n); must(r.error?.code === -32602, n + " answered " + JSON.stringify(r).slice(0, 100)); }
  const app = [["GET", "/digests"], ["POST", `/digests/${draft2.id}/submit`]], out = []; for (const h of [{ Authorization: "Bearer " + MCP }, { "X-Api-Key": MCP }]) for (const [m, p] of app) { const r = await new Client(D.base).raw(m, "/api" + p, m === "POST" ? {} : undefined, h); must([401, 403].includes(r.s), `${p} gave ${r.s}`); out.push(r.s); } const swap = await mcp("tools/list", {}, { key: KEY }); must(swap.s === 401, "automation key gave " + swap.s); must((await A.ok("GET", "/digests/" + draft2.id)).status === "Draft", "changed"); return `${tools.length} tools, all read-only. MCP key on the app: ${[...new Set(out)].join("/")}. Automation key on MCP: ${swap.s}`;
});
await test("MCP-03", async () => { const off = await mcp("tools/list", {}, { base: G.base }), wrong = await mcp("tools/list", {}, { key: "dummy-wrong-key-000000" }), none = await mcp("tools/list", {}, { key: "" }), site = await mcp("tools/list", {}, { headers: { Origin: "https://evil.example" } }), head = await mcp("tools/list", {}, { headers: { "Mcp-Method": "tools/call" } }), get = await fetch(D.base + "/mcp"); must([off.s, wrong.s, none.s, site.s, head.s, get.status].join() === "403,401,401,403,400,405", [off.s, wrong.s, none.s, site.s, head.s, get.status].join()); return `Off: ${off.b.error.message}. Wrong key 401, no key 401, other site 403, header that contradicts the message 400, GET 405`; });
await test("MCP-04", async () => {
  const talk = (url, lines) => new Promise((ok, no) => { const p = spawn(BIN, ["-c", path.join(D.dir, "digent.toml"), "mcp", ...(url ? ["--url", url] : [])], { cwd: D.dir, env: { ...process.env, DIGENT_MCP_KEY: MCP, NO_PROXY: "127.0.0.1,localhost" } }); let out = "", err = ""; p.stdout.on("data", (d) => (out += d)); p.stderr.on("data", (d) => (err += d)); p.on("error", no); p.on("exit", (code) => ok({ code, err, out: out.split("\n").filter(Boolean).map((l) => JSON.parse(l)) })); p.stdin.end(lines.map((l) => (typeof l === "string" ? l : JSON.stringify(l))).join("\n") + "\n"); });
  const a = await talk("", [{ jsonrpc: "2.0", id: 1, method: "initialize", params: { protocolVersion: "2025-11-25", capabilities: {}, clientInfo: { name: "t", version: "1" } } }, { jsonrpc: "2.0", method: "notifications/initialized" }, { jsonrpc: "2.0", id: 2, method: "tools/call", params: { name: "list_categories", arguments: {} } }, { jsonrpc: "2.0", id: 3, method: "server/discover", params: { _meta: META } }, "not json"]);
  must(a.code === 0 && a.out.length === 4 && a.out[1].result.structuredContent.categories.some((c) => c.name === "Economics") && a.out[2].result.supportedVersions && a.out[3].error.code === -32700, JSON.stringify(a).slice(0, 400)); const b = await talk("http://127.0.0.1:8199", [{ jsonrpc: "2.0", id: 7, method: "tools/list" }]); must(b.out[0].id === 7 && /not answering/.test(b.out[0].error.message), JSON.stringify(b)); const c = await talk("http://digent.example", []); must(c.code !== 0 && /https/.test(c.err), "plain http to another PC was accepted"); return `Four answers to five lines. Stopped: ${b.out[0].error.message}`;
});
await (async () => { // the second half of FIL-04: nothing moves under a senior's eyes
  const r = results.find((x) => x.id === "FIL-04"); if (r.status !== "Pass") return; await A.ok("POST", `/digests/${draft2.id}/submit`, {}); const sha = (await A.ok("GET", "/digests/" + draft2.id)).digest_sha256; await A.ok("POST", `/notices/${moved.it.item_id}/category`, { name: "Economics" }); const now = (await A.ok("GET", "/digests/" + draft2.id)).digest_sha256, sec = await moved.secs(draft2.id);
  if (now !== sha || sec !== "Geopolitics") { r.status = "Fail"; r.observed = "a digest in review changed"; console.log("FAIL FIL-04 " + r.observed); } else r.observed += ". In review: fingerprint and section unchanged";
})();
await test("ASK-01", async () => { await page.fill("#ask-input", "GST circulars last 2 weeks"); await page.press("#ask-input", "Enter"); await page.waitForSelector("table.list"); await shot("ask", "A search with a period in plain words"); const n = await page.locator("table.list tbody tr").count(); must(n >= 2, n + " rows"); return n + " notices found"; });
await test("ASK-02", async () => { await page.fill("#ask-input", "how is MCA read"); await page.press("#ask-input", "Enter"); await page.waitForSelector(".explain h2"); await shot("ask-explain", "A working question answered from the notes"); const t = await page.locator(".explain h2").innerText(); must(/MCA/.test(t), t); return t; });
await test("SET-01", async () => { await go("#/settings", "#tt"); await page.fill("#tt", "asha@firm.test"); const n = outbox().length; await page.click("#tm"); await page.waitForSelector("#toasts .notice"); must(outbox().length === n + 1, "no email written"); await page.waitForTimeout(4700); await shot("settings", "Settings", page, { fullPage: true }); return "One .eml file written"; });
await test("SET-02", async () => { await page.selectOption("#font", "roboto"); await page.click("#theme"); await go("#/", ".dash"); await page.reload(); await page.waitForSelector(".dash"); const s = await page.evaluate(() => [document.documentElement.dataset.theme, getComputedStyle(document.body).fontFamily, document.fonts.check("14px Roboto")]); must(s[0] === "dark" && /^"?Roboto/.test(s[1]) && s[2], s.join()); await shot("dark", "Dark theme with Roboto", page, { fullPage: true }); await go("#/settings", "#font"); await page.selectOption("#font", ""); await page.click("#theme"); return "Dark and Roboto kept after a reload"; });
await test("HELP-01", async () => {
  await go("#/help", ".help article"); const topics = await page.locator(".help nav a").count(); let pics = 0; for (let i = 0; i < topics; i++) { await page.locator(".help nav a").nth(i).click(); await page.waitForTimeout(150); const imgs = page.locator(".help article img"); for (let k = 0; k < (await imgs.count()); k++) { await imgs.nth(k).scrollIntoViewIfNeeded(); await imgs.nth(k).evaluate((im) => im.complete || new Promise((ok) => (im.onload = im.onerror = ok))); must(await imgs.nth(k).evaluate((im) => im.naturalWidth > 0), "missing: " + (await imgs.nth(k).getAttribute("src"))); pics++; } }
  await go("#/help/checks", ".help article"); await page.waitForTimeout(300); await shot("help", "A help page inside the app"); must(pics >= 8, pics + " pictures"); return `${topics} topics, ${pics} pictures`;
});
await test("UI-01", async () => { const pg = await person({ viewport: { width: 390, height: 800 } }); await signIn(pg, "asha"); const over = await pg.evaluate(() => document.documentElement.scrollWidth - innerWidth); await shot("phone", "The dashboard on a phone", pg); await pg.click("#nav-toggle"); await pg.waitForSelector(".side.open"); await shot("phone-menu", "The menu on a phone", pg); await pg.context().close(); must(over <= 0, over + " px too wide"); return "No sideways scrolling"; });
await test("AUD-01", async () => { await go("#/audit", "table"); await shot("audit", "The audit log with its own check"); const v = await A.ok("GET", "/audit/verify"), a = await A.ok("GET", "/audit"), need = ["user.created", "digest.submitted", "digest.rejected", "digest.approved", "digest.sent", "source.checked_by_hand", "access.refused", "user.locked"].filter((x) => !a.some((y) => y.action === x)); must(v.intact && !need.length, JSON.stringify(v) + " missing " + need); return `${v.checked} entries, unbroken`; });
await test("SEC-01", async () => { const n = new Client(D.base), t = ["/status", "/dashboard", "/digests", "/digests/" + draft.id, `/digests/${draft.id}/preview`, "/sources", "/sources/export", "/recipients", "/users", "/audit", "/runs", "/ask/knowledge", "/notices", "/categories"]; for (const p of t) { const r = await n.raw("GET", "/api" + p); must(r.s === 401, `${p} gave ${r.s}`); } return t.length + " addresses, all 401"; });
await test("SEC-02", async () => { const c = new Client(D.base); await c.login("asha", PW.asha); const b = { q: "x" }, good = c.csrf, out = []; for (const [n, tok, h] of [["no token", "", {}], ["wrong token", "f".repeat(64), {}], ["foreign origin", good, { Origin: "https://evil.example" }], ["cross-site", good, { "Sec-Fetch-Site": "cross-site" }]]) { c.csrf = tok; const r = await c.raw("POST", "/api/ask", b, h); must(r.s === 403, `${n} gave ${r.s}`); out.push(n); } c.csrf = good; must((await c.raw("POST", "/api/ask", b, { Origin: D.base })).s === 200, "own page refused"); return out.join(", ") + ": 403. Own page: 200"; });
await test("SEC-03", async () => { const c = new Client(D.base); await c.login("asha", PW.asha); const ck = c.setCookie, h = (await c.raw("GET", "/")).h, a = (await c.raw("GET", "/api/status")).h; must(/HttpOnly/.test(ck) && /SameSite=Strict/.test(ck), ck); const csp = h.get("content-security-policy"); must(/script-src 'self';/.test(csp) && !/unsafe/.test(csp) && /frame-ancestors 'none'/.test(csp) && h.get("x-content-type-options") === "nosniff" && a.get("cache-control") === "no-store", csp); return "HttpOnly, SameSite=Strict; script-src 'self' without unsafe-inline; frame-ancestors 'none'; no-store on /api"; });
await test("SEC-04", async () => { const s = await new Promise((ok, no) => http.get({ host: "127.0.0.1", port: D.port, path: "/api/auth/state", headers: { Host: "evil.example:" + D.port } }, (r) => { r.resume(); ok(r.statusCode); }).on("error", no)); must(s === 421, "gave " + s); return "421"; });
await test("SEC-05", async () => {
  const g = new Client(G.base); await g.raw("POST", "/api/auth/setup", { username: "asha", name: "Asha", email: "", password: PW.asha }); await g.login("asha", PW.asha); let last; for (const u of [P + "/feed.xml", "http://169.254.169.254/latest/meta-data/", "http://10.0.0.1/", "http://192.168.1.1/admin", "http://[::1]:8191/", "file:///etc/passwd"]) { const r = await g.raw("POST", "/api/sources/detect", { url: u }); must(r.s === 400 || !(r.b.suggestions || []).length, u + " was read"); last = r.b.error || r.b.advice; must(!/ok/.test(String(r.b.status)), u); }
  const run = await g.raw("POST", "/api/runs", { wait: true }); const s = (await g.ok("GET", "/sources")).find((x) => x.id === "feed"); must(s.last_status !== "ok", "a run read it"); return `Six addresses refused. In a run: ${s.last_error}`;
});
await test("SEC-06", async () => { const p = (await A.raw("GET", `/api/digests/${draft.id}/preview?audience=client`)).b; must(!/<script>window\.hacked/.test(p) && !/<img src=x/.test(p), "raw markup in the email"); await go("#/digest/" + draft.id, ".items"); await page.waitForTimeout(400); must(!(await page.evaluate(() => window.hacked)), "script ran"); const li = page.locator(".items li", { hasText: "Master Circular on surveillance" }); await li.scrollIntoViewIfNeeded(); await shot("script-title", "Script in a portal title is shown as plain text"); return (await li.locator("a").innerText()).slice(0, 90); });
await test("SEC-07", async () => { const c = new Client(D.base); await c.login("meena", PW.meena); const old = c.cookie; await c.raw("POST", "/api/auth/logout", {}); c.cookie = old; const r = await c.raw("GET", "/api/status"); must(r.s === 401, "gave " + r.s); return "Old cookie: 401"; });
await test("SEC-08", async () => { const big = await A.raw("POST", "/api/ask", { q: "x".repeat(7 * 1024 * 1024) }).catch(() => ({ s: 413 })), bad = await A.raw("POST", "/api/ask", "{oops"), dots = await A.raw("GET", "/help/..%2f..%2fdigent.toml"); must([big.s, bad.s, dots.s].every((s) => s >= 400 && s < 500), [big.s, bad.s, dots.s].join()); must((await fetch(D.base + "/healthz")).ok, "stopped"); return `Too large ${big.s}, broken JSON ${bad.s}, dotted path ${dots.s}`; });
await test("SEC-09", async () => { const words = [KEY, MCP, YT_KEY, TEMP, ...Object.values(PW)], hits = []; const walk = (d) => fs.readdirSync(d, { withFileTypes: true }).forEach((e) => { const f = path.join(d, e.name); if (e.isDirectory()) walk(f); else { if (f.endsWith("-shm")) return; const b = fs.readFileSync(f); words.forEach((w) => b.includes(w) && hits.push(e.name)); } }); walk(D.dir); must(!hits.length, "found in " + hits); return "No password and no key in any file, log included"; });
await test("AUD-02", async () => {
  await D.stop(); await G.stop(); const { DatabaseSync } = require("node:sqlite"), copy = path.join(root, "tampered"); fs.cpSync(D.dir, copy, { recursive: true }); const db = new DatabaseSync(path.join(copy, "data", "digent.db")); let refused = false; const id = db.prepare("SELECT id FROM audit_log WHERE action = 'digest.approved' ORDER BY id LIMIT 1").get().id; try { db.exec(`UPDATE audit_log SET actor = 'someone' WHERE id = ${id}`); } catch { refused = true; } must(refused, "the database allowed the change");
  for (const t of db.prepare("SELECT name FROM sqlite_master WHERE type='trigger' AND tbl_name='audit_log'").all()) db.exec(`DROP TRIGGER ${t.name}`); db.exec(`UPDATE audit_log SET actor = 'someone' WHERE id = ${id}`); db.close(); const T = await digent("tampered-run", 8193, { priv: true, from: copy }); const c = new Client(T.base); await c.login("asha", PW.asha); const v = await c.ok("GET", "/audit/verify"); page = await person(); await page.goto(T.base + "/"); await page.waitForSelector("#u"); await page.fill("#u", "asha"); await page.fill("#p", PW.asha); await page.click("form button"); await page.waitForSelector(".dash"); await page.goto(T.base + "/#/audit"); await page.waitForSelector(".notice.bad"); await shot("audit-broken", "Digent names the altered entry"); await T.stop(); must(!v.intact && v.first_broken_id === id, JSON.stringify(v)); return `The database refused. After removing the triggers by force, entry ${id} was named`;
});
await test("UI-02", async () => { const real = noise.filter(([, t]) => !/status of (4\d\d)/.test(t)); must(!real.length, JSON.stringify(real.slice(0, 3))); must(!foreign.size, [...foreign].slice(0, 3).join()); return "Only Digent was contacted. No script error, no policy violation"; });

await browser.close(); srv.close();
const missing = CASES.filter((c) => !results.some((r) => r.id === c[0])).map((c) => c[0]);
results.sort((a, b) => CASES.findIndex((c) => c[0] === a.id) - CASES.findIndex((c) => c[0] === b.id));
fs.writeFileSync(path.join(OUT, "results.json"), JSON.stringify({ at: new Date().toISOString(), platform: `${os.type()} ${os.release()} ${os.arch()}`, version: spawnSync(BIN, ["--version"]).stdout.toString().trim(), missing, results }, null, 1));
fs.rmSync(root, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 });
const failed = results.filter((r) => r.status !== "Pass").length;
console.log(`\n${results.length - failed} passed, ${failed} failed${missing.length ? ", not run: " + missing : ""}`);
process.exit(failed || missing.length ? 1 : 0);
