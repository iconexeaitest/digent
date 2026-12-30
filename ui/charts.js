// Charts for the dashboard. Plain tables and SVG, so every value can be read
// without a pointer; the tooltip only adds detail. Cells of the map are buttons.
"use strict";

const Charts = (() => {
  // One colour, light to dark. Fixed steps, so a shade means the same count every week.
  const STEPS = [[1, "q1"], [3, "q2"], [6, "q3"], [11, "q4"], [21, "q5"], [41, "q6"]];
  const shade = (n) => STEPS.reduce((c, [min, k]) => (n >= min ? k : c), "q0");
  const RANGE = ["1–2", "3–5", "6–10", "11–20", "21–40", "over 40"];
  const day = (iso, y) => new Date(iso + "T00:00:00").toLocaleDateString("en-IN", { day: "numeric", month: "short", ...(y ? { year: "numeric" } : {}) });

  const iso = (d) => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
  const plus = (start, n) => { const d = new Date(start + "T00:00:00"); d.setDate(d.getDate() + n); return iso(d); };
  const notices = (n) => `${n} ${n === 1 ? "notice" : "notices"} published`;
  const DAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

  /** Notices published. `by` "category": categories by week. `by` "day": weekdays by
   *  week, for one category or for all. A cell with notices is a button that filters. */
  function heat(map, { order, category, by, pick, today }) {
    const weeks = Array.from({ length: map.weeks }, (_, i) => plus(map.first, i * 7)), last = weeks.length - 1;
    const on = (date, c) => (c ? map.days[date]?.[c] || 0 : Object.values(map.days[date] || {}).reduce((a, b) => a + b, 0));
    const week = (w, c) => DAYS.reduce((n, _, i) => n + on(plus(w, i), c), 0);
    if (!Object.keys(map.days).length) return h`<p class="muted">Nothing on record yet. The first reading fills this in with what the portals have published.</p>`;
    const cell = (n, c, from, to, when) => {
      const label = `${c || "All categories"}\n${when}\n${notices(n)}`, key = `${c || ""}|${from}|${to}`;
      return h`<td class="${n ? shade(n) : "q0"}">${n ? h`<button data-cell="${key}" aria-pressed="${pick === key}" aria-label="${label.replaceAll("\n", ", ")}. Show them" data-tip="${label}\nClick to list them">${n}</button>` : h`<span data-tip="${label}">·</span>`}</td>`;
    };
    const whole = (w, c, i) => cell(week(w, c), c, w, plus(w, 6), i === last ? "This week" : `Week of ${day(w, true)}`);
    const rows = by === "day"
      ? DAYS.map((name, i) => h`<tr><th scope="row">${name}</th>${weeks.map((w) => { const d = plus(w, i); return d > today ? h`<td class="none"></td>` : cell(on(d, category), category, d, d, `${name}, ${day(d, true)}`); })}</tr>`)
      : [...new Set(Object.values(map.days).flatMap(Object.keys))].sort((a, b) => ((order.indexOf(a) + 99) % 99) - ((order.indexOf(b) + 99) % 99)).map((c) => h`<tr><th scope="row">${c}</th>${weeks.map((w, i) => whole(w, c, i))}</tr>`);
    return h`<div class="heat-wrap"><table class="heat"><thead><tr><th class="rowhead"></th>${weeks.map((w, i) => h`<th scope="col">${i === last ? "This wk" : i % 2 === last % 2 ? day(w) : ""}</th>`)}</tr></thead>
      <tbody>${rows}</tbody><tfoot><tr><th scope="row">${by === "day" ? "Week" : "All"}</th>${weeks.map((w, i) => whole(w, category, i))}</tr></tfoot></table></div>
      <div class="legend"><span>Notices in ${by === "day" ? "the day" : "the week"}:</span>${RANGE.map((r, i) => h`<span><span class="sw q${i + 1}"></span>${r}</span>`)}</div>`;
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

  return { heat, bars, day };
})();
