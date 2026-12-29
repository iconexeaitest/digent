// Charts for the dashboard. Plain tables and SVG, so every value can be read
// without a pointer; the tooltip only adds detail.
"use strict";

const Charts = (() => {
  // One colour, light to dark. Fixed steps, so a shade means the same count every week.
  const STEPS = [[1, "q1"], [3, "q2"], [6, "q3"], [11, "q4"], [21, "q5"], [41, "q6"]];
  const shade = (n) => STEPS.reduce((c, [min, k]) => (n >= min ? k : c), "q0");
  const RANGE = ["1–2", "3–5", "6–10", "11–20", "21–40", "over 40"];
  const day = (iso, y) => new Date(iso + "T00:00:00").toLocaleDateString("en-IN", { day: "numeric", month: "short", ...(y ? { year: "numeric" } : {}) });

  /** Notices published, by section (row) and week (column). */
  function heat(weekly, order) {
    const cats = [...new Set(weekly.flatMap((w) => Object.keys(w.by_category)))];
    const at = (c) => { const i = order.indexOf(c); return i < 0 ? 99 : i; };
    cats.sort((a, b) => at(a) - at(b) || a.localeCompare(b));
    if (!cats.length) return h`<p class="muted">Nothing on record yet. The first reading fills this in with what the portals have published.</p>`;
    const sum = (w) => Object.values(w.by_category).reduce((a, b) => a + b, 0);
    const last = weekly.length - 1;
    return h`<div class="heat-wrap"><table class="heat"><thead><tr><th class="rowhead"></th>${weekly.map((w, i) => h`<th scope="col">${i === last ? "This wk" : i % 2 === last % 2 ? day(w.week) : ""}</th>`)}</tr></thead>
      <tbody>${cats.map((c) => h`<tr><th scope="row">${c}</th>${weekly.map((w) => {
        const n = w.by_category[c] || 0;
        return h`<td class="${shade(n)}" tabindex="0" data-tip="${c}\nWeek of ${day(w.week, true)}\n${n} ${n === 1 ? "notice" : "notices"} published">${n || "·"}</td>`;
      })}</tr>`)}</tbody>
      <tfoot><tr><th scope="row">All sections</th>${weekly.map((w) => h`<td>${sum(w)}</td>`)}</tr></tfoot></table></div>
      <div class="legend"><span>Notices in the week:</span>${RANGE.map((r, i) => h`<span><span class="sw q${i + 1}"></span>${r}</span>`)}</div>`;
  }

  /** One bar per row: how many of the total are included. */
  function bars(rows) {
    const max = Math.max(1, ...rows.map((r) => r.total));
    return h`<div class="bars">${rows.map((r) => h`<span>${r.category}</span>
      <svg role="img" aria-label="${r.included} of ${r.total} included" data-tip="${r.category}\n${r.included} of ${r.total} included"><rect class="bg" width="100%" height="100%"/><rect class="fg" width="${(r.included / max) * 100}%" height="100%"/></svg>
      <span class="num r">${r.included === r.total ? r.total : `${r.included} of ${r.total}`}</span>`)}</div>`;
  }

  // One tooltip for the whole page: pointer and keyboard.
  const tip = document.getElementById("tip");
  const show = (el) => {
    tip.textContent = el.dataset.tip;
    tip.hidden = false;
    const r = el.getBoundingClientRect(), t = tip.getBoundingClientRect();
    tip.style.left = Math.max(8, Math.min(innerWidth - t.width - 8, r.left + r.width / 2 - t.width / 2)) + "px";
    tip.style.top = (r.top - t.height - 6 < 52 ? r.bottom + 6 : r.top - t.height - 6) + "px";
  };
  const over = (e) => { const el = e.target.closest?.("[data-tip]"); if (el) show(el); else tip.hidden = true; };
  document.addEventListener("pointerover", over);
  document.addEventListener("focusin", over);
  document.addEventListener("scroll", () => { tip.hidden = true; }, true);

  return { heat, bars };
})();
