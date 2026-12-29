// Reads every real portal once through Digent and takes the pictures for the report and the help pages.
//   node tests/e2e/live.mjs <digent program> <output folder>
import { spawn } from "node:child_process";
import { createRequire } from "node:module";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
const require = createRequire(import.meta.url);
const pw = require(path.join(process.env.NODE_PATH, "playwright"));
const [BIN, OUT] = process.argv.slice(2).map((p) => path.resolve(p));
fs.rmSync(OUT, { recursive: true, force: true }); fs.mkdirSync(OUT, { recursive: true });
const dir = fs.mkdtempSync(path.join(os.tmpdir(), "digent-live-")), base = "http://localhost:8195", PW = "mango ledger river kite";
fs.writeFileSync(path.join(dir, "digent.toml"), fs.readFileSync("digent.example.toml", "utf8").replaceAll("8080", "8195").replace("open_browser = true", "open_browser = false").replace("Your Firm Name", "Menon and Rao"));
const app = spawn(BIN, ["-c", path.join(dir, "digent.toml"), "serve"], { cwd: dir, env: { ...process.env, DIGENT_NO_BROWSER: "1" }, stdio: ["ignore", fs.openSync(path.join(OUT, "log.txt"), "w"), "ignore"] });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
for (let i = 0; i < 60; i++) { try { if ((await fetch(base + "/healthz")).ok) break; } catch { await sleep(150); } }
let cookie = "", csrf = "";
const call = async (m, p, b) => { const r = await fetch(base + "/api" + p, { method: m, headers: { "Content-Type": "application/json", Cookie: cookie, "X-CSRF-Token": csrf }, body: b && JSON.stringify(b) }); const c = r.headers.get("set-cookie"); if (c) cookie = c.split(";")[0]; const t = await r.text(); try { return JSON.parse(t); } catch { return t; } };
await call("POST", "/auth/setup", { username: "asha", name: "Asha Menon", email: "asha@firm.test", password: PW }); csrf = (await call("GET", "/auth/state")).csrf;
for (const [u, n, r] of [["ravi", "Ravi Rao", "reviewer"], ["meena", "Meena Iyer", "worker"]]) await call("POST", "/users", { username: u, name: n, email: u + "@firm.test", role: r, password: "temporary-pass-2026" });
await call("POST", "/settings/security", { second_person: false });
await call("POST", "/recipients", { role: "senior", text: "Ravi Rao <ravi@firm.test>" }); await call("POST", "/recipients", { role: "client", text: "accounts@client-one.test\nfinance@client-two.test" });
const t0 = Date.now(), run = await call("POST", "/runs", { wait: true }); run.seconds = (Date.now() - t0) / 1000; console.log("run", JSON.stringify(run));
const browser = await pw.chromium.launch(), ctx = await browser.newContext({ viewport: { width: 1360, height: 850 }, deviceScaleFactor: 2, locale: "en-IN", timezoneId: "Asia/Kolkata", colorScheme: "light" });
const open = async (h, sel) => { const p = await ctx.newPage(); await p.goto(base + "/" + h); await p.waitForSelector(sel, { timeout: 15000 }); await p.waitForTimeout(500); return p; };
let p = await ctx.newPage(); await p.goto(base); await p.fill("#u", "asha"); await p.fill("#p", PW); await p.click("form button"); await p.waitForSelector(".dash");
const snap = (pg, n, o = {}) => pg.screenshot({ path: path.join(OUT, n + ".png"), ...o });
const srcs = (await call("GET", "/sources")).filter((s) => s.enabled || s.kind !== "manual"), id = run.digest_id, results = [];
const pages = [["dashboard", "#/", ".dash"], ["users", "#/users", "table"], ["draft", "#/digest/" + id, "[data-item]"], ["checks", "#/checks", "[data-src]"], ["ask", "#/ask?q=Companies%20Rules%20december", "table.list"], ["audit", "#/audit", "table"]];
const jobs = pages.map(([n, h, s]) => async () => { const g = await open(h, s); await snap(g, "help-" + n); await g.close(); });
jobs.push(async () => { const g = await open("#/", ".dash"); await snap(g, "dashboard-live", { fullPage: true }); await g.close(); });
jobs.push(async () => { const g = await open("#/sources", "#add"); await g.click("#add"); await g.click("dialog [data-k=wizard]"); const url = "https://www.sebi.gov.in/sebirss.xml"; await g.fill("#wz-url", url); await g.click("dialog .btn.primary"); await g.waitForSelector("#wz-s, dialog .notice", { timeout: 60000 }); await g.fill("#w1", "SEBI: all updates"); await g.waitForTimeout(300); await snap(g, "help-wizard"); await g.close(); });
// One picture for each portal: Digent reading it, live.
for (const s of srcs) if (s.kind !== "assisted") jobs.push(async () => { const g = await open("#/sources", "#add"); await g.click(`[data-edit="${s.id}"]`); await g.click("#f-test"); await g.waitForSelector("#f-out h3, #f-out .notice", { timeout: 100000 }); await g.evaluate(() => { document.querySelector("#f-out").scrollIntoView({ block: "center" }); }); await g.waitForTimeout(300); await snap(g, "portal-" + s.id); const head = (await g.locator("#f-out h3").innerText().catch(() => "")) || (await g.locator("#f-out").innerText()); const first = await g.locator("#f-out table tr").first().innerText().catch(() => ""); results.push({ id: s.id, name: s.name, url: s.url, enabled: s.enabled, kind: s.kind, result: head.trim(), newest: first.replace(/\s+/g, " ").slice(0, 220) }); await g.close(); });
const errs = []; await Promise.all(Array.from({ length: 5 }, async () => { while (jobs.length) { const j = jobs.shift(); try { await j(); } catch (e) { errs.push(e.message.split("\n")[0]); } } }));
await call("POST", `/digests/${id}/submit`, {}); const box = path.join(dir, "data", "mail-outbox"), mail = fs.readdirSync(box).map((f) => fs.readFileSync(path.join(box, f), "utf8").replace(/=\r?\n/g, "")).join(); const link = mail.match(/http:\/\/localhost:\d+\/review\/[\w-]+/)[0];
{ const c2 = await browser.newContext({ viewport: { width: 1100, height: 800 }, deviceScaleFactor: 2 }), g = await c2.newPage(); await g.goto(link); await g.waitForTimeout(600); await snap(g, "help-review"); }
{ const g = await open("#/digest/" + id, "[data-do=approve]"); await g.click("[data-do=approve]"); await g.waitForSelector("dialog"); await g.waitForTimeout(300); await snap(g, "help-approve"); }
fs.writeFileSync(path.join(OUT, "live.json"), JSON.stringify({ at: new Date().toISOString(), run, results, errs, coverage: (await call("GET", "/digests/" + id)).payload.coverage }, null, 1));
await browser.close(); app.kill(); await sleep(500); fs.rmSync(dir, { recursive: true, force: true });
for (const r of results) console.log(`${r.enabled ? "on " : "off"} ${r.id.padEnd(26)} ${r.result.replace(/\s+/g, " ")} | ${r.newest.slice(0, 90)}`); console.log("errors", errs);
