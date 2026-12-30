// Digent. Plain JavaScript, no build step, no requests to anyone but Digent.
"use strict";

// ---------- helpers ----------------------------------------------------------
const $ = (s, el = document) => el.querySelector(s);
const $$ = (s, el = document) => [...el.querySelectorAll(s)];
const RAW = Symbol("raw");
const raw = (s) => ({ [RAW]: String(s) });
const esc = (v) =>
  String(v ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
/** HTML template. Every value is escaped unless it came from h or raw. */
function h(strings, ...vals) {
  const one = (x) => (x && x[RAW] !== undefined ? x[RAW] : x === false || x === null || x === undefined ? "" : esc(x));
  let out = "";
  strings.forEach((s, i) => {
    out += s;
    if (i < vals.length) out += Array.isArray(vals[i]) ? vals[i].map(one).join("") : one(vals[i]);
  });
  return raw(out);
}
const put = (el, frag) => { el.innerHTML = frag[RAW]; return el; };
const icon = (n, cls = "") => h`<svg class="i ${cls}" aria-hidden="true"><use href="#i-${n}"/></svg>`;
const safeUrl = (u) => (/^https?:\/\//i.test(u || "") ? u : "#");
const plural = (n, one, many = one + "s") => `${n} ${n === 1 ? one : many}`;

function toast(msg, kind = "good") {
  const el = document.createElement("div");
  el.className = "notice " + kind;
  put(el, h`${icon(kind === "bad" ? "bad" : "ok")}<p>${msg}</p>`);
  $("#toasts").appendChild(el);
  setTimeout(() => el.remove(), kind === "bad" ? 9000 : 4500);
}

let me = null, csrf = "", appVersion = "", firm = "";
const is = (...roles) => me && roles.includes(me.role);
const canPrepare = () => is("admin", "worker");
const canDecide = () => is("admin", "reviewer");

class ApiError extends Error { constructor(m, status) { super(m); this.status = status; } }
async function api(path, opts = {}) {
  const method = opts.method || (opts.body !== undefined ? "POST" : "GET");
  const headers = {};
  if (method !== "GET") headers["X-CSRF-Token"] = csrf;
  if (opts.background) headers["X-Background"] = "1";
  if (opts.body !== undefined) headers["Content-Type"] = "application/json";
  let res;
  try {
    res = await fetch("/api" + path, { method, headers, body: opts.body !== undefined ? JSON.stringify(opts.body) : undefined });
  } catch {
    throw new ApiError("Digent is not answering. Check that it is still running.", 0);
  }
  const data = (res.headers.get("content-type") || "").includes("json") ? await res.json() : await res.text();
  if (!res.ok) {
    if (res.status === 401 && me) { me = null; boot("Your session has ended. Sign in again."); }
    throw new ApiError((data && data.error) || res.statusText, res.status);
  }
  return data;
}
async function act(fn, okMsg) {
  try {
    const r = await fn();
    if (okMsg) toast(typeof okMsg === "function" ? okMsg(r) : okMsg);
    return r;
  } catch (e) {
    toast(e.message, "bad");
    return null;
  }
}

const fmt = (iso) => {
  if (!iso) return "";
  const d = new Date(iso);
  return isNaN(d) ? iso : d.toLocaleString("en-IN", { day: "2-digit", month: "short", year: "numeric", hour: "2-digit", minute: "2-digit" });
};
const fmtDay = (iso) => {
  if (!iso) return "";
  const d = new Date(iso.length === 10 ? iso + "T00:00:00" : iso);
  return isNaN(d) ? iso : d.toLocaleDateString("en-IN", { day: "2-digit", month: "short", year: "numeric" });
};
const STATUS = {
  Draft: ["Draft", "plain", "edit"], PendingReview: ["With the reviewer", "warn", "now"], Approved: ["Approved", "good", "ok"],
  Rejected: ["Rejected", "bad", "bad"], Sent: ["Sent", "good", "ok"], Superseded: ["Replaced", "plain", "wait"],
  ok: ["Read", "good", "ok"], checked: ["Checked by hand", "good", "checks"], needs_check: ["Needs a hand check", "warn", "warn"],
  empty: ["Nothing matched", "warn", "warn"], blocked: ["Blocked by portal", "bad", "bad"], js_only: ["Needs a browser", "bad", "bad"],
  error: ["Error", "bad", "bad"], failed: ["Failed", "bad", "bad"], not_run: ["Not read yet", "plain", "wait"],
  new: ["New", "good", "ok"], history: ["History", "plain", "wait"], approved: ["Sent in a digest", "good", "ok"],
  on: ["Set", "good", "ok"], off: ["Not set", "plain", "wait"], active: ["Active", "good", "ok"], paused: ["Paused", "plain", "wait"], disabled: ["Off", "plain", "wait"],
};
const state = (s) => STATUS[s] || [s, "plain", "wait"];
const badge = (s) => { const [w, c, i] = state(s); return h`<span class="st ${c}">${icon(i)}${w}</span>`; };
const notice = (kind, body) => h`<div class="notice ${kind}">${icon(kind === "bad" ? "bad" : kind === "good" ? "ok" : kind === "warn" ? "warn" : "help")}<div>${body}</div></div>`;
const head = (title, sub, actions = "", crumb = "") => h`<div class="page-head"><div>${crumb}<h1>${title}</h1>${sub ? h`<div class="sub">${sub}</div>` : ""}</div>${actions}</div>`;
// The office's categories, in its order. Refreshed whenever a page that shows them loads.
let categories = [];
const loadCategories = async (bg) => (categories = await api("/categories", { background: bg }));
const names = () => categories.map((c) => c.name);
const categoryList = () => h`<datalist id="cats">${names().map((s) => h`<option>${s}</option>`)}</datalist>`;
const options = (list, cur) => list.map((c) => h`<option ${raw(c === cur ? "selected" : "")}>${c}</option>`);
/** One row of filter buttons. `counts` leaves out what has nothing to show. */
const chips = (cur, counts, label = "Category") => h`<div class="chips" role="group" aria-label="${label}">${["", ...names().filter((n) => counts[n] || n === cur)].map((n) =>
  h`<button class="chip" data-chip="${n}" aria-pressed="${n === cur}">${n || "All"}${n ? h`<span class="num">${counts[n] || 0}</span>` : ""}</button>`)}</div>`;
const isVideo = (u) => /^https:\/\/(www\.)?(youtube\.com|youtu\.be)\//.test(u || "");
const ACTION = {
  "digest.compiled": "compiled a draft", "digest.submitted": "sent a digest for review", "digest.approved": "approved a digest", "digest.rejected": "rejected a digest",
  "digest.sent": "released a digest", "digest.release_incomplete": "released a digest, not all deliveries worked", "digest.superseded": "replaced an older draft", "digest.recalled": "recalled a digest",
  "digest.item_included": "included an item", "digest.item_excluded": "left out an item", "digest.item_added_by_hand": "added an item", "digest.note_edited": "edited the note",
  "digest.hand_check_added": "added a hand check to the draft", "digest.marked_forwarded": "marked a digest as forwarded", "review.links_issued": "issued review links",
  "category.added": "added a category", "category.renamed": "renamed a category", "category.reordered": "reordered the categories", "category.removed": "removed a category",
  "notice.moved": "moved a notice", "digest.item_moved": "moved an item", "digest.section_renamed": "renamed a section", "digest.quote_added": "quoted a video", "digest.quote_removed": "took off a quotation",
  "transcript.added": "stored a transcript", "transcript.removed": "removed a transcript",
  "source.checked_by_hand": "recorded a hand check", "source.saved": "saved a source", "source.updated": "changed a source", "source.added": "added a source", "source.deleted": "deleted a source",
  "user.created": "created a user", "user.changed": "changed a user", "user.password_set": "set a password", "user.signed_in": "signed in", "user.login_failed": "failed to sign in",
  "user.locked": "was locked out", "access.refused": "was refused access", "recipients.added": "added recipients", "recipient.removed": "removed a recipient",
  "recipient.paused": "paused a recipient", "recipient.activated": "activated a recipient", "settings.second_person": "changed the second-person rule", "schedule.fired": "started the weekly run",
};

const doing = (a) => ACTION[a] || a;
const who = (a) => String(a || "").replace(/^manual:/, "");
/** Modal. Resolves to the form's values, or null when cancelled. `body` is an h fragment. */
function modal({ title, body = "", ok = "Save", cancel = "Cancel", danger = false, wide = false, submit, ready }) {
  return new Promise((done) => {
    const d = document.createElement("dialog");
    if (wide) d.className = "wide";
    put(d, h`<form><div class="in"><h2>${title}</h2>${body}<div class="problem"></div></div>
      <div class="foot"><button type="button" class="btn" data-x>${cancel}</button>${ok ? h`<button class="btn ${danger ? "danger" : "primary"}">${ok}</button>` : ""}</div></form>`);
    document.body.appendChild(d);
    let result = null;
    const form = $("form", d);
    $("[data-x]", d).onclick = () => d.close();
    form.onsubmit = async (e) => {
      e.preventDefault();
      const values = Object.fromEntries(new FormData(form));
      const btn = $(".foot .btn:last-child", d);
      btn.disabled = true;
      try {
        result = submit ? (await submit(values, d)) ?? true : values;
        d.close();
      } catch (err) {
        put($(".problem", d), notice("bad", err.message));
        $(".problem", d).scrollIntoView({ block: "nearest" });
      } finally { btn.disabled = false; }
    };
    d.onclose = () => { d.remove(); done(result); };
    d.showModal();
    ready?.(d);
  });
}
const confirmBox = (title, text, ok, danger = false) => modal({ title, body: h`<p>${text}</p>`, ok, danger });

// ---------- sign in ------------------------------------------------------------
async function boot(message) {
  clearTimeout(timer);
  let s;
  try { s = await (await fetch("/api/auth/state")).json(); } catch { put($("#app"), h`<div class="gate"><div class="form"><h1>Digent is not answering</h1><p>Check that it is running, then reload this page.</p></div></div>`); return; }
  appVersion = s.version; firm = s.firm || "";
  if (s.setup_required) return setupView(s.setup_needs_key);
  if (!s.user) return loginView(message);
  me = s.user; csrf = s.csrf;
  if (me.must_change_password) return firstPassword();
  shell();
  route();
}
const gate = (form) => {
  put($("#app"), h`<div class="gate"><main class="form"><div class="logo"><img src="/favicon.svg" alt="">Digent</div>${form}</main>
    <aside class="art"><ol>
      <li><b>Read</b><span>Official portals and the Gazette of India, every week.</span></li>
      <li><b>Compile</b><span>Titles, dates and links exactly as published. Nothing is generated.</span></li>
      <li><b>Review</b><span>A senior reads the draft and approves or rejects it.</span></li>
      <li><b>Release</b><span>Clients receive only what was approved.</span></li></ol></aside></div>`);
  $("input", $("#app"))?.focus();
};
async function post(path, body) {
  const r = await fetch("/api/auth/" + path, { method: "POST", headers: { "Content-Type": "application/json", "X-CSRF-Token": csrf }, body: JSON.stringify(body) });
  const j = await r.json().catch(() => ({}));
  if (!r.ok) throw new Error(j.error || "That did not work. Try again.");
}
function gateForm(path, collect) {
  const f = $("form");
  f.onsubmit = async (e) => {
    e.preventDefault();
    const b = $("button", f), v = Object.fromEntries(new FormData(f));
    b.disabled = true;
    try { await post(path, collect(v)); await boot(); } catch (err) { put($("#gate-msg"), notice("bad", err.message)); b.disabled = false; }
  };
}
const twice = (v, a, b) => { if (v[a] !== v[b]) throw new Error("The two passwords are not the same."); };
function loginView(message) {
  gate(h`<h1>Sign in</h1><div id="gate-msg">${message ? notice("", message) : ""}</div>
    <form><label for="u">User name</label><input id="u" name="username" autocomplete="username" required autocapitalize="none" spellcheck="false">
    <label for="p">Password</label><input id="p" name="password" type="password" autocomplete="current-password" required>
    <button class="btn primary">Sign in ${icon("next")}</button></form>
    <p class="hint">Forgot it? An admin can set a new one under Users.</p>`);
  gateForm("login", (v) => v);
}
function setupView(needsKey) {
  gate(h`<h1>Create the admin</h1><p class="muted">First start. The admin adds the reviewer and the worker afterwards.</p><div id="gate-msg"></div>
    <form><label for="n">Your name</label><input id="n" name="name" autocomplete="name" required maxlength="80">
    <label for="u">User name</label><input id="u" name="username" autocomplete="username" required pattern="[A-Za-z0-9._\\-]{3,40}" autocapitalize="none" spellcheck="false">
    <label for="m">Email (optional)</label><input id="m" name="email" type="email" autocomplete="email">
    <label for="p">Password</label><input id="p" name="password" type="password" autocomplete="new-password" required minlength="12">
    <div class="hint">At least 12 characters. Four unrelated words work well.</div>
    <label for="p2">Password again</label><input id="p2" name="again" type="password" autocomplete="new-password" required>
    ${needsKey ? h`<label for="k">API key of this server (DIGENT_API_KEY)</label><input id="k" name="key" type="password" autocomplete="off" required>` : ""}
    <button class="btn primary">Create admin ${icon("next")}</button></form>`);
  gateForm("setup", (v) => { twice(v, "password", "again"); return v; });
}
function firstPassword() {
  gate(h`<h1>Choose your password</h1><p class="muted">Your admin set a temporary one for ${me.username}.</p><div id="gate-msg"></div>
    <form><label for="o">Temporary password</label><input id="o" name="current" type="password" autocomplete="current-password" required>
    <label for="p">New password</label><input id="p" name="new" type="password" autocomplete="new-password" required minlength="12">
    <div class="hint">At least 12 characters. Four unrelated words work well.</div>
    <label for="p2">New password again</label><input id="p2" name="again" type="password" autocomplete="new-password" required>
    <button class="btn primary">Save password ${icon("next")}</button></form>`);
  gateForm("password", (v) => { twice(v, "new", "again"); return v; });
}

// ---------- shell ----------------------------------------------------------------
const NAV = [
  ["", "home", "#/", "dashboard", "Dashboard"], ["", "notices", "#/notices", "notices", "Notices"], ["", "digests", "#/digests", "digests", "Digests"], ["", "checks", "#/checks", "checks", "Hand checks", "worker"],
  ["Set-up", "sources", "#/sources", "sources", "Sources"], ["Set-up", "categories", "#/categories", "categories", "Categories"], ["Set-up", "recipients", "#/recipients", "people", "Recipients"],
  ["Control", "audit", "#/audit", "audit", "Audit log", "reviewer"], ["Control", "users", "#/users", "users", "Users", "admin"], ["Control", "settings", "#/settings", "settings", "Settings"],
  ["", "help", "#/help", "help", "Help"],
];
function shell() {
  const items = NAV.filter(([, , , , , need]) => !need || is("admin", need));
  let group = "";
  put($("#app"), h`<header class="shell-head">
      <button class="icon" id="nav-toggle" aria-label="Menu" aria-expanded="false">${icon("menu", "l")}</button>
      <a class="name" href="#/"><b>Digent</b> <span class="firm">${firm}</span></a>
      <form id="ask" role="search"><svg class="i" aria-hidden="true"><use href="#i-ask"/></svg><input type="search" id="ask-input" aria-label="Search notices or ask" placeholder="Search notices, or ask: GST circulars last month"></form>
      <div class="right"><button class="icon" id="theme" aria-label="Switch light or dark">${icon(document.documentElement.dataset.theme === "dark" ? "light" : "dark", "l")}</button>
      <button class="icon" id="user" aria-label="Your account" aria-expanded="false">${icon("user", "l")}</button></div></header>
    <nav class="side" id="nav" aria-label="Main">${items.map(([g, id, href, ic, label]) => {
      const title = g !== group ? ((group = g), g ? h`<div class="group">${g}</div>` : h`<div class="group"></div>`) : "";
      return h`${title}<a href="${href}" data-route="${id}">${icon(ic)}${label}</a>`;
    })}<div class="foot">Version ${appVersion}</div></nav>
    <main id="view" tabindex="-1"></main>`);
  $("#theme").onclick = () => {
    const t = document.documentElement.dataset.theme === "dark" ? "light" : "dark";
    document.documentElement.dataset.theme = t;
    localStorage.setItem("digent.theme", t);
    $("#theme use").setAttribute("href", t === "dark" ? "#i-light" : "#i-dark");
  };
  $("#nav-toggle").onclick = () => $("#nav-toggle").setAttribute("aria-expanded", $("#nav").classList.toggle("open"));
  $("#user").onclick = (e) => { e.stopPropagation(); userMenu(); };
  $("#ask").onsubmit = (e) => {
    e.preventDefault();
    const q = $("#ask-input").value.trim();
    location.hash = "#/ask" + (q ? "?q=" + encodeURIComponent(q) : "");
  };
}
function userMenu() {
  if ($(".menu")) return closeMenu();
  const m = document.createElement("div");
  m.className = "menu";
  put(m, h`<div class="who"><b>${me.name}</b><div class="muted small">${me.username}, ${me.role}</div></div>
    <button data-m="pw">${icon("password")}Change password</button><button data-m="out">${icon("logout")}Sign out</button>`);
  $("#user").after(m);
  $("#user").setAttribute("aria-expanded", "true");
  $("[data-m=out]", m).onclick = async () => { await post("logout", {}).catch(() => {}); me = null; location.hash = "#/"; boot(); };
  $("[data-m=pw]", m).onclick = () => { closeMenu(); changePassword(); };
}
function closeMenu() { $(".menu")?.remove(); $("#user")?.setAttribute("aria-expanded", "false"); }
document.addEventListener("click", (e) => { if (!e.target.closest(".menu")) closeMenu(); });
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape") closeMenu();
  if (e.key === "/" && !["INPUT", "TEXTAREA", "SELECT"].includes(document.activeElement.tagName) && !$("dialog[open]")) { e.preventDefault(); $("#ask-input")?.focus(); }
});
async function changePassword() {
  const ok = await modal({
    title: "Change password", ok: "Save password",
    body: h`<p class="muted">You stay signed in here and are signed out everywhere else.</p><label for="c0">Current password</label><input id="c0" name="current" type="password" autocomplete="current-password" required>
      <label for="c1">New password</label><input id="c1" name="new" type="password" autocomplete="new-password" minlength="12" required>
      <label for="c2">New password again</label><input id="c2" name="again" type="password" autocomplete="new-password" required>`,
    submit: async (v) => { twice(v, "new", "again"); await post("password", v); },
  });
  if (ok) { const s = await (await fetch("/api/auth/state")).json(); csrf = s.csrf; toast("Password changed"); }
}

