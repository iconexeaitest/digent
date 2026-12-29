// Digent operator UI. Plain JavaScript, no build step, no external requests.
"use strict";

// ---------- helpers ----------------------------------------------------------
const view = document.getElementById("view");
const RAW = Symbol("raw");
const raw = (s) => ({ [RAW]: String(s) });
const esc = (v) =>
  String(v ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
function h(strings, ...vals) {
  let out = "";
  strings.forEach((s, i) => {
    out += s;
    if (i < vals.length) {
      const v = vals[i];
      if (Array.isArray(v)) out += v.map((x) => (x && x[RAW] !== undefined ? x[RAW] : esc(x))).join("");
      else out += v && v[RAW] !== undefined ? v[RAW] : esc(v);
    }
  });
  return raw(out);
}
const render = (frag) => { view.innerHTML = frag[RAW]; };

function toast(msg, isErr) {
  const box = document.getElementById("toast");
  const el = document.createElement("div");
  el.className = "t" + (isErr ? " err" : "");
  el.textContent = msg;
  box.appendChild(el);
  setTimeout(() => el.remove(), isErr ? 9000 : 4500);
}

const actorName = () => localStorage.getItem("digent.actor") || "Operator";
document.getElementById("who-btn").textContent = actorName();
document.getElementById("who-btn").onclick = () => {
  const n = prompt("Your name (recorded in the audit log):", actorName());
  if (n && n.trim()) {
    localStorage.setItem("digent.actor", n.trim());
    document.getElementById("who-btn").textContent = n.trim();
  }
};

async function api(path, opts = {}) {
  const headers = { "X-Actor": actorName() };
  const key = localStorage.getItem("digent.key");
  if (key) headers["X-Api-Key"] = key;
  if (opts.body !== undefined) headers["Content-Type"] = "application/json";
  const res = await fetch("/api" + path, {
    method: opts.method || (opts.body !== undefined ? "POST" : "GET"),
    headers,
    body: opts.body !== undefined ? JSON.stringify(opts.body) : undefined,
  });
  if (res.status === 401) {
    const k = prompt("This Digent server needs its API key (DIGENT_API_KEY):");
    if (k) { localStorage.setItem("digent.key", k.trim()); return api(path, opts); }
    throw new Error("API key required");
  }
  const ct = res.headers.get("content-type") || "";
  const data = ct.includes("json") ? await res.json() : await res.text();
  if (!res.ok) throw new Error((data && data.error) || res.statusText);
  return data;
}

async function act(fn, okMsg) {
  try {
    const r = await fn();
    if (okMsg) toast(typeof okMsg === "function" ? okMsg(r) : okMsg);
    return r;
  } catch (e) {
    toast(e.message, true);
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
// Status = a muted dot and a word. Colour only where the state must be read at a glance.
const STATUS = {
  Draft: ["Draft", "warn"], PendingReview: ["Awaiting senior", "warn"], Approved: ["Approved", "good"], Rejected: ["Rejected", "bad"],
  Sent: ["Sent", "good"], Superseded: ["Superseded", "plain"],
  ok: ["Read", "good"], empty: ["Nothing matched", "warn"], blocked: ["Blocked", "bad"], js_only: ["Needs a browser", "bad"],
  error: ["Error", "bad"], failed: ["Failed", "bad"], not_run: ["Not checked", "bad"],
  new: ["New", "info"], history: ["History", "plain"], approved: ["Sent in a digest", "good"],
  on: ["Set", "good"], off: ["Not set", "plain"], active: ["Active", "good"], paused: ["Paused", "plain"], disabled: ["Off", "plain"],
};
const badge = (s) => { const [w, c] = STATUS[s] || [s, "plain"]; return h`<span class="st ${c}">${w}</span>`; };

// ---------- router -----------------------------------------------------------
const routes = [
  [/^#?\/?$/, home, "home"],
  [/^#\/ask(?:\?q=(.*))?$/, askView, "ask"],
  [/^#\/digests$/, digests, "digests"],
  [/^#\/digest\/([\w-]+)$/, digest, "digests"],
  [/^#\/sources$/, sourcesView, "sources"],
  [/^#\/recipients$/, recipientsView, "recipients"],
  [/^#\/audit$/, auditView, "audit"],
  [/^#\/settings$/, settingsView, "settings"],
];
let pollTimer = null;
async function route() {
  clearTimeout(pollTimer);
  const hash = location.hash || "#/";
  for (const [re, fn, nav] of routes) {
    const m = hash.match(re);
    if (m) {
      document.querySelectorAll("#nav a").forEach((a) => a.classList.toggle("active", a.dataset.route === nav));
      if (nav !== "ask") document.getElementById("ask-input").value = "";
      try { await fn(...m.slice(1)); } catch (e) { render(h`<div class="notice bad">${e.message}</div>`); }
      view.focus({ preventScroll: true });
      return;
    }
  }
  render(h`<p>Page not found. <a href="#/">Back</a></p>`);
}
window.addEventListener("hashchange", route);

// ---------- this week ----------------------------------------------------------
async function home() {
  const s = await api("/status");
  const d = s.current_digest;
  const st = d ? d.status : null;
  const lr = s.last_run;
  const stage = (n, cls, title, sub) => h`<div class="stage ${cls}"><div class="n">${n}</div><div class="t">${title}</div><div class="s">${sub}</div></div>`;
  const fetched = lr && lr.status !== "running";
  const stages = [
    stage(1, s.running ? "now" : fetched ? "done" : "now", "Portals read",
      s.running ? "Running now" : lr ? `${fmt(lr.started_at)}. ${lr.sources_ok} read, ${lr.sources_failed} not read` : "Not run yet"),
    stage(2, d ? "done" : "", "Draft compiled", d ? `${d.included} of ${d.total} items included` : "Waits for a run"),
    stage(3, st === "PendingReview" ? "now" : ["Approved", "Sent", "Rejected"].includes(st) ? "done" : "",
      "Senior review", st === "PendingReview" ? "Review email sent" : st === "Rejected" ? `Rejected by ${d.decided_by}` :
        ["Approved", "Sent"].includes(st) ? `Approved by ${d.decided_by}` : "Not sent for review"),
    stage(4, st === "Sent" ? "done" : st === "Approved" ? "now" : "", "Released to clients",
      st === "Sent" ? fmt(d.sent_at) : st === "Approved" ? "Approved, not released" : "Only after approval"),
  ];

  let next = "";
  if (s.running) next = h`<p class="muted">Reading portals. This page refreshes itself.</p>`;
  else if (!d) next = h`<p>Read the portals to make the first draft. Nothing is emailed until you send it for review.</p>`;
  else if (st === "Draft") next = h`<p>A draft is ready. Untick what clients do not need, add any MCA or CBDT items by hand, then send it to the senior.</p>`;
  else if (st === "PendingReview") next = h`<p>Waiting for the senior. They can decide from the email or here.</p>`;
  else if (st === "Rejected") next = h`<p>The senior rejected this draft. Open it for the reason and prepare a revision.</p>`;
  else if (st === "Approved") next = h`<p>Approved. Release it to clients when ready.</p>`;
  else if (st === "Sent") next = h`<p class="muted">This week's digest has gone out.</p>`;

  const warn = [];
  if (!s.counts.seniors) warn.push(h`<li>No senior reviewer yet. <a href="#/recipients">Add one</a>.</li>`);
  if (!s.counts.clients) warn.push(h`<li>No client addresses yet. <a href="#/recipients">Add them</a>.</li>`);
  if (s.config.mail.includes("file")) warn.push(h`<li>Mail is in file mode: emails are saved in <code>${s.config.data_dir}/mail-outbox</code>, not sent. Set <code>[smtp] transport = "smtp"</code> in digent.toml when ready.</li>`);
  if (s.config.public_url.includes("localhost")) warn.push(h`<li>Review links point at <code>${s.config.public_url}</code>, which opens only on this PC. Set <code>server.public_url</code> if the senior uses another computer.</li>`);

  render(h`
    <div class="page-head"><div><h1>This week</h1>
      <div class="sub">Next scheduled run: ${s.next_run || "schedule off"}</div></div>
      <div class="actions" style="margin:0">
        ${d ? h`<a class="btn" href="#/digest/${d.id}">Open the draft</a>` : ""}
        <button class="btn primary" id="run" ${raw(s.running ? "disabled" : "")}>Read portals now</button>
      </div></div>
    <div class="stages">${stages}</div>
    ${next}
    ${lr && lr.error ? h`<div class="notice"><span class="st bad">Last run failed</span> ${lr.error}</div>` : ""}
    ${warn.length ? h`<section class="block"><h2>Before going live</h2><ul>${warn}</ul></section>` : ""}
    <section class="block"><div class="figures">
        <div class="figure"><b>${s.counts.sources}</b><span>portals tracked</span></div>
        <div class="figure"><b>${s.counts.items}</b><span>items on record</span></div>
        <div class="figure"><b>${s.counts.seniors}</b><span>senior reviewers</span></div>
        <div class="figure"><b>${s.counts.clients}</b><span>client addresses</span></div>
      </div></section>`);

  document.getElementById("run").onclick = async () => {
    if (await act(() => api("/runs", { body: { submit: false } }), "Reading portals")) setTimeout(route, 800);
  };
  if (s.running) pollTimer = setTimeout(route, 2500);
}

// ---------- ask ----------------------------------------------------------------
const askInput = document.getElementById("ask-input");
document.getElementById("ask-bar").onsubmit = (e) => {
  e.preventDefault();
  const q = askInput.value.trim();
  location.hash = "#/ask" + (q ? "?q=" + encodeURIComponent(q) : "");
};
document.addEventListener("keydown", (e) => {
  if (e.key === "/" && !["INPUT", "TEXTAREA", "SELECT"].includes(document.activeElement.tagName) && !document.querySelector("dialog[open]")) {
    e.preventDefault();
    askInput.focus();
  }
});
const EXAMPLES = ["GST notifications last week", "what is pending", "RBI in november", "what is G.S.R.",
  "difference between notification and circular", "why is MCA blocked", "21/2026", "SEBI circulars last month", "how do I approve"];

async function askView(qEnc) {
  const q = qEnc ? decodeURIComponent(qEnc) : "";
  askInput.value = q;
  if (!q) {
    const [miss, kb] = await Promise.all([api("/ask/unanswered"), api("/ask/knowledge")]);
    render(h`<div class="page-head"><div><h1>Ask Digent</h1>
        <div class="sub">Searches every item Digent has read, and answers working questions from its notes. No AI service; nothing leaves this PC.</div></div></div>
      <section class="block"><h2>Try</h2><ul class="examples">${EXAMPLES.map((e) => h`<li><a href="#/ask?q=${encodeURIComponent(e)}">${e}</a></li>`)}</ul></section>
      <section class="block"><h2>Questions it could not answer</h2>
        <p class="muted small">Add an entry for any of these to <code>knowledge.toml</code> in the data folder (${kb.length} entries now). Entries there replace built-in ones with the same id.</p>
        ${miss.length ? h`<table class="list"><thead><tr><th>Asked</th><th>By</th><th>Question</th></tr></thead><tbody>
          ${miss.map((m) => h`<tr><td class="num" style="white-space:nowrap">${fmt(m.at)}</td><td>${m.actor}</td><td>${m.question}</td></tr>`)}</tbody></table>`
          : h`<p class="muted">None so far.</p>`}</section>
      <section class="block"><h2>What it knows</h2><ul class="examples">${kb.map((e) => h`<li><a href="#/ask?q=${encodeURIComponent(e.keywords[0] ? "what is " + e.keywords[0] : e.title)}">${e.title}</a></li>`)}</ul></section>`);
    return;
  }
  const a = await api("/ask", { body: { q } });
  const exp = a.explanation;
  render(h`<div class="page-head"><div><h1>${a.question}</h1></div></div>
    ${a.understood.length ? h`<div class="read-as">Read as: ${a.understood.map((u) => h`<span>${u}</span>`)}</div>` : ""}
    ${a.intent === "status" ? h`<section class="explain"><p>${a.text}</p><p><a href="#/">Open This week</a></p></section>` : ""}
    ${exp ? h`<section class="explain"><h2>${exp.title}</h2><p>${exp.answer.trim()}</p></section>` : ""}
    ${a.intent !== "status" && !(a.intent === "learn" && exp) ? h`<p class="muted" style="margin-top:14px">${a.text}</p>` : ""}
    ${a.results.length ? h`<ul class="hits">${a.results.map((i) => h`<li>
        <a class="title" href="${i.url}" target="_blank" rel="noopener">${i.title}</a>
        ${badge(i.state)}
        <div class="meta">${[i.published ? fmtDay(i.published) : "date not shown", i.reference, i.category, i.source_name].filter(Boolean).join(" · ")}
          ${i.digest_id ? h` · <a href="#/digest/${i.digest_id}">digest</a>` : ""}</div></li>`)}</ul>` : ""}
    ${a.intent === "learn-miss" ? h`<p class="small muted">No note covers this yet. It has been listed under <a href="#/ask">questions it could not answer</a>.</p>` : ""}`);
}

// ---------- digests list -----------------------------------------------------
async function digests() {
  const list = await api("/digests");
  render(h`
    <div class="page-head"><div><h1>Digests</h1><div class="sub">Every draft and what happened to it.</div></div>
      <button class="btn" id="compile">Compile a draft from stored items</button></div>
    ${list.length ? h`<table class="list"><thead><tr><th>Created</th><th>Subject</th><th class="r">Items</th><th>Status</th><th>Decided by</th></tr></thead><tbody>
        ${list.map((d) => h`<tr><td class="num" style="white-space:nowrap">${fmt(d.created_at)}</td><td><a href="#/digest/${d.id}">${d.subject}</a>${d.revision > 1 ? h` <span class="muted small">rev ${d.revision}</span>` : ""}</td>
          <td class="r num">${d.included} / ${d.total}</td><td>${badge(d.status)}</td><td>${d.decided_by || ""}</td></tr>`)}
      </tbody></table>` : h`<p class="muted">No digests yet. Use Read portals now on the This week page.</p>`}`);
  document.getElementById("compile").onclick = async () => {
    const d = await act(() => api("/digests/compile", { body: {} }), "Draft compiled");
    if (d) location.hash = "#/digest/" + d.id;
  };
}

// ---------- digest detail ----------------------------------------------------
let previewAudience = "client";
async function digest(id) {
  const d = await api("/digests/" + id);
  const s = d.status;
  const draft = s === "Draft";
  const sections = d.payload.sections;

  const actions = [];
  if (draft) actions.push(h`<button class="btn primary" data-do="submit">Send to senior for review</button>`);
  if (draft) actions.push(h`<button class="btn" data-do="additem">Add item by hand</button>`);
  if (s === "PendingReview") {
    actions.push(h`<button class="btn" data-do="approve">Record approval</button>`);
    actions.push(h`<button class="btn danger" data-do="reject">Record rejection</button>`);
    actions.push(h`<button class="btn quiet" data-do="resend">Resend review links</button>`);
    actions.push(h`<button class="btn quiet" data-do="recall">Recall to draft</button>`);
  }
  if (s === "Approved") {
    actions.push(h`<button class="btn primary" data-do="release">Release to clients</button>`);
    actions.push(h`<button class="btn quiet" data-do="forwarded">Senior forwarded it personally</button>`);
  }
  if (s === "Rejected") actions.push(h`<button class="btn primary" data-do="revise">Prepare a revision</button>`);

  const statusNote = {
    Draft: h`<div class="notice">Nothing has been emailed. Each change gives the draft a new version number.</div>`,
    PendingReview: h`<div class="notice">With the senior since ${fmt(d.submitted_at)}. Content is locked; recall it to change anything.</div>`,
    Approved: h`<div class="notice">Approved by ${d.decided_by} on ${fmt(d.decided_at)}.${d.decision_note ? h` Note: “${d.decision_note}”` : ""}</div>`,
    Rejected: h`<div class="notice">Rejected by ${d.decided_by} on ${fmt(d.decided_at)}. Reason: “${d.decision_note}”</div>`,
    Sent: h`<div class="notice">Sent to clients on ${fmt(d.sent_at)}. Approved by ${d.decided_by}.</div>`,
    Superseded: h`<div class="notice">Replaced by a newer draft.</div>`,
  }[s];

  const coverageBad = d.payload.coverage.filter((c) => c.status !== "ok");

  render(h`
    <div class="page-head"><div><a href="#/digests" class="small muted">All digests</a><h1>${d.subject}</h1>
      <div class="sub">${badge(s)} <span class="small">revision ${d.revision}, ${d.included} of ${d.total} items included</span></div></div></div>
    <div class="split">
      <div>
        <section class="block">
          ${statusNote}
          <div class="actions">${actions}</div>
          <div class="hash" style="margin-top:12px">Version SHA-256 ${d.digest_sha256}</div>
        </section>
        <section class="block">
          <h2>Note at the top</h2>
          <p class="muted small">Optional. Written by a person, shown above the items. Leave empty for a plain list.</p>
          <textarea id="note" rows="4" maxlength="4000" ${raw(draft ? "" : "disabled")}>${d.payload.editor_note}</textarea>
          ${draft ? h`<div class="actions"><button class="btn small" id="save-note">Save note</button></div>` : ""}
        </section>
        <section class="block">
          <h2>Items</h2>
          <p class="muted small">${draft ? "Untick anything that should not reach clients." : "Locked."} Titles are as published.</p>
          ${sections.length ? sections.map((sec) => h`<div class="section-name"><span>${sec.category}</span><span class="num">${sec.items.filter((i) => i.included).length}</span></div><ul class="items">
            ${sec.items.map((i) => h`<li class="${i.included ? "" : "off"}"><input type="checkbox" aria-label="Include item" data-item="${i.item_id}" ${raw(i.included ? "checked" : "")} ${raw(draft ? "" : "disabled")}>
              <div><a class="title" href="${i.url}" target="_blank" rel="noopener">${i.title}</a>
              <div class="meta">${[i.published ? fmtDay(i.published) : "date not shown", i.reference, i.source_name].filter(Boolean).join(" · ")}</div></div></li>`)}
          </ul>`) : h`<p class="muted">No new items in this period.</p>`}
        </section>
        <section class="block">
          <h2>Portals checked</h2>
          ${coverageBad.length ? h`<p class="small"><span class="st bad">${coverageBad.length} not read cleanly</span> The senior sees this list too.</p>` : ""}
          <table class="list"><tbody>${d.payload.coverage.map((c) => h`<tr><td>${c.source_name}<div class="muted small">${c.error || ""}</div></td><td>${badge(c.status)}</td><td class="small r num">${c.new_items} new</td></tr>`)}</tbody></table>
        </section>
        <section class="block">
          <h2>History</h2>
          <ul class="timeline">${d.audit.map((a) => h`<li><b>${a.action}</b> by ${a.actor} <span class="muted">${fmt(a.at)}</span><div class="muted small">${a.detail}</div></li>`)}</ul>
          ${d.dispatches.length ? h`<h3>Deliveries</h3><table class="list"><tbody>${d.dispatches.map((x) => h`<tr><td>${x.stage}</td><td>${x.channel}</td><td>${badge(x.status)}</td><td class="small muted">${x.detail}</td></tr>`)}</tbody></table>` : ""}
        </section>
      </div>
      <section class="block sticky">
        <div class="tabs"><button data-aud="client" class="${previewAudience === "client" ? "on" : ""}">What clients get</button>
          <button data-aud="review" class="${previewAudience === "review" ? "on" : ""}">What the senior gets</button></div>
        <iframe class="preview" title="Email preview" sandbox="allow-popups allow-popups-to-escape-sandbox"></iframe>
      </section>
    </div>
    <dialog id="decide"><form method="dialog" id="decide-form">
      <h2 id="decide-title">Record decision</h2>
      <p class="muted small">Use this when the senior decided outside email, for example in person or on a call. It is recorded under the reviewer's name.</p>
      <label for="rev">Reviewer</label><input type="text" id="rev" required>
      <label for="rnote">Comments</label><textarea id="rnote" rows="3"></textarea>
      <div class="actions"><button class="btn primary" value="ok">Record</button><button class="btn quiet" value="cancel" formnovalidate>Cancel</button></div>
    </form></dialog>
    <dialog id="additem"><form method="dialog" id="additem-form">
      <h2>Add an item by hand</h2>
      <p class="muted small">For portals Digent cannot read (MCA, parts of the Income Tax site). Paste the official title and link exactly as published.</p>
      <div class="grid2">
        <div><label for="ai-cat">Section</label><input type="text" id="ai-cat" list="cats" required value="Corporate Laws"></div>
        <div><label for="ai-date">Date of issue</label><input type="text" id="ai-date" placeholder="19/12/2026"></div>
      </div>
      <datalist id="cats"><option>GST</option><option>Income Tax</option><option>Customs</option><option>Corporate Laws</option><option>RBI / FEMA</option><option>SEBI</option><option>ICAI</option></datalist>
      <label for="ai-title">Title</label><input type="text" id="ai-title" required minlength="5">
      <label for="ai-url">Link to the official document</label><input type="url" id="ai-url" required placeholder="https://">
      <label for="ai-ref">Reference number</label><input type="text" id="ai-ref" placeholder="G.S.R. 812(E) or Notification No. 21/2026">
      <div class="actions"><button class="btn primary" value="ok">Add to draft</button><button class="btn quiet" value="cancel" formnovalidate>Cancel</button></div>
    </form></dialog>`);

  // Load through fetch so the API key (if any) is sent, and open links in a new tab.
  const iframe = view.querySelector("iframe.preview");
  api(`/digests/${d.id}/preview?audience=${previewAudience}`)
    .then((html) => { iframe.srcdoc = html.replace("<head>", '<head><base target="_blank">'); })
    .catch((e) => toast(e.message, true));
  view.querySelectorAll("[data-aud]").forEach((b) => (b.onclick = () => { previewAudience = b.dataset.aud; digest(id); }));
  view.querySelectorAll("[data-item]").forEach((cb) =>
    (cb.onchange = async () => {
      if (await act(() => api(`/digests/${id}/items/${cb.dataset.item}`, { body: { included: cb.checked } }))) digest(id);
      else cb.checked = !cb.checked;
    }));
  const sn = document.getElementById("save-note");
  if (sn) sn.onclick = async () => { if (await act(() => api(`/digests/${id}/note`, { body: { note: document.getElementById("note").value } }), "Note saved")) digest(id); };

  const report = (r) => {
    if (!r) return "Done";
    const ok = (r.delivered || []).length, bad = (r.failed || []).length;
    return bad ? `${ok} delivered, ${bad} failed: ${r.failed.join("; ")}` : `${ok} delivered`;
  };
  const decideDialog = (decision) => {
    const dlg = document.getElementById("decide");
    document.getElementById("decide-title").textContent = decision === "approve" ? "Record approval" : "Record rejection";
    document.getElementById("rnote").required = decision === "reject";
    dlg.showModal();
    dlg.onclose = async () => {
      if (dlg.returnValue !== "ok") return;
      const r = await act(() => api(`/digests/${id}/decision`, {
        body: { decision, digest_sha256: d.digest_sha256, reviewer: document.getElementById("rev").value, note: document.getElementById("rnote").value },
      }), (o) => o.next_step);
      if (r) digest(id);
    };
  };
  const handlers = {
    submit: async () => { if (await act(() => api(`/digests/${id}/submit`, { body: {} }), (r) => "Review request: " + report(r))) digest(id); },
    resend: async () => { if (await act(() => api(`/digests/${id}/resend-review`, { body: {} }), (r) => "Review request: " + report(r))) digest(id); },
    recall: async () => { if (confirm("Recall to draft? The review links already emailed will stop working.") && await act(() => api(`/digests/${id}/recall`, { body: {} }), "Recalled")) digest(id); },
    approve: () => decideDialog("approve"),
    reject: () => decideDialog("reject"),
    release: async () => { if (confirm("Send this digest to all active clients now?") && await act(() => api(`/digests/${id}/release`, { body: {} }), (r) => "Release: " + report(r))) digest(id); },
    forwarded: async () => { if (confirm("Mark as sent? Use this only if the senior forwarded the email to clients personally.") && await act(() => api(`/digests/${id}/mark-forwarded`, { body: {} }), "Marked as sent")) digest(id); },
    additem: () => {
      const dlg = document.getElementById("additem");
      dlg.showModal();
      dlg.onclose = async () => {
        if (dlg.returnValue !== "ok") return;
        const v = (k) => document.getElementById(k).value.trim();
        if (await act(() => api(`/digests/${id}/items`, { body: { category: v("ai-cat"), title: v("ai-title"), url: v("ai-url"), reference: v("ai-ref"), published: v("ai-date") } }), "Item added")) digest(id);
      };
    },
    revise: async () => { const n = await act(() => api(`/digests/${id}/revise`, { body: {} }), "Revision created"); if (n) location.hash = "#/digest/" + n.id; },
  };
  view.querySelectorAll("[data-do]").forEach((b) => (b.onclick = handlers[b.dataset.do]));
}

// ---------- sources ------------------------------------------------------------
const emptyJson = { items: "", title: "", date: "", reference: "", url: "", filter: "" };
const emptySource = { id: "", name: "", category: "", url: "", kind: "html", item_selector: "", link_selector: "", include_pattern: "", exclude_pattern: "", enabled: true, notes: "", json: { ...emptyJson } };
const KIND = { rss: "Feed", html: "Page", json: "Data" };
async function sourcesView() {
  const list = await api("/sources");
  render(h`
    <div class="page-head"><div><h1>Sources</h1><div class="sub">Portals read on every run. Add any official page that lists notices; Digent works out how to read it.</div></div>
      <div class="actions" style="margin:0">
        <a class="btn quiet" href="/api/sources/export" id="export">Export</a>
        <button class="btn quiet" id="import">Import</button>
        <button class="btn" id="add">Add manually</button>
        <button class="btn primary" id="wizard">Add your own portal</button>
      </div></div>
    <table class="list"><thead><tr><th>Source</th><th>Section</th><th>Type</th><th>Last result</th><th></th></tr></thead><tbody>
      ${list.map((s) => h`<tr><td><b>${s.name}</b>${s.enabled ? "" : h` ${badge("disabled")}`}<div class="small"><a href="${s.url}" target="_blank" rel="noopener" class="muted">${s.url.length > 90 ? s.url.slice(0, 90) + "…" : s.url}</a></div>
          ${s.notes ? h`<div class="muted small">${s.notes}</div>` : ""}</td>
        <td>${s.category}</td><td>${KIND[s.kind] || s.kind}</td>
        <td>${s.last_status ? h`${badge(s.last_status)}<div class="muted small num">${fmt(s.last_run_at)}, ${s.last_found ?? 0} listed, ${s.last_new ?? 0} new</div>${s.last_error ? h`<div class="small" style="color:var(--adverse)">${s.last_error}</div>` : ""}` : h`<span class="muted small">not run</span>`}</td>
        <td style="white-space:nowrap"><button class="btn small quiet" data-edit="${s.id}">Edit / Test</button></td></tr>`)}
    </tbody></table>
    <dialog id="src-dlg"></dialog>
    <dialog id="wiz-dlg"></dialog>
    <dialog id="imp-dlg"><form method="dialog" id="imp-form">
      <h2>Import sources</h2>
      <p class="muted small">Paste a sources file exported from another Digent, or choose the file. Sources with the same ID are updated; nothing is deleted.</p>
      <input type="file" id="imp-file" accept=".toml,text/plain">
      <label for="imp-text">Contents</label><textarea id="imp-text" rows="10" class="mono" placeholder="[[sources]]&#10;id = &quot;...&quot;"></textarea>
      <div class="actions"><button class="btn primary" value="ok">Import</button><button class="btn quiet" value="cancel" formnovalidate>Cancel</button></div>
    </form></dialog>`);
  document.getElementById("add").onclick = () => editSource({ ...emptySource }, true);
  document.getElementById("wizard").onclick = () => portalWizard();
  // Export through fetch so an API key, when set, is sent.
  document.getElementById("export").onclick = async (e) => {
    e.preventDefault();
    const text = await act(() => api("/sources/export"));
    if (!text) return;
    const a = document.createElement("a");
    a.href = URL.createObjectURL(new Blob([text], { type: "application/toml" }));
    a.download = "digent-sources.toml";
    a.click();
    URL.revokeObjectURL(a.href);
  };
  const imp = document.getElementById("imp-dlg");
  document.getElementById("import").onclick = () => imp.showModal();
  document.getElementById("imp-file").onchange = async (e) => {
    const f = e.target.files[0];
    if (f) document.getElementById("imp-text").value = await f.text();
  };
  imp.onclose = async () => {
    if (imp.returnValue !== "ok") return;
    const r = await act(() => api("/sources/import", { body: { text: document.getElementById("imp-text").value } }), (r) => `${r.imported.length} source(s) imported`);
    if (r) sourcesView();
  };
  view.querySelectorAll("[data-edit]").forEach((b) => (b.onclick = () => editSource(list.find((s) => s.id === b.dataset.edit), false)));
}

// ---------- add your own portal (guided) ---------------------------------------
function portalWizard() {
  const dlg = document.getElementById("wiz-dlg");
  let result = null, pick = 0;
  const step1 = (url = "", msg = "") => {
    dlg.innerHTML = h`<form id="wz1">
      <h2>Add your own portal</h2>
      <p class="muted small">Paste the address of an official page that lists notifications, circulars or updates. Digent reads it once, works out how it is built, and shows what it would pick up. Nothing is saved until you press Save.</p>
      <label for="wz-url">Page address</label>
      <input type="url" id="wz-url" required placeholder="https://www.example.gov.in/circulars" value="${url}">
      ${msg ? h`<div class="notice">${msg}</div>` : ""}
      <div class="actions"><button class="btn primary" type="submit" id="wz-go">Look at this page</button><button class="btn quiet" type="button" id="wz-x">Cancel</button></div>
    </form>`[RAW];
    dlg.querySelector("#wz-x").onclick = () => dlg.close();
    dlg.querySelector("#wz1").onsubmit = async (e) => {
      e.preventDefault();
      const u = dlg.querySelector("#wz-url").value.trim();
      const go = dlg.querySelector("#wz-go");
      go.disabled = true; go.textContent = "Reading the page";
      result = await act(() => api("/sources/detect", { body: { url: u } }));
      go.disabled = false; go.textContent = "Look at this page";
      if (!result) return;
      if (!result.suggestions.length) return step1(u, result.advice || "Nothing usable was found on this page.");
      pick = 0;
      step2(u);
    };
  };
  const step2 = (url) => {
    const r = result, sg = r.suggestions[pick], p = r.proposed;
    const KINDNAME = { rss: "Feed", json: "Data endpoint", html: "Listing page" };
    dlg.innerHTML = h`<form id="wz2">
      <h2>What Digent found</h2>
      <p class="small muted">${url}</p>
      ${r.suggestions.length > 1 ? h`<label>Ways to read it</label>
        ${r.suggestions.map((x, i) => h`<label class="check"><input type="radio" name="wz-pick" value="${i}" ${raw(i === pick ? "checked" : "")}>
          <span><b>${KINDNAME[x.kind]}</b>: ${x.note}</span></label>`)}` : h`<p><b>${KINDNAME[sg.kind]}</b>: ${sg.note}</p>`}
      <h3>Sample of what it would pick up</h3>
      <table class="list"><tbody>${sg.items.slice(0, 8).map((i) => h`<tr><td>${i.title}<div class="muted small">${[i.published ? fmtDay(i.published) : "no date found", i.reference].filter(Boolean).join(" · ")}</div></td></tr>`)}</tbody></table>
      ${sg.dated === 0 ? h`<p class="small"><span class="st warn">No dates</span> Items without dates are still reported when they first appear.</p>` : ""}
      <div class="grid2">
        <div><label for="wz-name">Name</label><input type="text" id="wz-name" required value="${p.name || ""}" placeholder="e.g. IFSCA Circulars"></div>
        <div><label for="wz-cat">Section in the email</label><input type="text" id="wz-cat" required list="wz-cats" value="${p.category}"></div>
        <div><label for="wz-inc">Keep only titles with</label><input type="text" id="wz-inc" placeholder="optional, e.g. circular|notification"></div>
        <div><label for="wz-exc">Leave out titles with</label><input type="text" id="wz-exc" placeholder="optional, e.g. tender|recruitment"></div>
      </div>
      <datalist id="wz-cats"><option>GST</option><option>Income Tax</option><option>Customs</option><option>Corporate Laws</option><option>RBI / FEMA</option><option>SEBI</option><option>ICAI</option><option>Other</option></datalist>
      <p class="muted small">On the first run, what is listed now is recorded as history; only items that appear later, or are dated this week, go into the digest.</p>
      <div class="actions">
        <button class="btn primary" type="submit">Save portal</button>
        <button class="btn" type="button" id="wz-adv">Adjust settings</button>
        <button class="btn quiet" type="button" id="wz-back">Back</button>
      </div></form>`[RAW];
    dlg.querySelectorAll("[name=wz-pick]").forEach((rb) => (rb.onchange = () => { pick = +rb.value; step2(url); }));
    const build = () => ({
      ...emptySource,
      id: p.id, name: dlg.querySelector("#wz-name").value.trim(), category: dlg.querySelector("#wz-cat").value.trim(),
      url: sg.url, kind: sg.kind, item_selector: sg.item_selector, json: { ...emptyJson, ...sg.json },
      include_pattern: dlg.querySelector("#wz-inc").value.trim(), exclude_pattern: dlg.querySelector("#wz-exc").value.trim(),
      notes: `Added with the portal wizard on ${new Date().toLocaleDateString("en-IN")}.`,
    });
    dlg.querySelector("#wz-back").onclick = () => step1(url);
    dlg.querySelector("#wz-adv").onclick = () => { const s = build(); dlg.close(); editSource(s, true); };
    dlg.querySelector("#wz2").onsubmit = async (e) => {
      e.preventDefault();
      const s = build();
      const existing = await api("/sources");
      let id = s.id || "portal", n = 2;
      while (existing.some((x) => x.id === id)) id = `${s.id}-${n++}`;
      s.id = id;
      if (await act(() => api("/sources", { body: s }), `Saved ${s.name}. It is read on the next run.`)) { dlg.close(); sourcesView(); }
    };
  };
  step1();
  dlg.showModal();
}

function editSource(s, isNew) {
  const j = { ...emptyJson, ...(s.json || {}) };
  const dlg = document.getElementById("src-dlg");
  dlg.innerHTML = h`<form id="src-form">
    <h2>${isNew ? "Add source" : "Edit source"}</h2>
    <div class="grid2">
      <div><label for="f-id">ID</label><input type="text" id="f-id" value="${s.id}" ${raw(isNew ? "" : "readonly")} required pattern="[A-Za-z0-9_-]+"></div>
      <div><label for="f-cat">Section in the email</label><input type="text" id="f-cat" value="${s.category}" required list="cats"></div>
    </div>
    <datalist id="cats"><option>GST</option><option>Income Tax</option><option>Customs</option><option>Corporate Laws</option><option>RBI / FEMA</option><option>SEBI</option><option>ICAI</option></datalist>
    <label for="f-name">Name</label><input type="text" id="f-name" value="${s.name}" required>
    <label for="f-url">URL</label><input type="url" id="f-url" value="${s.url}" required>
    <div class="grid2">
      <div><label for="f-kind">Type</label><select id="f-kind"><option value="rss" ${raw(s.kind === "rss" ? "selected" : "")}>RSS / Atom feed</option><option value="html" ${raw(s.kind === "html" ? "selected" : "")}>Web page</option><option value="json" ${raw(s.kind === "json" ? "selected" : "")}>Data endpoint (JSON)</option></select></div>
      <div><label class="check" style="margin-top:34px"><input type="checkbox" id="f-en" ${raw(s.enabled ? "checked" : "")}> Enabled</label></div>
      <div><label for="f-item">Item selector (web page)</label><input type="text" id="f-item" value="${s.item_selector}" placeholder="blank = automatic, e.g. table tbody tr"></div>
      <div><label for="f-link">Link selector</label><input type="text" id="f-link" value="${s.link_selector}" placeholder="blank = a[href]"></div>
      <div><label for="f-inc">Keep only titles matching</label><input type="text" id="f-inc" value="${s.include_pattern}" placeholder="regex, optional"></div>
      <div><label for="f-exc">Drop titles matching</label><input type="text" id="f-exc" value="${s.exclude_pattern}" placeholder="regex, e.g. tender|recruitment"></div>
    </div>
    <fieldset class="json" id="f-json" ${raw(s.kind === "json" ? "" : "hidden")}><legend>Data endpoint fields</legend>
      <p class="muted small">Templates use {field}, {nested.field} or {first|fallback}. Filter: field=value; other!=value.</p>
      <div class="grid2">
        <div><label for="j-items">List path</label><input type="text" id="j-items" value="${j.items}" placeholder="blank if the response is a list, e.g. data"></div>
        <div><label for="j-date">Date field</label><input type="text" id="j-date" value="${j.date}" placeholder="notificationDt"></div>
        <div><label for="j-title">Title template</label><input type="text" id="j-title" value="${j.title}" placeholder="{notificationName}"></div>
        <div><label for="j-ref">Reference template</label><input type="text" id="j-ref" value="${j.reference}" placeholder="Notification No. {notificationNo}"></div>
        <div><label for="j-url">Link template</label><input type="text" id="j-url" value="${j.url}" placeholder="https://…/view-pdf/{id}/ENG/Notifications"></div>
        <div><label for="j-filter">Filter</label><input type="text" id="j-filter" value="${j.filter}" placeholder="isActive!=N"></div>
      </div></fieldset>
    <label for="f-notes">Notes</label><input type="text" id="f-notes" value="${s.notes}">
    <div class="actions">
      <button type="submit" class="btn primary">Save</button>
      <button type="button" class="btn" id="f-test">Test without saving</button>
      ${isNew ? "" : h`<button type="button" class="btn danger" id="f-del">Delete</button>`}
      <button type="button" class="btn quiet" id="f-close">Close</button>
    </div>
    <div id="f-result"></div></form>`[RAW];
  dlg.showModal();
  const val = () => ({
    id: dlg.querySelector("#f-id").value.trim(), name: dlg.querySelector("#f-name").value.trim(), category: dlg.querySelector("#f-cat").value.trim(),
    url: dlg.querySelector("#f-url").value.trim(), kind: dlg.querySelector("#f-kind").value, item_selector: dlg.querySelector("#f-item").value.trim(),
    link_selector: dlg.querySelector("#f-link").value.trim(), include_pattern: dlg.querySelector("#f-inc").value.trim(),
    exclude_pattern: dlg.querySelector("#f-exc").value.trim(), enabled: dlg.querySelector("#f-en").checked, notes: dlg.querySelector("#f-notes").value.trim(),
    json: { items: dlg.querySelector("#j-items").value.trim(), title: dlg.querySelector("#j-title").value.trim(), date: dlg.querySelector("#j-date").value.trim(),
      reference: dlg.querySelector("#j-ref").value.trim(), url: dlg.querySelector("#j-url").value.trim(), filter: dlg.querySelector("#j-filter").value.trim() },
  });
  dlg.querySelector("#f-kind").onchange = (e) => { dlg.querySelector("#f-json").hidden = e.target.value !== "json"; };
  dlg.querySelector("#f-close").onclick = () => dlg.close();
  dlg.querySelector("#f-test").onclick = async () => {
    const out = dlg.querySelector("#f-result");
    out.innerHTML = h`<p class="muted">Fetching</p>`[RAW];
    const r = await act(() => api("/sources/test", { body: val() }));
    if (!r) { out.innerHTML = ""; return; }
    out.innerHTML = h`<h3>${badge(r.status)} <span class="num">${r.items.length} item(s), HTTP ${r.http_status ?? "none"}, ${r.duration_ms} ms</span></h3>
      ${r.error ? h`<div class="notice">${r.error}</div>` : ""}
      <table class="list"><tbody>${r.items.slice(0, 40).map((i) => h`<tr><td>${i.title}<div class="muted small">${[i.published, i.reference].filter(Boolean).join(" · ")}</div><div class="small"><a href="${i.url}" target="_blank" rel="noopener">${i.url}</a></div></td></tr>`)}</tbody></table>
      ${r.items.length > 40 ? h`<p class="muted small">…and ${r.items.length - 40} more</p>` : ""}`[RAW];
  };
  dlg.querySelector("#src-form").onsubmit = async (e) => {
    e.preventDefault();
    if (await act(() => api("/sources", { body: val() }), "Source saved")) { dlg.close(); sourcesView(); }
  };
  const del = dlg.querySelector("#f-del");
  if (del) del.onclick = async () => {
    if (confirm(`Delete source “${s.name}” and its stored items?`) && await act(() => api("/sources/" + encodeURIComponent(s.id), { method: "DELETE" }), "Deleted")) { dlg.close(); sourcesView(); }
  };
}

// ---------- recipients -------------------------------------------------------------
async function recipientsView() {
  const list = await api("/recipients");
  const block = (role, title, help) => {
    const rows = list.filter((r) => r.role === role);
    return h`<section class="block"><h2>${title}</h2><p class="muted small">${help}</p>
      ${rows.length ? h`<table class="list"><tbody>${rows.map((r) => h`<tr><td>${r.name ? h`<b>${r.name}</b> ` : ""}${r.email}</td>
        <td>${badge(r.active ? "active" : "paused")}</td>
        <td style="text-align:right;white-space:nowrap"><button class="btn small quiet" data-toggle="${r.id}" data-active="${r.active ? 0 : 1}">${r.active ? "Pause" : "Activate"}</button>
        <button class="btn small danger" data-del="${r.id}">Remove</button></td></tr>`)}</tbody></table>` : h`<p class="muted">None yet.</p>`}
      <label for="add-${role}">Add addresses</label>
      <textarea id="add-${role}" rows="3" placeholder="One per line, or separated by commas. Name &lt;email&gt; works too."></textarea>
      <div class="actions"><button class="btn" data-add="${role}">Add</button></div></section>`;
  };
  render(h`<div class="page-head"><div><h1>Recipients</h1><div class="sub">Who reviews the draft, and who receives it after approval.</div></div></div>
    <div class="cols">${block("senior", "Senior reviewers", "Each gets a review email with a personal approve/reject link. The first decision counts.")}
    ${block("client", "Clients", "Receive the digest only after a senior approves it.")}</div>`);
  view.querySelectorAll("[data-add]").forEach((b) => (b.onclick = async () => {
    const text = document.getElementById("add-" + b.dataset.add).value;
    const r = await act(() => api("/recipients", { body: { role: b.dataset.add, text } }), (r) => `${r.added.length} added${r.skipped.length ? ", skipped: " + r.skipped.join(", ") : ""}`);
    if (r) recipientsView();
  }));
  view.querySelectorAll("[data-toggle]").forEach((b) => (b.onclick = async () => { if (await act(() => api("/recipients/" + b.dataset.toggle, { body: { active: b.dataset.active === "1" } }))) recipientsView(); }));
  view.querySelectorAll("[data-del]").forEach((b) => (b.onclick = async () => { if (confirm("Remove this address?") && await act(() => api("/recipients/" + b.dataset.del, { method: "DELETE" }))) recipientsView(); }));
}

// ---------- audit ---------------------------------------------------------------------
async function auditView() {
  const rows = await api("/audit");
  render(h`<div class="page-head"><div><h1>Audit log</h1><div class="sub">Append-only. The database refuses edits and deletions.</div></div></div>
    <table class="list"><thead><tr><th>When</th><th>Who</th><th>What</th><th>Detail</th></tr></thead><tbody>
    ${rows.map((a) => h`<tr><td class="num" style="white-space:nowrap">${fmt(a.at)}</td><td>${a.actor}</td><td><b>${a.action}</b>${a.digest_id ? h`<div class="small"><a href="#/digest/${a.digest_id}">digest</a></div>` : ""}</td><td class="small">${a.detail}</td></tr>`)}
    </tbody></table>`);
}

// ---------- settings ------------------------------------------------------------------
async function settingsView() {
  const s = await api("/status");
  const c = s.config;
  const runs = await api("/runs");
  const yes = (b) => badge(b ? "on" : "off");
  render(h`<div class="page-head"><div><h1>Settings</h1><div class="sub">Read from <code>digent.toml</code> and environment variables. Edit the file and restart to change them.</div></div></div>
    <div class="cols">
    <section class="block"><h2>Workflow</h2><table class="list"><tbody>
      <tr><td>Schedule</td><td>${c.schedule.enabled ? `${c.schedule.cron} (${c.schedule.timezone})` : "off"}<div class="muted small">Next: ${s.next_run || "–"}</div></td></tr>
      <tr><td>After a scheduled run</td><td>${c.schedule.auto_submit ? "email the draft to seniors automatically" : "keep the draft for the office"}</td></tr>
      <tr><td>On approval</td><td>${{ send: "release to clients straight away", hold: "wait for the office to press Release", record_only: "record only; the senior forwards it" }[c.on_approval]}</td></tr>
      <tr><td>Client delivery</td><td>${{ email: "Digent emails each client", power_automate: "handed to Power Automate", both: "Digent email and Power Automate" }[c.client_channel]}</td></tr>
      <tr><td>Review links valid for</td><td>${c.review_link_valid_hours} hours</td></tr>
      <tr><td>Period covered</td><td>last ${c.lookback_days} days</td></tr>
      <tr><td>Review link base URL</td><td><code>${c.public_url}</code></td></tr>
    </tbody></table></section>
    <section class="block"><h2>Delivery and links</h2><table class="list"><tbody>
      <tr><td>Mail</td><td>${c.mail}<div class="muted small">From ${c.mail_from}</div></td></tr>
      <tr><td>SMTP password</td><td>${yes(c.smtp_password_set)}</td></tr>
      <tr><td>Power Automate webhook</td><td>${yes(c.power_automate_webhook)}</td></tr>
      <tr><td>Power Automate folder</td><td>${c.power_automate_folder || "–"}</td></tr>
      <tr><td>Google Drive (Apps Script)</td><td>${yes(c.drive_url_set)} ${c.drive_url_set && !c.drive_secret_set ? h`<div class="small" style="color:var(--adverse)">DIGENT_GAS_SECRET is missing; the script will refuse every call.</div>` : ""}</td></tr>
      <tr><td>API key on /api</td><td>${yes(c.api_key_required)}</td></tr>
      <tr><td>Extra certificates</td><td>${c.extra_ca_file ? h`<code>${c.extra_ca_file}</code>` : "none"}</td></tr>
      <tr><td>Data folder</td><td><code>${c.data_dir}</code></td></tr>
    </tbody></table>
    <label for="font-pick">Typeface on this PC</label>
    <select id="font-pick">
      <option value="">Open Sans with Montserrat headings</option>
      <option value="open-sans">Open Sans</option>
      <option value="montserrat">Montserrat</option>
      <option value="roboto">Roboto</option>
      <option value="arial">Arial</option>
    </select>
    <label for="test-to">Send a test email</label>
    <div style="display:flex;gap:8px"><input type="email" id="test-to" placeholder="you@yourfirm.in"><button class="btn" id="test-mail">Send</button></div>
    </section></div>
    <section class="block"><h2>Recent runs</h2><table class="list"><thead><tr><th>Started</th><th>Trigger</th><th>Status</th><th class="r">Read / not read</th><th class="r">New items</th></tr></thead><tbody>
      ${runs.map((r) => h`<tr><td class="num">${fmt(r.started_at)}</td><td>${r.trigger}</td><td>${r.status}${r.error ? h`<div class="small" style="color:var(--adverse)">${r.error}</div>` : ""}</td><td class="r num">${r.sources_ok} / ${r.sources_failed}</td><td class="r num">${r.new_items}</td></tr>`)}
    </tbody></table></section>
    <p class="muted small">Digent ${s.version}</p>`);
  const fp = document.getElementById("font-pick");
  fp.value = localStorage.getItem("digent.font") || "";
  fp.onchange = () => {
    if (fp.value) { localStorage.setItem("digent.font", fp.value); document.documentElement.dataset.font = fp.value; }
    else { localStorage.removeItem("digent.font"); delete document.documentElement.dataset.font; }
  };
  document.getElementById("test-mail").onclick = () => act(() => api("/mail/test", { body: { to: document.getElementById("test-to").value } }), (r) => r.result);
}

route();