// ---------- router -----------------------------------------------------------------
const routes = [
  [/^#?\/?$/, home, "home"], [/^#\/ask(?:\?q=(.*))?$/, askView, "ask"], [/^#\/notices(?:\?(.*))?$/, noticesView, "notices"], [/^#\/categories$/, categoriesView, "categories"], [/^#\/digests$/, digests, "digests"], [/^#\/digest\/([\w-]+)$/, digest, "digests"],
  [/^#\/checks$/, checksView, "checks"], [/^#\/sources$/, sourcesView, "sources"], [/^#\/recipients$/, recipientsView, "recipients"],
  [/^#\/audit$/, auditView, "audit"], [/^#\/users$/, usersView, "users"], [/^#\/settings$/, settingsView, "settings"], [/^#\/help(?:\/([\w-]+))?$/, helpView, "help"],
];
let timer = null, trip = 0;
const view = () => $("#view");
async function route(background) {
  if (!me || !view()) return;
  clearTimeout(timer);
  const mine = ++trip, hash = location.hash || "#/";
  for (const [re, fn, nav] of routes) {
    const m = hash.match(re);
    if (!m) continue;
    $$("#nav a").forEach((a) => { const on = a.dataset.route === nav; a.classList.toggle("active", on); if (on) a.setAttribute("aria-current", "page"); else a.removeAttribute("aria-current"); });
    $("#nav").classList.remove("open");
    if (nav !== "ask") $("#ask-input").value = "";
    try {
      const frag = await fn(background === true, ...m.slice(1));
      if (mine !== trip || !view()) return; // another page was opened meanwhile
      put(view(), frag.html);
      frag.wire?.();
    } catch (e) {
      if (mine === trip && view()) put(view(), notice("bad", e.message));
    }
    if (background !== true) { scrollTo(0, 0); view()?.focus({ preventScroll: true }); }
    return;
  }
  put(view(), h`<p>Page not found. <a href="#/">Go to the dashboard</a></p>`);
}
const reload = () => route(true);
window.addEventListener("hashchange", () => route());
const on = (sel, ev, fn) => $$(sel, view()).forEach((el) => el.addEventListener(ev, (e) => fn(el, e)));

// ---------- dashboard ----------------------------------------------------------------
function untilText(iso, now) {
  const min = Math.max(0, Math.round((new Date(iso) - new Date(now)) / 60000));
  const d = Math.floor(min / 1440), hr = Math.floor((min % 1440) / 60);
  return d ? [d, plural(d, "day").split(" ")[1], hr ? `${hr} h more` : ""] : hr ? [hr, plural(hr, "hour").split(" ")[1], ""] : [min, plural(min, "minute").split(" ")[1], ""];
}
function nextAction(s) {
  const d = s.digest, st = d?.status, link = d ? `#/digest/${d.id}` : "";
  if (s.running) return { quiet: true, what: "Reading the portals", why: "This page updates itself when the draft is ready." };
  if (!d) return canPrepare() ? { what: "Make the first draft", why: "Digent reads every source and compiles what is new. Nothing is emailed.", run: true, label: "Read portals now" }
    : { quiet: true, what: "No digest yet", why: "The office has not read the portals so far." };
  if (st === "Draft") return canPrepare() ? { what: d.included ? "Check the draft" : "Nothing new this week", why: d.included ? "Untick what clients do not need, then send it to the reviewer." : "Add a note or an item by hand if clients should hear from you anyway.", href: link, label: "Open the draft" }
    : { quiet: true, what: "Being prepared", why: "You will be asked to decide when the office sends it for review.", href: link, label: "Look at the draft" };
  if (st === "PendingReview") return canDecide() && d.submitted_by !== me.username ? { what: "Your decision is needed", why: `Sent for review ${fmt(d.submitted_at)}.`, href: link, label: "Read and decide" }
    : { quiet: true, what: "With the reviewer", why: `Since ${fmt(d.submitted_at)}. The content is locked until they decide.`, href: link, label: "Open the digest" };
  if (st === "Rejected") return { what: "Sent back", why: d.decision_note || "Open it to see the reason.", href: link, label: canPrepare() ? "Prepare a revision" : "Open the digest" };
  if (st === "Approved") return { what: "Approved, not released", why: "Clients have not received it yet.", href: link, label: "Open and release" };
  return { quiet: true, what: "This week is done", why: `Released ${fmt(d.sent_at)}.`, href: link, label: "See what was sent" };
}
// What the dashboard is filtered to. Kept while the page refreshes itself.
const shown = { category: "", by: "category", pick: "" };
const noticeLine = (i) => h`<li><a href="${safeUrl(i.url)}" target="_blank" rel="noopener noreferrer">${i.title}</a><div class="meta">${[fmtDay(i.published), i.category, i.reference, i.source].filter(Boolean).join(". ")}</div></li>`;
async function home(bg) {
  await loadCategories(bg);
  if (shown.category && !names().includes(shown.category)) shown.category = shown.pick = "";
  const query = (o) => "/notices?" + new URLSearchParams(o), [pc, pf, pt] = shown.pick.split("|");
  const today = new Date().toLocaleDateString("en-CA");
  const [s, latest, picked] = await Promise.all([api("/dashboard", { background: bg }), api(query({ category: shown.category, to: today, limit: 7 }), { background: bg }),
    shown.pick ? api(query({ category: pc, from: pf, to: pt, limit: 8 }), { background: bg }) : null]);
  const inMap = {}; Object.values(s.map.days).forEach((d) => Object.entries(d).forEach(([c, n]) => (inMap[c] = (inMap[c] || 0) + n)));
  const mapBy = shown.category ? "day" : shown.by, covered = s.portals.filter((p) => !shown.category || p.category === shown.category);
  s.portals.forEach((p) => (inMap[p.category] ||= 0));
  const d = s.digest, st = d?.status, a = nextAction(s);
  const ps = s.portals, read = ps.filter((p) => ["ok", "checked"].includes(p.status)).length, due = ps.filter((p) => p.due);
  const notRead = ps.filter((p) => p.status && !["ok", "checked", "needs_check"].includes(p.status));
  const lastRun = s.runs[s.runs.length - 1];
  const decided = ["Approved", "Sent"].includes(st);
  const step = (cls, t, sub) => h`<li class="${cls}"><div class="t">${icon({ done: "ok", now: "now", stop: "bad", todo: "wait" }[cls])}${t}</div><div class="s">${sub}</div></li>`;
  const steps = [
    step(s.running ? "now" : lastRun ? "done" : "todo", "Read", s.running ? "running" : lastRun ? fmtDay(lastRun) : "not yet"),
    step(!d ? "todo" : st === "Draft" ? "now" : "done", "Draft", d ? `${d.included} of ${d.total} included` : ""),
    step(st === "PendingReview" ? "now" : st === "Rejected" || decided ? "done" : "todo", "Review", d?.submitted_at ? `sent ${fmtDay(d.submitted_at)}` : ""),
    step(st === "Rejected" ? "stop" : decided ? "done" : "todo", st === "Rejected" ? "Rejected" : "Approval", d?.decided_by ? `by ${d.decided_by}` : ""),
    step(st === "Sent" ? "done" : st === "Approved" ? "now" : "todo", "Release", d?.sent_at ? fmtDay(d.sent_at) : plural(s.counts.clients, "client")),
  ];
  const next = s.next_run ? untilText(s.next_run, s.now) : null;
  const stat = (k, v, sub, href) => (href ? h`<a class="tile stat s4" href="${href}"><span class="k">${k}</span><span class="v">${v}</span><span class="d">${sub}</span></a>` : h`<div class="tile stat s4"><span class="k">${k}</span><span class="v">${v}</span><span class="d">${sub}</span></div>`);
  const todo = [];
  if (is("admin")) {
    if (!s.counts.seniors) todo.push(h`<li>Name at least one senior reviewer under <a href="#/recipients">Recipients</a>.</li>`);
    if (!s.counts.clients) todo.push(h`<li>Add the client addresses under <a href="#/recipients">Recipients</a>.</li>`);
    if (s.counts.reviewers < 2) todo.push(h`<li>Add a reviewer and a worker under <a href="#/users">Users</a>. Whoever sends a digest cannot approve it.</li>`);
    if (s.mail_is_file) todo.push(h`<li>Emails are written to a folder, not sent. Set up SMTP when you are ready: <a href="#/help/email">how</a>.</li>`);
    if (s.public_url_is_local) todo.push(h`<li>Review links open only on this PC. If the reviewer uses another one, see <a href="#/help/email">Email and links</a>.</li>`);
  }
  const cell = (r, p, i) => {
    const [w, c, ic] = r ? state(r.status) : ["Not read in this run", "plain", "wait"];
    return h`<span class="cell ${c}" tabindex="0" data-tip="${p.name}\n${fmt(s.runs[i])}\n${w}${r && r.status === "ok" ? `, ${r.found} listed, ${r.new} new` : ""}">${icon(ic)}</span>`;
  };
  const html = h`${head(`Week to ${fmtDay(s.period.to)}`, "", canPrepare() ? h`<button class="btn tertiary" id="run" ${raw(s.running ? "disabled" : "")}>Read portals now ${icon("renew")}</button>` : "")}
    <div class="dash">
      <section class="tile flow s16"><div class="main">
          <div class="muted small">Current digest</div>
          <p class="subject">${d ? h`<a href="#/digest/${d.id}">${d.subject}</a>` : "Not started"}</p>
          <ol class="steps">${steps}</ol></div>
        <div class="side-act ${a.quiet ? "quiet" : ""}"><div class="what">${a.what}</div><p>${a.why}</p>
          ${a.run ? h`<button class="btn" id="run2">${a.label}${icon("renew")}</button>` : a.href ? h`<a class="btn" href="${a.href}">${a.label}${icon("next")}</a>` : ""}</div></section>
      ${stat("New this period", s.new_items, `${fmtDay(s.period.from)} to ${fmtDay(s.period.to)}`, d ? `#/digest/${d.id}` : "#/digests")}
      ${stat("Portals covered", h`${read} <small>of ${ps.length}</small>`, notRead.length ? `${plural(notRead.length, "portal")} could not be read` : lastRun ? "none failed in the last run" : "no run yet", "#/sources")}
      ${stat("Hand checks due", due.length, due.length ? due.map((p) => p.name).join(", ") : "all recorded for this period", canPrepare() ? "#/checks" : "#/sources")}
      ${next ? stat("Next automatic run", h`${next[0]} <small>${next[1]}</small>`, h`${fmt(s.next_run)}${s.review_hours !== null ? h`. Reviews take ${s.review_hours < 1 ? "under an hour" : plural(Math.round(s.review_hours), "hour")} on average` : ""}`) : stat("Next automatic run", "Off", "the schedule is switched off")}
      ${todo.length ? h`<section class="tile s16"><h2>Before going live</h2><ul>${todo}</ul></section>` : ""}
      <div class="s16 filter-row"><span class="muted">Show</span>${chips(shown.category, inMap)}</div>
      <section class="tile s10"><div class="panel-head"><h2>What the portals published</h2>${shown.category ? h`<span class="muted">${shown.category}, day by day over 12 weeks</span>` : h`<span class="switch" role="group" aria-label="Rows of the map">${[["category", "By category"], ["day", "By day"]].map(([k, l]) => h`<button data-by="${k}" aria-pressed="${shown.by === k}">${l}</button>`)}</span>`}</div>
        ${Charts.heat(s.map, { order: names(), category: shown.category, by: mapBy, pick: shown.pick, today: s.period.to })}
        ${picked ? h`<div class="picked" id="picked"><div class="panel-head"><h3>${plural(picked.total, "notice")}, ${pc || "all categories"}, ${pf === pt ? fmtDay(pf) : `${Charts.day(pf)} to ${fmtDay(pt)}`}</h3><span class="nowrap"><a class="small" href="#/notices?${new URLSearchParams({ category: pc, from: pf, to: pt })}">Open in Notices</a> <button class="btn sm ghost" id="unpick">Clear</button></span></div>
          <ul class="feed">${picked.items.map(noticeLine)}</ul>${picked.total > picked.items.length ? h`<p class="muted small">The first ${picked.items.length} are shown.</p>` : ""}</div>` : h`<p class="hint">Click a cell to list its notices here.</p>`}</section>
      <section class="tile s6"><div class="panel-head"><h2>In this digest</h2><span class="muted">${d ? plural(d.included, "item") : ""}</span></div>
        ${d?.by_section.length ? Charts.bars(d.by_section) : h`<p class="muted">Sections appear here once a draft has items.</p>`}</section>
      <section class="tile s9"><div class="panel-head"><h2>Portal coverage</h2><span class="muted">last ${plural(s.runs.length, "run")}, newest right</span></div>
        <table class="cover"><thead><tr><th>Source</th><th>Runs</th><th>Now</th><th class="r">Listed</th></tr></thead><tbody>
        ${covered.map((p) => h`<tr><td><a href="${safeUrl(p.url)}" target="_blank" rel="noopener noreferrer">${p.name}</a></td><td><span class="hist">${p.history.map((r, i) => cell(r, p, i))}</span></td>
          <td>${badge(p.status || "not_run")}${p.status === "ok" && p.error ? h` <span class="tag" tabindex="0" data-tip="${p.error}">list may be cut short</span>` : ""}</td><td class="r num">${p.kind === "assisted" ? "" : p.found ?? ""}</td></tr>`)}</tbody></table></section>
      <div class="s7 stack"><section class="tile"><div class="panel-head"><h2>Latest notices</h2><a class="small" href="#/notices${shown.category ? "?" + new URLSearchParams({ category: shown.category }) : ""}">See all ${latest.total}</a></div>
        <ul class="feed">${latest.items.length ? latest.items.slice(0, s.activity.length ? 5 : 7).map(noticeLine) : h`<li class="muted">Nothing on record${shown.category ? " in this category" : " yet"}.</li>`}</ul></section>
        ${s.activity.length ? h`<section class="tile"><div class="panel-head"><h2>Recent activity</h2><a class="small" href="#/audit">Audit log</a></div>
          <ul class="feed">${s.activity.slice(0, 4).map((x) => h`<li><b>${who(x.actor)}</b> ${x.digest_id ? h`<a href="#/digest/${x.digest_id}">${doing(x.action)}</a>` : doing(x.action)}<div class="meta">${fmt(x.at)}</div></li>`)}</ul></section>` : ""}</div>
    </div>`;
  const wire = () => {
    const go = async () => { if (await act(() => api("/runs", { body: {} }), "Reading the portals. This takes about a minute.")) setTimeout(reload, 700); };
    $("#run")?.addEventListener("click", go);
    $("#run2")?.addEventListener("click", go);
    // The page is drawn again after each choice, so the focus is put back where it was.
    const show = async (change, back) => { Object.assign(shown, change); await reload(); $$(back[0], view()).find((e) => e.dataset[back[1]] === back[2])?.focus({ preventScroll: true }); };
    on("[data-chip]", "click", (b) => show({ category: b.dataset.chip, pick: "" }, [".chip", "chip", b.dataset.chip]));
    on("[data-by]", "click", (b) => show({ by: b.dataset.by, pick: "" }, ["[data-by]", "by", b.dataset.by]));
    on("[data-cell]", "click", async (b) => { const k = b.dataset.cell; await show({ pick: shown.pick === k ? "" : k }, ["[data-cell]", "cell", k]); $("#picked")?.scrollIntoView({ block: "nearest" }); });
    $("#unpick")?.addEventListener("click", () => show({ pick: "" }, ["[data-cell]", "cell", shown.pick]));
    timer = setTimeout(reload, s.running ? 2500 : 60000);
  };
  return { html, wire };
}

// ---------- ask -------------------------------------------------------------------------
const EXAMPLES = ["Companies Rules december", "GST notifications last week", "what is pending", "RBI in november", "what is G.S.R.",
  "difference between notification and circular", "why is MCA blocked", "SEBI circulars last month", "how do I approve"];
async function askView(bg, qEnc) {
  let q = "";
  try { q = qEnc ? decodeURIComponent(qEnc) : ""; } catch { q = qEnc; }
  $("#ask-input").value = q;
  if (!q) {
    const [miss, kb] = await Promise.all([api("/ask/unanswered"), api("/ask/knowledge")]);
    return { html: h`${head("Search and ask", "Searches every notice Digent has read and answers working questions from its own notes. No AI service; nothing leaves this PC.")}
      <section class="block"><h2>Try</h2><ul class="examples">${EXAMPLES.map((e) => h`<li><a href="#/ask?q=${encodeURIComponent(e)}">${e}</a></li>`)}</ul></section>
      <div class="cols"><section class="block"><h2>What it can explain</h2><ul class="examples">${kb.map((e) => h`<li><a href="#/ask?q=${encodeURIComponent(e.keywords[0] ? "what is " + e.keywords[0] : e.title)}">${e.title}</a></li>`)}</ul></section>
      <section class="block"><h2>Questions it could not answer</h2><p class="muted small">Add an entry to <code>knowledge.toml</code> in the data folder to answer them next time.</p>
        ${miss.length ? h`<ul class="feed">${miss.map((m) => h`<li>${m.question}<div class="meta">${m.actor}, ${fmt(m.at)}</div></li>`)}</ul>` : h`<p class="muted">None so far.</p>`}</section></div>` };
  }
  const a = await api("/ask", { body: { q } }), x = a.explanation;
  return { html: h`${head(a.question, a.understood.length ? h`<span class="read-as">Read as${a.understood.map((u) => h`<span class="tag">${u}</span>`)}</span>` : "")}
    ${a.intent === "status" ? h`<section class="explain"><p>${a.text}</p></section>` : ""}
    ${x ? h`<section class="explain"><h2>${x.title}</h2><p>${x.answer.trim()}</p></section>` : ""}
    ${a.intent !== "status" && !(a.intent === "learn" && x) ? h`<p class="muted">${a.text}</p>` : ""}
    ${a.results.length ? h`<div class="table-wrap"><table class="list"><thead><tr><th>Published</th><th>Notice</th><th>Category</th><th>State</th></tr></thead><tbody>${a.results.map((i) => h`<tr><td class="nowrap num">${i.published ? fmtDay(i.published) : "not shown"}</td>
      <td><a href="${safeUrl(i.url)}" target="_blank" rel="noopener noreferrer">${i.title}</a><div class="muted small">${[i.reference, i.source_name].filter(Boolean).join(". ")}</div></td><td>${i.category}</td>
      <td>${i.digest_id ? h`<a href="#/digest/${i.digest_id}">${badge(i.state)}</a>` : badge(i.state)}</td></tr>`)}</tbody></table></div>` : ""}` };
}

// ---------- notices ----------------------------------------------------------------------
async function noticesView(bg, qs = "") {
  const p = Object.fromEntries(new URLSearchParams(qs)), page = Math.max(0, +p.page || 0), edit = canPrepare();
  const [, r, sources] = await Promise.all([loadCategories(bg), api("/notices?" + new URLSearchParams({ ...p, page }), { background: bg }), api("/sources", { background: bg })]);
  const to = (o) => { const n = new URLSearchParams(Object.entries({ ...p, page: "", ...o }).filter(([, v]) => v)); location.hash = "#/notices" + (n.size ? "?" + n : ""); };
  const from = page * r.page_size, filtered = ["category", "q", "source", "from", "to"].some((k) => p[k]);
  return {
    html: h`${head("Notices", h`Everything on record, ${edit ? "also what was left out of a digest. A notice in the wrong category can be moved here." : "also what was left out of a digest."}`)}
      <div class="filter-row">${chips(p.category || "", r.by_category)}</div>
      <form class="filters" id="nf"><div><label for="nq">Words</label><input id="nq" name="q" type="search" value="${p.q || ""}" placeholder="In the title or a transcript"></div>
        <div><label for="ns">Source</label><select id="ns" name="source"><option value="">All sources</option>${sources.map((s) => h`<option value="${s.id}" ${raw(s.id === p.source ? "selected" : "")}>${s.name}</option>`)}</select></div>
        <div><label for="n1">Published from</label><input id="n1" name="from" type="date" value="${p.from || ""}"></div><div><label for="n2">to</label><input id="n2" name="to" type="date" value="${p.to || ""}"></div>
        <button class="btn tertiary">Filter</button>${filtered ? h`<a class="btn ghost" href="#/notices">Clear</a>` : ""}</form>
      ${r.items.length ? h`<div class="table-wrap"><table class="list"><thead><tr><th>Published</th><th>Notice</th><th>Category</th><th>State</th></tr></thead><tbody>${r.items.map((i) => h`<tr><td class="nowrap num">${i.published ? fmtDay(i.published) : "not shown"}</td>
        <td><a href="${safeUrl(i.url)}" target="_blank" rel="noopener noreferrer">${i.title}</a><div class="muted small">${[i.reference, i.source].filter(Boolean).join(". ")}</div>${i.excerpt ? h`<div class="small excerpt">In the transcript: ${i.excerpt}</div>` : ""}
          ${isVideo(i.url) && (edit || i.transcript) ? h`<button class="btn sm ghost text" data-text="${i.id}">${icon("video")}${i.transcript ? "Read the transcript" : "Add the transcript"}</button>` : ""}</td>
        <td>${edit ? h`<select class="sm" data-move="${i.id}" aria-label="Category of ${i.title}">${options(names(), i.category)}</select>` : i.category}${i.moved_from ? h`<div class="muted small">moved from ${i.moved_from}</div>` : ""}</td>
        <td>${i.digest_id ? h`<a href="#/digest/${i.digest_id}">${badge(i.state)}</a>` : badge(i.state)}</td></tr>`)}</tbody></table></div>
      <div class="pager"><span class="muted num">${from + 1} to ${from + r.items.length} of ${r.total}</span><span class="actions"><button class="btn sm ghost" data-page="${page - 1}" ${raw(page ? "" : "disabled")}>Newer</button><button class="btn sm ghost" data-page="${page + 1}" ${raw(from + r.items.length < r.total ? "" : "disabled")}>Older</button></span></div>`
        : h`<div class="block"><p>${filtered ? "No notice matches these filters. A notice without a date never matches a period." : "Nothing on record yet. Read the portals from the dashboard first."}</p></div>`}`,
    wire: () => {
      on("[data-chip]", "click", (b) => to({ category: b.dataset.chip }));
      on("[data-page]", "click", (b) => to({ page: +b.dataset.page > 0 ? b.dataset.page : "" }));
      $("#nf").onsubmit = (e) => { e.preventDefault(); to(Object.fromEntries(new FormData(e.target))); };
      on("[data-move]", "change", async (x) => { await act(() => api(`/notices/${x.dataset.move}/category`, { body: { name: x.value } }), (v) => `Moved to ${v.category}`); reload(); });
      on("[data-text]", "click", (b) => transcriptBox(+b.dataset.text));
    },
  };
}
/** The transcript of a video: read, paste, and pick a passage for the open draft. */
async function transcriptBox(id, digestId = "") {
  const t = await act(() => api(`/notices/${id}/transcript`));
  if (!t) return;
  const edit = canPrepare();
  const saved = await modal({ title: t.title, wide: true, ok: edit ? "Save transcript" : "", cancel: "Close", body: h`
      ${edit && !t.text ? h`<ol class="muted"><li><a href="${safeUrl(t.url)}" target="_blank" rel="noopener noreferrer">Open the video</a> and unfold its description.</li><li>Press Show transcript, click into the list and copy all of it.</li><li>Paste it here. The time stamps may stay.</li></ol>`
        : h`<p class="muted">${t.source}. ${t.added_by ? `Stored by ${t.added_by} on ${fmt(t.added_at)}.` : ""} <a href="${safeUrl(t.url)}" target="_blank" rel="noopener noreferrer">Open the video</a></p>`}
      <label for="tx">Transcript</label><textarea id="tx" name="text" rows="14" ${raw(edit ? "" : "readonly")}>${t.text || ""}</textarea>
      ${digestId && edit ? h`<p class="hint">To quote the video in the digest, save the transcript, select a passage of up to 700 characters and press the button. Clients see it word for word, marked as a quotation.</p>
        <button type="button" class="btn sm tertiary" id="tx-q">Quote the selected passage</button>` : ""}`,
    ready: (d) => { $("#tx-q", d)?.addEventListener("click", async () => {
      const x = $("#tx", d), quote = x.value.slice(x.selectionStart, x.selectionEnd);
      if (!quote.trim()) return put($(".problem", d), notice("warn", "Select the passage in the transcript first."));
      try { await api(`/digests/${digestId}/items/${id}`, { body: { quote } }); d.close(); toast("Quotation added"); reload(); } catch (e) { put($(".problem", d), notice("bad", e.message)); }
    }); },
    submit: edit ? (v) => api(`/notices/${id}/transcript`, { body: v }) : undefined });
  if (saved) { toast(saved.text ? "Transcript saved" : "Transcript removed"); reload(); }
}

// ---------- categories ----------------------------------------------------------------------
async function categoriesView(bg) {
  const list = await loadCategories(bg), edit = canPrepare();
  return {
    html: h`${head("Categories", "The sections of the email, in this order, and the filters on every page. Each source belongs to one; a single notice can be moved to another.", edit ? h`<button class="btn primary" id="cat-add">Add a category ${icon("add")}</button>` : "")}
      <div class="table-wrap"><table class="list"><thead><tr><th>Category</th><th class="r">Sources</th><th class="r">Notices</th>${edit ? h`<th></th>` : ""}</tr></thead><tbody>${list.map((c, i) => h`<tr><td>${c.name}${c.sources ? "" : h`<div class="muted small">No source yet</div>`}</td>
        <td class="r num">${c.sources}</td><td class="r num"><a href="#/notices?${new URLSearchParams({ category: c.name })}">${c.notices}</a></td>
        ${edit ? h`<td class="r nowrap"><button class="btn sm ghost" data-shift="${i}" data-by="-1" aria-label="Move ${c.name} up" ${raw(i ? "" : "disabled")}>${icon("up")}</button><button class="btn sm ghost" data-shift="${i}" data-by="1" aria-label="Move ${c.name} down" ${raw(i < list.length - 1 ? "" : "disabled")}>${icon("down")}</button>
          <button class="btn sm ghost" data-rename="${c.name}">Rename</button>${is("admin") ? h`<button class="btn sm danger-ghost" data-remove="${c.name}">Remove</button>` : ""}</td>` : ""}</tr>`)}</tbody></table></div>`,
    wire: () => {
      $("#cat-add")?.addEventListener("click", async () => {
        const r = await modal({ title: "Add a category", ok: "Add category", body: h`<label for="cn">Name</label><input id="cn" name="name" required minlength="2" maxlength="40" placeholder="Labour Laws"><p class="hint">It becomes a section of the email as soon as a source or notice belongs to it.</p>`, submit: (v) => api("/categories", { body: v }) });
        if (r) { toast(`${r.name} added`); reload(); }
      });
      on("[data-rename]", "click", async (b) => {
        const from = b.dataset.rename;
        if (await modal({ title: `Rename ${from}`, ok: "Rename", body: h`<label for="cn">New name</label><input id="cn" name="to" required minlength="2" maxlength="40" value="${from}"><p class="hint">Sources, notices and the open draft follow. Digests already sent for review keep the old name.</p>`, submit: (v) => api("/categories/rename", { body: { from, to: v.to } }) })) { toast("Renamed"); reload(); }
      });
      on("[data-remove]", "click", async (b) => { if ((await confirmBox(`Remove ${b.dataset.remove}?`, "Only a category that no source and no moved notice uses can be removed.", "Remove", true)) && (await act(() => api("/categories/remove", { body: { name: b.dataset.remove } }), "Category removed"))) reload(); });
      on("[data-shift]", "click", async (b) => { const n = names(), i = +b.dataset.shift, j = i + +b.dataset.by; [n[i], n[j]] = [n[j], n[i]]; if (await act(() => api("/categories/order", { body: { names: n } }))) { await reload(); $(`[data-shift="${j}"][data-by="${b.dataset.by}"]`, view())?.focus(); } });
    },
  };
}

// ---------- digests ------------------------------------------------------------------------
async function digests() {
  const list = await api("/digests");
  return {
    html: h`${head("Digests", "Every draft and what happened to it.", canPrepare() ? h`<button class="btn tertiary" id="compile">Compile from stored items</button>` : "")}
      ${list.length ? h`<div class="table-wrap"><table class="list"><thead><tr><th>Created</th><th>Subject</th><th class="r">Items</th><th>Status</th><th>Decided by</th></tr></thead><tbody>
        ${list.map((d) => h`<tr><td class="nowrap num">${fmt(d.created_at)}</td><td><a href="#/digest/${d.id}">${d.subject}</a>${d.revision > 1 ? h` <span class="tag">revision ${d.revision}</span>` : ""}</td>
          <td class="r num">${d.included} of ${d.total}</td><td>${badge(d.status)}</td><td>${d.decided_by || ""}</td></tr>`)}</tbody></table></div>`
        : h`<div class="block"><p>No digests yet. Go to the <a href="#/">dashboard</a> and read the portals to make the first one.</p></div>`}`,
    wire: () => $("#compile")?.addEventListener("click", async () => { const d = await act(() => api("/digests/compile", { body: {} }), "Draft compiled"); if (d) location.hash = "#/digest/" + d.id; }),
  };
}

let audience = "client", section = "";
async function digest(bg, id) {
  const [d] = await Promise.all([api("/digests/" + id), loadCategories(bg)]), s = d.status, draft = s === "Draft" && canPrepare(), p = d.payload;
  const bad = p.coverage.filter((c) => !["ok", "checked"].includes(c.status));
  const own = d.submitted_by === me.username;
  const btn = (k, label, cls = "tertiary", ic = "") => h`<button class="btn ${cls}" data-do="${k}">${label}${ic ? icon(ic) : ""}</button>`;
  const acts = [];
  if (draft) acts.push(btn("additem", "Add an item", "tertiary", "add"), btn("submit", "Send for review", "primary", "send"));
  if (s === "PendingReview") {
    if (canPrepare()) acts.push(btn("recall", "Recall to draft", "ghost"), btn("resend", "Resend review links", "ghost"));
    if (canDecide()) acts.push(btn("reject", "Reject", "danger"), btn("approve", "Approve", "primary", "tick"));
  }
  if (s === "Approved") acts.push(btn("forwarded", "Reviewer forwarded it", "ghost"), btn("release", "Release to clients", "primary", "send"));
  if (s === "Rejected" && canPrepare()) acts.push(btn("revise", "Prepare a revision", "primary", "edit"));
  const note = {
    Draft: notice("", canPrepare() ? "Nothing has been emailed. Each change gives the draft a new version." : "The office is still preparing this draft."),
    PendingReview: notice("warn", h`Sent for review by ${d.submitted_by || "the office"} on ${fmt(d.submitted_at)}. The content is locked.${canDecide() && own ? " You sent it, so someone else has to approve it." : ""}`),
    Approved: notice("good", h`Approved by ${d.decided_by} on ${fmt(d.decided_at)}. Clients have not received it yet.${d.decision_note ? h` Comment: ${d.decision_note}` : ""}`),
    Rejected: notice("bad", h`Rejected by ${d.decided_by} on ${fmt(d.decided_at)}. Reason: ${d.decision_note}`),
    Sent: notice("good", h`Released on ${fmt(d.sent_at)}. Approved by ${d.decided_by}.`),
    Superseded: notice("", "Replaced by a newer draft."),
  }[s];
  if (!p.sections.some((x) => x.category === section)) section = "";
  const inSection = Object.fromEntries(p.sections.map((x) => [x.category, x.items.length]));
  const extras = (i) => h`${i.quote ? h`<blockquote>${i.quote}<div class="muted small">Quoted from the video${draft ? h` <button class="btn sm ghost text" data-unquote="${i.item_id}">Take it off</button>` : ""}</div></blockquote>` : ""}
    ${draft || d.transcripts.includes(i.item_id) ? h`<div class="item-acts">${draft ? h`<button class="btn sm ghost text" data-cat="${i.item_id}">Move to another category</button>` : ""}${isVideo(i.url) && (draft || d.transcripts.includes(i.item_id)) ? h`<button class="btn sm ghost text" data-text="${i.item_id}">${icon("video")}${d.transcripts.includes(i.item_id) ? "Transcript" : "Add the transcript"}</button>` : ""}</div>` : ""}`;
  const html = h`${head(d.subject, h`${badge(s)} <span class="small">Revision ${d.revision}. ${d.included} of ${d.total} items included.</span>`, h`<div class="actions">${acts}</div>`, h`<div class="crumb"><a href="#/digests">Digests</a></div>`)}
    ${note}<div class="split"><div>
      <section class="block"><h2>Items</h2><p class="muted small">${draft ? "Untick what should not reach clients. " : ""}Titles are as published.</p>
        ${p.sections.length > 1 ? chips(section, inSection) : ""}
        ${p.sections.length ? p.sections.filter((x) => !section || x.category === section).map((sec) => h`<div class="section-name"><span>${sec.category}</span><span class="num">${sec.items.filter((i) => i.included).length}</span></div><ul class="items">
          ${sec.items.map((i) => h`<li class="${i.included ? "" : "off"}"><input type="checkbox" aria-label="Include: ${i.title}" data-item="${i.item_id}" ${raw(i.included ? "checked" : "")} ${raw(draft ? "" : "disabled")}>
            <div><a href="${safeUrl(i.url)}" target="_blank" rel="noopener noreferrer">${i.title}</a><div class="meta">${[i.published ? fmtDay(i.published) : "date not shown", i.reference, i.source_name].filter(Boolean).join(". ")}</div>${extras(i)}</div></li>`)}</ul>`)
          : h`<p class="muted">No new items in this period.</p>`}</section>
      <section class="block"><h2>Note at the top</h2><p class="muted small">Optional, written by a person, shown above the items.</p>
        <textarea id="note" rows="3" maxlength="4000" aria-label="Note at the top" ${raw(draft ? "" : "disabled")}>${p.editor_note}</textarea>${draft ? h`<div class="actions note-save"><button class="btn sm tertiary" id="save-note">Save note</button></div>` : ""}</section>
      <section class="block"><h2>Portals behind this draft</h2><p class="muted small">${bad.length ? `${plural(bad.length, "portal")} not covered. The reviewer sees this list too.` : "All covered."}</p>
        <table class="list"><tbody>${p.coverage.map((c) => h`<tr><td>${c.source_name}${c.error ? h`<div class="muted small">${c.error}</div>` : ""}</td><td>${badge(c.status)}</td><td class="r num nowrap">${c.new_items} new</td></tr>`)}</tbody></table></section>
      <section class="block"><h2>History</h2><ul class="timeline">${d.audit.map((a) => h`<li><b>${who(a.actor)}</b> ${doing(a.action)} <span class="muted small">${fmt(a.at)}</span><div class="muted small">${a.detail}</div></li>`)}</ul>
        ${d.dispatches.length ? h`<h3>Deliveries</h3><table class="list"><tbody>${d.dispatches.map((x) => h`<tr><td>${x.channel}</td><td>${badge(x.status)}</td><td class="small muted">${x.detail}</td></tr>`)}</tbody></table>` : ""}
        <div class="hash">Version ${d.digest_sha256}</div></section></div>
      <section class="block sticky"><div class="tabs" role="tablist">${[["client", "What clients get"], ["review", "What the reviewer gets"]].map(([k, l]) => h`<button role="tab" data-aud="${k}" aria-selected="${audience === k}" class="${audience === k ? "on" : ""}">${l}</button>`)}</div>
        <iframe class="preview" title="Email preview" sandbox="allow-popups allow-popups-to-escape-sandbox" src="/api/digests/${d.id}/preview?audience=${audience}&amp;v=${d.digest_sha256.slice(0, 8)}"></iframe></section></div>`;

  const report = (r) => { const b = r.failed || []; return b.length ? `${r.delivered.length} delivered, ${b.length} failed: ${b.join("; ")}` : plural(r.delivered.length, "delivery", "deliveries") + " made"; };
  const post = async (path, body, msg) => { if (await act(() => api(`/digests/${id}/${path}`, { body }), msg)) reload(); };
  const decide = async (decision) => {
    const yes = decision === "approve";
    const r = await modal({
      title: yes ? "Approve this digest" : "Reject this digest", ok: yes ? "Approve" : "Reject", danger: !yes,
      body: h`<p>${yes ? `${plural(d.included, "item")} will be released as shown in the preview.${bad.length ? ` ${plural(bad.length, "portal")} could not be covered this week.` : ""}` : "It goes back to the office with your reason."}</p>
        <label for="dn">${yes ? "Comment (optional)" : "Reason"}</label><textarea id="dn" name="note" rows="3" maxlength="4000" ${raw(yes ? "" : "required")}></textarea><p class="hint">Recorded as ${me.name} (${me.username}).</p>`,
      submit: (v) => api(`/digests/${id}/decision`, { body: { decision, digest_sha256: d.digest_sha256, note: v.note } }),
    });
    if (r) { toast(r.next_step, r.release?.failed?.length ? "bad" : "good"); reload(); }
  };
  const steps = {
    submit: () => post("submit", {}, (r) => "Sent for review. " + report(r)),
    resend: () => post("resend-review", {}, (r) => "New links sent. " + report(r)),
    recall: async () => { if (await confirmBox("Recall to draft?", "The review links already emailed stop working.", "Recall")) post("recall", {}, "Recalled to draft"); },
    approve: () => decide("approve"), reject: () => decide("reject"),
    release: async () => { if (await confirmBox("Release to clients?", "Every active client receives this digest now.", "Release")) post("release", {}, (r) => "Released. " + report(r)); },
    forwarded: async () => { if (await confirmBox("Mark as sent?", "Use this only if the reviewer forwarded the email to clients personally.", "Mark as sent")) post("mark-forwarded", {}, "Marked as sent"); },
    revise: async () => { const n = await act(() => api(`/digests/${id}/revise`, { body: {} }), "Revision created"); if (n) location.hash = "#/digest/" + n.id; },
    additem: async () => {
      const r = await modal({ title: "Add an item", ok: "Add to draft", body: h`<p class="muted">Copy the official title and link exactly as published.</p>${categoryList()}
          <div class="grid2"><div><label for="ai-c">Category</label><input id="ai-c" name="category" list="cats" required value="${section}"></div><div><label for="ai-d">Date of issue</label><input id="ai-d" name="published" placeholder="19/12/2026"></div></div>
          <label for="ai-t">Title</label><input id="ai-t" name="title" required minlength="5"><label for="ai-u">Link to the official document</label><input id="ai-u" name="url" type="url" required placeholder="https://">
          <label for="ai-r">Reference number</label><input id="ai-r" name="reference" placeholder="G.S.R. 812(E) or Notification No. 21/2026">`,
        submit: (v) => api(`/digests/${id}/items`, { body: v }) });
      if (r) { toast("Item added"); reload(); }
    },
  };
  return { html, wire: () => {
    on("[data-do]", "click", (b) => steps[b.dataset.do]());
    on("[data-aud]", "click", (b) => { audience = b.dataset.aud; reload(); });
    on("[data-item]", "change", async (cb) => { if (await act(() => api(`/digests/${id}/items/${cb.dataset.item}`, { body: { included: cb.checked } }))) reload(); else cb.checked = !cb.checked; });
    on("[data-chip]", "click", (b) => { section = b.dataset.chip; reload(); });
    on("[data-text]", "click", (b) => transcriptBox(+b.dataset.text, draft ? id : ""));
    on("[data-unquote]", "click", async (b) => { if (await act(() => api(`/digests/${id}/items/${b.dataset.unquote}`, { body: { quote: "" } }), "Quotation removed")) reload(); });
    on("[data-cat]", "click", async (b) => {
      const it = p.sections.flatMap((x) => x.items.map((i) => ({ ...i, category: x.category }))).find((i) => i.item_id === +b.dataset.cat);
      const r = await modal({ title: "Move to another category", ok: "Move", body: h`<p>${it.title}</p><label for="mc">Category</label><select id="mc" name="name">${options(names(), it.category)}</select><p class="hint">Only this notice moves. To move everything from ${it.source_name}, edit the source.</p>`, submit: (v) => api(`/notices/${it.item_id}/category`, { body: v }) });
      if (r) { toast(`Moved to ${r.category}`); reload(); }
    });
    $("#save-note")?.addEventListener("click", () => post("note", { note: $("#note").value }, "Note saved"));
  } };
}

// ---------- hand checks ----------------------------------------------------------------------
async function checksView() {
  const dash = await api("/dashboard"), list = dash.portals.filter((p) => p.kind === "assisted");
  const html = h`${head("Hand checks", "Some portals refuse automated readers, and Digent does not disguise itself to get in. A person looks once a week, and the review email says who checked and when.",
      h`<button class="btn tertiary" id="new-check">Add a portal to check ${icon("add")}</button>`)}
    ${list.length ? list.map((p) => h`<section class="block check-card" data-src="${p.id}"><div class="panel-head"><h2>${p.name}</h2>${p.due ? h`<span class="st warn">${icon("warn")}Due for this period</span>` : h`<span class="st good">${icon("ok")}${p.error}</span>`}</div>
      <div class="how"><div><b>1. Open the page</b><p class="muted">It opens in your own browser, where the portal works normally.</p><a class="btn sm tertiary" href="${safeUrl(p.url)}" target="_blank" rel="noopener noreferrer">Open ${new URL(p.url).hostname} ${icon("launch")}</a></div>
        <div><b>2. Copy the list</b><p class="muted">Select the rows of the table, or press Ctrl+A, then Ctrl+C. Links and dates come along.</p></div>
        <div><b>3. Paste it here</b><p class="muted">Digent picks out the notices. You tick the new ones.</p></div></div>
      <textarea class="paste" data-paste rows="4" aria-label="Paste the copied list for ${p.name}" placeholder="Click here and press Ctrl+V"></textarea>
      <div class="actions gap paste-row"><button class="btn sm ghost" data-file>Use a saved page instead</button><input type="file" accept=".html,.htm,.mhtml,.txt" hidden><button class="btn sm ghost" data-none>Nothing new this week</button></div>
      <div data-out></div></section>`) : h`<div class="block"><p>No portal needs a hand check.</p></div>`}`;
  const wire = () => {
    $("#new-check").onclick = () => editSource({ ...emptySource, kind: "assisted" }, true);
    $$("[data-src]").forEach((card) => {
      const id = card.dataset.src, out = $("[data-out]", card), file = $("input[type=file]", card);
      const read = async (body) => {
        put(out, h`<p class="muted">Reading what you pasted</p>`);
        const r = await act(() => api("/intake/parse", { body: { source_id: id, ...body } }));
        if (!r) return put(out, h``);
        const rows = r.rows;
        if (!rows.length) return put(out, notice("warn", "No notices found in that text. Copy the table itself, or save the page (Ctrl+S) and use the saved file."));
        put(out, h`<h3>${plural(rows.length, "notice")} found. Tick the ones for this week.</h3><div class="table-wrap"><table class="list"><thead><tr><th></th><th>Date</th><th>Title</th><th></th></tr></thead><tbody>
          ${rows.map((x, i) => h`<tr><td><input type="checkbox" data-i="${i}" aria-label="Add: ${x.title}" ${raw(x.recent && !x.known ? "checked" : "")} ${raw(x.known ? "disabled" : "")}></td><td class="nowrap num">${x.published ? fmtDay(x.published) : "none"}</td>
            <td>${x.url === safeUrl(x.url) ? h`<a href="${x.url}" target="_blank" rel="noopener noreferrer">${x.title}</a>` : x.title}<div class="muted small">${x.reference || ""}</div></td><td class="nowrap">${x.known ? badge("history") : x.recent ? h`<span class="tag blue">this period</span>` : ""}</td></tr>`)}</tbody></table></div>
          <button class="btn primary" data-save></button>`);
        const count = () => { const n = $$("[data-i]:checked", out).length; $("[data-save]", out).textContent = n ? `Record the check and add ${plural(n, "notice")}` : "Record the check, nothing new"; };
        $$("[data-i]", out).forEach((c) => (c.onchange = count));
        count();
        $("[data-save]", out).onclick = () => save(rows.length, $$("[data-i]:checked", out).map((c) => rows[+c.dataset.i]));
      };
      const save = async (listed, items) => {
        const r = await act(() => api("/intake/check", { body: { source_id: id, listed, items: items.map(({ title, url, published, reference }) => ({ title, url, published, reference })) } }),
          (x) => `Hand check recorded. ${x.added ? plural(x.added, "notice") + (x.digest_id ? " added to the open draft." : " kept for the next draft.") : "Nothing added."}`);
        if (r) reload();
      };
      $("[data-paste]", card).addEventListener("paste", (e) => {
        const html = e.clipboardData.getData("text/html"), text = e.clipboardData.getData("text/plain");
        if (!html && !text) return;
        e.preventDefault();
        e.target.value = text.slice(0, 600);
        read({ html, text });
      });
      $("[data-paste]", card).addEventListener("change", (e) => { if (e.target.value.trim() && !$("[data-save]", card)) read({ text: e.target.value }); });
      $("[data-file]", card).onclick = () => file.click();
      file.onchange = async () => { const f = file.files[0]; if (!f) return; const t = await f.text(); read(/\.txt$/i.test(f.name) ? { text: t } : { html: t }); };
      $("[data-none]", card).onclick = async () => { if (await confirmBox("Nothing new?", "This records that you opened the portal and found nothing for clients this week.", "Record the check")) save(0, []); };
    });
  };
  return { html, wire };
}

// ---------- sources ------------------------------------------------------------------------------
const emptyJson = { items: "", title: "", date: "", reference: "", url: "", filter: "", ministry: "", office: "" };
const emptySource = { id: "", name: "", category: "", url: "", page_url: "", kind: "html", item_selector: "", link_selector: "", include_pattern: "", exclude_pattern: "", enabled: true, notes: "", json: emptyJson };
const KIND = { rss: "Feed", html: "Web page", json: "Data", egazette: "Gazette", youtube: "YouTube", assisted: "Hand check" };
const slug = (s) => s.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "").slice(0, 50) || "portal";
async function freeId(base) { const all = await api("/sources"); let id = base, n = 2; while (all.some((x) => x.id === id)) id = `${base}-${n++}`; return id; }

let sourceCategory = "";
async function sourcesView(bg) {
  const [all] = await Promise.all([api("/sources", { background: bg }), loadCategories(bg)]), edit = canPrepare(), counts = {};
  all.forEach((s) => (counts[s.category] = (counts[s.category] || 0) + 1));
  if (!counts[sourceCategory]) sourceCategory = "";
  const list = all.filter((s) => !sourceCategory || s.category === sourceCategory);
  return {
    html: h`${head("Sources", "Read on every run. Add any official page that lists notices, and Digent works out how to read it.", edit ? h`<div class="actions"><button class="btn ghost" id="export">Export ${icon("download")}</button>
        ${is("admin") ? h`<button class="btn ghost" id="import">Import ${icon("upload")}</button>` : ""}<button class="btn primary" id="add">Add a source ${icon("add")}</button></div>` : "")}
      <div class="filter-row">${chips(sourceCategory, counts)}</div>
      <div class="table-wrap"><table class="list"><thead><tr><th>Source</th><th>Category</th><th>Type</th><th>Last result</th>${edit ? h`<th></th>` : ""}</tr></thead><tbody>
      ${list.map((s) => h`<tr><td><a href="${safeUrl(s.open_url)}" target="_blank" rel="noopener noreferrer">${s.name}</a>${s.enabled ? "" : h` <span class="tag">off</span>`}<div class="muted small">${s.notes}</div></td><td>${s.category}</td>
        <td><span class="tag ${{ egazette: "purple", assisted: "teal", youtube: "blue" }[s.kind] || ""}">${KIND[s.kind] || s.kind}</span></td>
        <td>${badge(s.last_status || "not_run")}<div class="muted small num">${s.last_run_at ? `${fmt(s.last_run_at)}. ${s.last_found ?? 0} listed, ${s.last_new ?? 0} new` : ""}</div>${s.last_error && !["checked", "needs_check"].includes(s.last_status) ? h`<div class="small ${s.last_status === "ok" ? "muted" : "err-text"}">${s.last_error}</div>` : ""}</td>
        ${edit ? h`<td class="nowrap"><button class="btn sm ghost" data-edit="${s.id}">Edit</button></td>` : ""}</tr>`)}</tbody></table></div>`,
    wire: () => {
      on("[data-chip]", "click", (b) => { sourceCategory = b.dataset.chip; reload(); });
      on("[data-edit]", "click", (b) => editSource(list.find((s) => s.id === b.dataset.edit), false));
      $("#add")?.addEventListener("click", addSource);
      $("#export")?.addEventListener("click", async () => {
        const text = await act(() => api("/sources/export"));
        if (!text) return;
        const a = document.createElement("a");
        a.href = URL.createObjectURL(new Blob([text], { type: "application/toml" }));
        a.download = "digent-sources.toml";
        a.click();
        URL.revokeObjectURL(a.href);
      });
      $("#import")?.addEventListener("click", async () => {
        const r = await modal({ title: "Import sources", ok: "Import", wide: true, body: h`<p class="muted">Choose a file exported from another Digent. Sources with the same ID are updated; nothing is deleted.</p><input type="file" accept=".toml,text/plain" aria-label="Sources file">
            <label for="imp">Contents</label><textarea id="imp" name="text" rows="10" required></textarea>`,
          ready: (d) => { $("input[type=file]", d).onchange = async (e) => { if (e.target.files[0]) $("#imp", d).value = await e.target.files[0].text(); }; },
          submit: (v) => api("/sources/import", { body: v }) });
        if (r) { toast(plural(r.imported.length, "source") + " imported"); reload(); }
      });
    },
  };
}
async function addSource() {
  let next = null;
  await modal({ title: "Add a source", ok: "", body: h`<div class="pick">
      <button type="button" data-k="wizard"><b>A portal page or feed</b><span class="muted">Paste the address; Digent looks at the page and proposes how to read it.</span></button>
      <button type="button" data-k="gazette"><b>A ministry in the Gazette of India</b><span class="muted">Rules and notifications of any ministry or department.</span></button>
      <button type="button" data-k="youtube"><b>A YouTube channel</b><span class="muted">New videos of a channel, under any category. You can add transcripts and quote from them.</span></button>
      <button type="button" data-k="check"><b>A portal to check by hand</b><span class="muted">For sites that refuse automated readers. Digent reminds you every week.</span></button></div>`,
    ready: (d) => $$("[data-k]", d).forEach((b) => (b.onclick = () => { next = b.dataset.k; d.close(); })) });
  if (next === "wizard") portalWizard();
  if (next === "gazette") gazetteForm();
  if (next === "youtube") channelForm();
  if (next === "check") editSource({ ...emptySource, kind: "assisted" }, true);
}
async function channelForm() {
  let found = null;
  const q = await modal({ title: "Follow a YouTube channel", ok: "Find the channel", body: h`<label for="yt">Channel name, @handle or address</label><input id="yt" name="q" required minlength="2" maxlength="200" placeholder="@ReserveBankofIndia or Reserve Bank of India">
      <p class="hint">Digent asks YouTube through Google's official interface. A handle or address is exact; a name lists the nearest matches.</p>`,
    submit: async (v) => { found = await api("/sources/channels", { body: v }); if (!found.length) throw new Error("YouTube knows no such channel. Try the address of the channel's page."); return v; } });
  if (!q) return;
  const r = await modal({ title: "Choose the channel", ok: "Test and save", wide: true, body: h`${categoryList()}
      ${found.map((c, i) => h`<label class="check"><input type="radio" name="pick" value="${i}" ${raw(i ? "" : "checked")}><span><b>${c.title}</b> <span class="muted">${c.handle}</span><br><span class="muted small">${c.about}</span></span></label>`)}
      <p class="hint">Anyone can name a channel after a ministry or a firm. <a href="${safeUrl(found[0].url)}" target="_blank" rel="noopener noreferrer">Look at the first one on YouTube</a> if in doubt.</p>
      <div class="grid2"><div><label for="yc">Category</label><input id="yc" name="category" required list="cats" value="${sourceCategory}" placeholder="Economics"></div><div></div>
      <div><label for="y3">Keep only titles with</label><input id="y3" name="inc" placeholder="optional: budget|GST|policy"></div><div><label for="y4">Leave out titles with</label><input id="y4" name="exc" placeholder="optional: shorts|promo"></div></div>`,
    submit: async (v) => {
      const c = found[+v.pick], s = { ...emptySource, id: await freeId("yt-" + slug(c.handle || c.title)), name: `${c.title} (YouTube)`, category: v.category, url: c.url, kind: "youtube", include_pattern: v.inc.trim(), exclude_pattern: v.exc.trim(), notes: `Added by ${me.name} on ${new Date().toLocaleDateString("en-IN")}.` };
      const t = await api("/sources/test", { body: s });
      if (t.status !== "ok") throw new Error(t.error || "The channel could not be read.");
      await api("/sources", { body: s });
      return { n: t.items.length, name: s.name };
    } });
  if (r) { toast(`${r.name} saved. ${plural(r.n, "video")} listed now.`); reload(); }
}
async function gazetteForm() {
  const ok = await modal({ title: "Follow a ministry in the Gazette", ok: "Test and save", body: h`${categoryList()}<label for="g-m">Ministry, as named on egazette.gov.in</label><input id="g-m" name="ministry" required placeholder="Ministry of Labour and Employment">
      <label for="g-o">Only this department or office (optional)</label><input id="g-o" name="office" placeholder="Central Board of Direct Taxes"><label for="g-c">Category</label><input id="g-c" name="category" list="cats" required>
      <p class="hint">Digent reads this month's and last month's list once to check the name. That takes about ten seconds.</p>`,
    submit: async (v) => {
      const s = { ...emptySource, id: await freeId("gazette-" + slug((v.office || v.ministry).replace(/^ministry of /i, ""))), name: `${v.office || v.ministry} (Gazette of India)`, category: v.category, url: "https://egazette.gov.in/", kind: "egazette", json: { ...emptyJson, ministry: v.ministry.trim(), office: v.office.trim() } };
      const t = await api("/sources/test", { body: s });
      if (t.status !== "ok") throw new Error(t.error || "The Gazette could not be read.");
      await api("/sources", { body: s });
      return { n: t.items.length, name: s.name };
    } });
  if (ok) { toast(`${ok.name} saved. ${plural(ok.n, "notification")} listed now.`); reload(); }
}
async function portalWizard(url = "", msg = "") {
  let found = null;
  const v = await modal({ title: "Add a portal", ok: "Look at this page", body: h`<p class="muted">Paste the address of an official page that lists notifications, circulars or updates. Digent reads it once and shows what it would pick up. Nothing is saved yet.</p>
      ${msg ? notice("warn", msg) : ""}<label for="wz-url">Page address</label><input type="url" id="wz-url" name="url" required placeholder="https://www.example.gov.in/circulars" value="${url}">`,
    submit: async (x) => { found = await api("/sources/detect", { body: { url: x.url.trim() } }); return x; } });
  if (!v || !found) return;
  if (!found.suggestions.length) return portalWizard(v.url, found.advice || "Nothing usable was found on this page.");
  const NAME = { rss: "Feed", json: "Data", html: "List on the page" }, p = found.proposed;
  let pick = 0, adjust = null;
  const sample = () => h`<table class="list"><tbody>${found.suggestions[pick].items.slice(0, 6).map((i) => h`<tr><td class="nowrap num">${i.published ? fmtDay(i.published) : "no date"}</td><td>${i.title}<div class="muted small">${i.reference || ""}</div></td></tr>`)}</tbody></table>`;
  const build = (x) => { const g = found.suggestions[pick]; return { ...emptySource, id: p.id, name: x.name.trim(), category: x.category.trim(), url: g.url, kind: g.kind, item_selector: g.item_selector, json: { ...emptyJson, ...g.json }, include_pattern: x.inc.trim(), exclude_pattern: x.exc.trim(), notes: `Added by ${me.name} on ${new Date().toLocaleDateString("en-IN")}.` }; };
  const r = await modal({ title: "What Digent found", ok: "Save source", wide: true, body: h`${categoryList()}
      ${found.suggestions.map((x, i) => h`<label class="check"><input type="radio" name="pick" value="${i}" ${raw(i ? "" : "checked")}><span><b>${NAME[x.kind]}</b>. ${x.note}</span></label>`)}
      <h3>It would pick up</h3><div id="wz-s">${sample()}</div>
      <div class="grid2"><div><label for="w1">Name</label><input id="w1" name="name" required value="${p.name || ""}"></div><div><label for="w2">Category</label><input id="w2" name="category" required list="cats" value="${p.category}"></div>
      <div><label for="w3">Keep only titles with</label><input id="w3" name="inc" placeholder="optional: circular|notification"></div><div><label for="w4">Leave out titles with</label><input id="w4" name="exc" placeholder="optional: tender|recruitment"></div></div>
      <p class="hint">What is listed now is recorded as history. Only what appears later, or is dated this week, goes into a digest. <button type="button" class="btn sm ghost" id="wz-a">Adjust settings</button></p>`,
    ready: (d) => { $$("[name=pick]", d).forEach((b) => (b.onchange = () => { pick = +b.value; put($("#wz-s", d), sample()); })); $("#wz-a", d).onclick = () => { adjust = build(Object.fromEntries(new FormData($("form", d)))); d.close(); }; },
    submit: async (x) => { const s = build(x); s.id = await freeId(s.id || slug(s.name)); await api("/sources", { body: s }); return s; } });
  if (adjust) return editSource(adjust, true);
  if (r) { toast(`${r.name} saved. It is read on the next run.`); reload(); }
}
async function editSource(s, isNew) {
  const j = { ...emptyJson, ...(s.json || {}) };
  const f = (id, label, val, ph = "", req = "") => h`<div><label for="f-${id}">${label}</label><input id="f-${id}" name="${id}" value="${val}" placeholder="${ph}" ${raw(req)}></div>`;
  const read = async (v) => ({ id: s.id || (await freeId(slug(v.name))), name: v.name.trim(), category: v.category.trim(), url: v.url.trim(), page_url: (v.page || "").trim(), kind: v.kind, item_selector: v.item || "", link_selector: v.link || "", include_pattern: v.inc || "", exclude_pattern: v.exc || "",
    enabled: v.enabled === "on", notes: v.notes.trim(), json: { items: v.jitems || "", title: v.jtitle || "", date: v.jdate || "", reference: v.jref || "", url: v.jurl || "", filter: v.jfilter || "", ministry: v.ministry || "", office: v.office || "" } });
  let gone = false;
  const r = await modal({ title: isNew ? (s.kind === "assisted" ? "Add a portal to check by hand" : "Add a source") : s.name, ok: "Save source", wide: true,
    body: h`${categoryList()}<div class="grid2">${f("name", "Name", s.name, "", "required")}${f("category", "Category", s.category, "", 'required list="cats"')}</div>
      <label for="f-url">Address</label><input type="url" id="f-url" name="url" value="${s.url}" required>
      <div class="grid2"><div><label for="f-kind">Type</label><select id="f-kind" name="kind">${Object.entries(KIND).map(([k, l]) => h`<option value="${k}" ${raw(s.kind === k ? "selected" : "")}>${l}</option>`)}</select></div>
        <div><label class="check kind-check"><input type="checkbox" name="enabled" ${raw(s.enabled ? "checked" : "")}> Use this source</label></div></div>
      <fieldset data-for="rss json"><label for="f-page">Page to open when someone clicks this source</label><input type="url" id="f-page" name="page" value="${s.page_url}" placeholder="optional: the portal's own page with this list"></fieldset>
      <fieldset data-for="egazette"><div class="grid2">${f("ministry", "Ministry", j.ministry)}${f("office", "Only this department or office", j.office)}</div></fieldset>
      <fieldset data-for="html"><div class="grid2">${f("item", "Row selector", s.item_selector, "blank = automatic")}${f("link", "Link selector", s.link_selector, "blank = first link")}</div></fieldset>
      <fieldset data-for="json"><div class="grid2">${f("jitems", "Path to the list", j.items, "blank if the answer is a list")}${f("jdate", "Date field", j.date, "notificationDt")}${f("jtitle", "Title", j.title, "{notificationName}")}${f("jref", "Reference", j.reference, "Notification No. {notificationNo}")}${f("jurl", "Link", j.url, "https://…/{id}")}${f("jfilter", "Only rows where", j.filter, "isActive!=N")}</div></fieldset>
      <fieldset data-for="rss html json egazette youtube"><div class="grid2">${f("inc", "Keep only titles with", s.include_pattern, "optional: circular|notification")}${f("exc", "Leave out titles with", s.exclude_pattern, "optional: tender|recruitment")}</div></fieldset>
      <label for="f-notes">Notes</label><input id="f-notes" name="notes" value="${s.notes}">
      <div class="actions gap paste-row"><button type="button" class="btn sm tertiary" id="f-test">Test without saving</button>${!isNew && is("admin") ? h`<button type="button" class="btn sm danger-ghost" id="f-del">Delete this source</button>` : ""}</div><div id="f-out"></div>`,
    ready: (d) => {
      const kinds = () => { const k = $("#f-kind", d).value; $$("[data-for]", d).forEach((x) => (x.hidden = !x.dataset.for.split(" ").includes(k))); $("#f-test", d).hidden = k === "assisted"; };
      $("#f-kind", d).onchange = kinds;
      kinds();
      $("#f-test", d).onclick = async () => {
        const out = $("#f-out", d);
        put(out, h`<p class="muted">Reading the portal</p>`);
        try {
          const t = await api("/sources/test", { body: await read(Object.fromEntries(new FormData($("form", d)))) });
          put(out, h`<h3>${badge(t.status)} ${plural(t.items.length, "item")} in ${(t.duration_ms / 1000).toFixed(1)} s</h3>${t.error ? notice("warn", t.error) : ""}
            <table class="list"><tbody>${[...t.items].sort((a, b) => (b.published || "").localeCompare(a.published || "")).slice(0, 20).map((i) => h`<tr><td class="nowrap num">${i.published ? fmtDay(i.published) : "no date"}</td><td><a href="${safeUrl(i.url)}" target="_blank" rel="noopener noreferrer">${i.title}</a><div class="muted small">${i.reference || ""}</div></td></tr>`)}</tbody></table>`);
        } catch (e) { put(out, notice("bad", e.message)); }
      };
      $("#f-del", d)?.addEventListener("click", async () => {
        if (!(await confirmBox(`Delete ${s.name}?`, "Its stored items go too. Digests that were already compiled keep them.", "Delete", true))) return;
        if (await act(() => api("/sources/" + encodeURIComponent(s.id), { method: "DELETE" }), "Source deleted")) { gone = true; d.close(); }
      });
    },
    submit: async (v) => { await api("/sources", { body: await read(v) }); } });
  if (r) toast("Source saved");
  if (r || gone) reload();
}

// ---------- recipients -----------------------------------------------------------------------------
async function recipientsView() {
  const list = await api("/recipients");
  const block = (role, title, help, edit) => {
    const rows = list.filter((r) => r.role === role);
    return h`<section class="block"><h2>${title}</h2><p class="muted small">${help}</p>${rows.length ? h`<table class="list"><tbody>${rows.map((r) => h`<tr><td>${r.name ? h`${r.name}<div class="muted small">${r.email}</div>` : r.email}</td><td>${badge(r.active ? "active" : "paused")}</td>
        ${edit ? h`<td class="r nowrap"><button class="btn sm ghost" data-toggle="${r.id}" data-active="${r.active ? 0 : 1}">${r.active ? "Pause" : "Activate"}</button><button class="btn sm danger-ghost" data-del="${r.id}" data-mail="${r.email}">Remove</button></td>` : ""}</tr>`)}</tbody></table>` : h`<p>None yet.</p>`}
      ${edit ? h`<label for="add-${role}">Add addresses, one per line</label><textarea id="add-${role}" rows="3" placeholder="Name &lt;name@firm.in&gt;"></textarea><div class="actions note-save"><button class="btn sm tertiary" data-add="${role}">Add</button></div>` : ""}</section>`;
  };
  return {
    html: h`${head("Recipients", "Who reviews the draft by email, and who receives it after approval.")}<div class="cols">
      ${block("senior", "Senior reviewers", `Each gets a review email with a personal link that works once. ${is("admin") ? "The first decision counts." : "Only an admin can change this list."}`, is("admin"))}
      ${block("client", "Clients", "They receive a digest only after it is approved.", canPrepare())}</div>`,
    wire: () => {
      on("[data-add]", "click", async (b) => { if (await act(() => api("/recipients", { body: { role: b.dataset.add, text: $("#add-" + b.dataset.add).value } }), (r) => `${r.added.length} added${r.skipped.length ? ". Skipped: " + r.skipped.join(", ") : ""}`)) reload(); });
      on("[data-toggle]", "click", async (b) => { if (await act(() => api("/recipients/" + b.dataset.toggle, { body: { active: b.dataset.active === "1" } }))) reload(); });
      on("[data-del]", "click", async (b) => { if ((await confirmBox("Remove this address?", b.dataset.mail, "Remove", true)) && (await act(() => api("/recipients/" + b.dataset.del, { method: "DELETE" }), "Removed"))) reload(); });
    },
  };
}

// ---------- audit --------------------------------------------------------------------------------------
async function auditView() {
  const [rows, v] = await Promise.all([api("/audit"), api("/audit/verify")]);
  return { html: h`${head("Audit log", "Entries can be added but not changed. Each carries a hash of the one before it.")}
    ${v.intact ? notice("good", `Checked just now: ${plural(v.checked, "entry", "entries")} unbroken.${v.unhashed ? ` ${v.unhashed} older ones from before version 2 carry no hash.` : ""}`) : notice("bad", `The log was changed outside Digent, first at entry ${v.first_broken_id}. Compare it with a backup.`)}
    <div class="table-wrap"><table class="list"><thead><tr><th>When</th><th>Who</th><th>What</th><th>Detail</th></tr></thead><tbody>${rows.map((a) => h`<tr><td class="nowrap num">${fmt(a.at)}</td><td>${who(a.actor)}</td>
      <td>${a.digest_id ? h`<a href="#/digest/${a.digest_id}">${doing(a.action)}</a>` : doing(a.action)}</td><td class="small muted">${a.detail}</td></tr>`)}</tbody></table></div>` };
}

// ---------- users ----------------------------------------------------------------------------------------
const ROLES = { admin: ["Admin", "Everything, including users and settings"], reviewer: ["Reviewer", "Reads the draft, approves or rejects, sees the audit log"], worker: ["Worker", "Reads portals, edits the draft, records hand checks, sends for review"] };
const rolePick = (cur) => Object.entries(ROLES).map(([k, [l, d]]) => h`<label class="check"><input type="radio" name="role" value="${k}" required ${raw(cur === k ? "checked" : "")}><span><b>${l}</b><br><span class="muted small">${d}</span></span></label>`);
async function usersView() {
  const list = await api("/users"), st = await api("/status"), c = st.config;
  return {
    html: h`${head("Users", "Each person signs in as themselves, and the audit log uses that name.", h`<button class="btn primary" id="add-user">Add a user ${icon("add")}</button>`)}
      <div class="table-wrap"><table class="list"><thead><tr><th>Name</th><th>Role</th><th>Status</th><th>Last sign-in</th><th></th></tr></thead><tbody>${list.map((u) => h`<tr><td>${u.name}<div class="muted small">${u.username}${u.email ? `, ${u.email}` : ""}</div></td>
        <td><span class="tag ${{ admin: "purple", reviewer: "blue", worker: "teal" }[u.role]}">${ROLES[u.role][0]}</span></td><td>${badge(u.active ? "active" : "disabled")}${u.must_change_password && u.active ? h`<div class="muted small">has a temporary password</div>` : ""}</td><td class="num">${u.last_login_at ? fmt(u.last_login_at) : "never"}</td>
        <td class="r nowrap"><button class="btn sm ghost" data-edit="${u.id}">Edit</button><button class="btn sm ghost" data-pw="${u.id}">Set password</button></td></tr>`)}</tbody></table></div>
      <div class="cols"><section class="block"><h2>What each role can do</h2><table class="list"><tbody>${Object.values(ROLES).map(([l, d]) => h`<tr><td>${l}</td><td>${d}</td></tr>`)}</tbody></table></section>
      <section class="block"><h2>Second person</h2><p class="muted small">Whoever sends a digest for review cannot approve it. Switch this off only if one person runs the whole office.</p>
        <button class="toggle" id="second" role="switch" aria-checked="${c.second_person}"><span class="track"></span>${c.second_person ? "On" : "Off"}</button></section></div>`,
    wire: () => {
      $("#add-user").onclick = async () => {
        const r = await modal({ title: "Add a user", ok: "Add user", body: h`<label for="n">Name</label><input id="n" name="name" required maxlength="80"><div class="grid2"><div><label for="un">User name</label><input id="un" name="username" required autocomplete="off" autocapitalize="none" spellcheck="false"></div><div><label for="em">Email (optional)</label><input id="em" name="email" type="email" autocomplete="off"></div></div>
            <div class="label">Role</div>${rolePick("worker")}<label for="pw">Temporary password</label><input id="pw" name="password" required minlength="12" autocomplete="off" spellcheck="false"><p class="hint">At least 12 characters. Tell it to the person yourself; they choose their own at the first sign-in.</p>`,
          submit: (v) => api("/users", { body: v }) });
        if (r) { toast(`${r.name} added`); reload(); }
      };
      on("[data-edit]", "click", async (b) => {
        const u = list.find((x) => x.id === +b.dataset.edit);
        const r = await modal({ title: u.name, body: h`<label for="n">Name</label><input id="n" name="name" required value="${u.name}" maxlength="80"><label for="em">Email</label><input id="em" name="email" type="email" value="${u.email}"><div class="label">Role</div>${rolePick(u.role)}
            <label class="check"><input type="checkbox" name="active" ${raw(u.active ? "checked" : "")}> May sign in</label><p class="hint">Users are switched off, not deleted, so the audit log stays readable. A changed role signs the person out.</p>`,
          submit: (v) => api("/users/" + u.id, { body: { name: v.name, email: v.email, role: v.role, active: v.active === "on" } }) });
        if (r) { toast("Saved"); if (u.username === me.username) boot(); else reload(); }
      });
      on("[data-pw]", "click", async (b) => {
        const u = list.find((x) => x.id === +b.dataset.pw);
        const r = await modal({ title: `Set a password for ${u.name}`, ok: "Set password", body: h`<label for="pw">Temporary password</label><input id="pw" name="password" required minlength="12" autocomplete="off" spellcheck="false"><p class="hint">They are signed out everywhere and choose their own at the next sign-in.</p>`, submit: (v) => api(`/users/${u.id}/password`, { body: v }) });
        if (r) { toast("Password set"); if (u.username === me.username) boot(); else reload(); }
      });
      $("#second").onclick = async () => {
        const next = !c.second_person;
        if (!next && !(await confirmBox("Switch the rule off?", "One person can then prepare, approve and release a digest alone. The change is recorded in the audit log.", "Switch off", true))) return;
        if (await act(() => api("/settings/security", { body: { second_person: next } }), next ? "Second person required" : "Second person not required")) reload();
      };
    },
  };
}

// ---------- settings -----------------------------------------------------------------------------------------
async function settingsView() {
  const admin = is("admin");
  const [s, runs] = admin ? await Promise.all([api("/status"), api("/runs")]) : [null, []];
  const c = s?.config, yes = (b) => badge(b ? "on" : "off");
  const row = (k, v) => h`<tr><td>${k}</td><td>${v}</td></tr>`;
  return {
    html: h`${head("Settings", admin ? h`The office's settings are in <code>digent.toml</code> and environment variables. Edit them there and restart Digent.` : "")}
      <section class="block"><h2>On this PC</h2><div class="grid2"><div><label for="font">Typeface</label><select id="font"><option value="">Open Sans with Montserrat headings</option><option value="open-sans">Open Sans</option><option value="montserrat">Montserrat</option><option value="roboto">Roboto</option><option value="arial">Arial</option></select></div>
        <div><label for="th">Theme</label><select id="th"><option value="light">Light</option><option value="dark">Dark</option></select></div></div></section>
      ${admin ? h`<div class="cols"><section class="block"><h2>Workflow</h2><table class="list kv"><tbody>
          ${row("Schedule", c.schedule.enabled ? h`<code>${c.schedule.cron}</code> ${c.schedule.timezone}<div class="muted small">Next: ${s.next_run || "none"}</div>` : "off")}
          ${row("After a scheduled run", c.schedule.auto_submit ? "the draft goes to the reviewers by itself" : "the draft waits for the office")}
          ${row("On approval", { send: "clients receive it at once", hold: "the office releases it", record_only: "the reviewer forwards it" }[c.on_approval])}
          ${row("Client delivery", { email: "Digent emails each client", power_automate: "Power Automate sends it", both: "Digent and Power Automate" }[c.client_channel])}
          ${row("Period covered", `last ${c.lookback_days} days`)}</tbody></table></section>
        <section class="block"><h2>Delivery</h2><table class="list kv"><tbody>${row("Mail", h`${c.mail}<div class="muted small">From ${c.mail_from}</div>`)}${row("SMTP password", yes(c.smtp_password_set))}${row("Power Automate webhook", yes(c.power_automate_webhook))}${row("Power Automate folder", c.power_automate_folder || "none")}
          ${row("Google Drive", h`${yes(c.drive_url_set)}${c.drive_url_set && !c.drive_secret_set ? h`<div class="small err-text">DIGENT_GAS_SECRET is missing, so the script refuses every call.</div>` : ""}`)}</tbody></table>
          <label for="tt">Send a test email to</label><div class="inline"><input id="tt" type="email" placeholder="you@firm.in"><button class="btn sm tertiary" id="tm">Send</button></div></section>
        <section class="block"><h2>Security</h2><table class="list kv"><tbody>${row("Listens on", h`<code>${c.bind}</code>`)}${row("Review links start with", h`<code>${c.public_url}</code>`)}${row("Encrypted in transit", c.https ? "yes, public address is https" : "no; fine on this PC, use a reverse proxy with https on a network")}
          ${row("Signed out after", `${c.session_idle_minutes} idle minutes, or ${c.session_hours} hours`)}${row("Review link valid for", `${c.review_link_valid_hours} hours, once`)}${row("Automation key", yes(c.api_key_required))}${row("YouTube key", h`${yes(c.youtube_key_set)} <a class="small" href="#/help/youtube">how</a>`)}${row("AI assistants (MCP)", h`${yes(c.mcp_on)}${c.mcp_on ? h`<div class="muted small">They can read${c.mcp_may_start_reading ? " and start a reading" : ""}, never approve or send.</div>` : ""} <a class="small" href="#/help/mcp">how</a>`)}${row("Office-network addresses as sources", c.allow_private_hosts ? "allowed" : "refused")}${row("Second person for approval", h`${c.second_person ? "required" : "not required"} (<a href="#/users">change</a>)`)}${row("Data folder", h`<code>${c.data_dir}</code>`)}</tbody></table></section>
        <section class="block"><h2>Recent runs</h2><table class="list"><thead><tr><th>Started</th><th>By</th><th class="r">Read</th><th class="r">New</th></tr></thead><tbody>${runs.slice(0, 12).map((r) => h`<tr><td class="num">${fmt(r.started_at)}${r.error ? h`<div class="small err-text">${r.error}</div>` : ""}</td><td>${r.trigger.replace("manual:", "")}</td><td class="r num">${r.sources_ok} of ${r.sources_ok + r.sources_failed}</td><td class="r num">${r.new_items}</td></tr>`)}</tbody></table></section></div>` : ""}`,
    wire: () => {
      const root = document.documentElement, f = $("#font"), t = $("#th");
      f.value = localStorage.getItem("digent.font") || "";
      f.onchange = () => { if (f.value) { localStorage.setItem("digent.font", f.value); root.dataset.font = f.value; } else { localStorage.removeItem("digent.font"); delete root.dataset.font; } };
      t.value = root.dataset.theme;
      t.onchange = () => { if (t.value !== root.dataset.theme) $("#theme").click(); };
      $("#tm")?.addEventListener("click", () => act(() => api("/mail/test", { body: { to: $("#tt").value } }), (r) => r.result));
    },
  };
}

// ---------- help -----------------------------------------------------------------------------------------------
async function helpView(bg, topic) {
  const t = HELP.find((x) => x.id === topic) || HELP[0];
  return { html: h`${head("Help", "")}<div class="help"><nav aria-label="Help topics">${HELP.map((x) => h`<a href="#/help/${x.id}" class="${x === t ? "active" : ""}">${x.title}</a>`)}</nav><article><h2>${t.title}</h2>${raw(t.html)}</article></div>` };
}

boot();
