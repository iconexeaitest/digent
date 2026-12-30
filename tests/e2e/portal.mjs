// Stand-in portals, so that the results do not depend on what was published this week.
import http from "node:http";
const day = (n) => { const d = new Date(Date.now() - n * 864e5); return d; };
export const iso = (n) => day(n).toLocaleDateString("en-CA", { timeZone: "Asia/Kolkata" });
const dmy = (n) => iso(n).split("-").reverse().join("/");
export const GST = [["Clarification on refund of accumulated ITC", 2], ["Procedure for amendment of registration details", 4], ["Extension of due date for FORM GSTR-9", 40], ["Clarification on place of supply for custodial services", 75]];
export const LAW = [["Prevention of Insider Trading (Second Amendment) Regulations", 3], ["Disclosure requirements for listed entities", 20], ["<img src=x onerror=\"window.hacked=1\"><script>window.hacked=1</script> Master Circular on surveillance", 5]];
export const FEED = Array.from({ length: 6 }, (_, i) => [`Reserve Bank notification number ${i + 1} on payment systems`, i]);
// Google's YouTube Data API, as far as Digent uses it. The key must come in the header.
export const YT_KEY = "dummy-youtube-key", YT_ID = "UCdummychannel0123456789";
export const VIDEOS = [["Monetary policy statement explained", 1], ["Global trade and the rupee", 3], ["Budget basics for students", 30]];
const YT = {
  channels: (q) => (q.get("id") === YT_ID || q.get("forHandle") === "EconomyExplained" ? [{ id: YT_ID, snippet: { title: "Economy Explained (test)", customUrl: "@economyexplained", description: "A made-up channel for the tests." }, contentDetails: { relatedPlaylists: { uploads: "UUdummy" } } }] : []),
  search: () => [{ id: { channelId: YT_ID }, snippet: { title: "Economy Explained (test)", description: "A made-up channel for the tests." } }, { id: { channelId: YT_ID.replace("9", "8") }, snippet: { title: "Economy Explained Clips (test)", description: "Another one with a similar name." } }],
  playlistItems: () => VIDEOS.map(([title, n], i) => ({ snippet: { title }, contentDetails: { videoId: "dummyvideo" + i, videoPublishedAt: day(n).toISOString() } })),
};
export const TRANSCRIPT = "0:00\nGood morning and welcome.\n0:04\nThe committee has kept the policy repo rate\n0:09\nunchanged at its present level.\n0:14\nWe now turn to liquidity conditions in the banking system.";
const x = (s) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;");
export function portal() {
  const srv = http.createServer((q, r) => {
    const send = (c, t, b) => { r.writeHead(c, { "Content-Type": t }); r.end(b); };
    if (q.url === "/circulars") return send(200, "text/html", `<html><head><title>GST Circulars</title></head><body><nav><a href="/a">Home</a><a href="/b">About the Department</a><a href="/c">Contact us today</a></nav><table><thead><tr><th>No.</th><th>Date</th><th>Subject</th></tr></thead><tbody>${GST.map(([t, n], i) => `<tr><td>Circular No. ${250 + i}/2026</td><td>${dmy(n)}</td><td><a href="/docs/${i}.pdf">${t}</a></td></tr>`).join("")}</tbody></table></body></html>`);
    if (q.url === "/api") return send(200, "application/json", JSON.stringify({ data: LAW.map(([title, n], i) => ({ id: i, title, when: iso(n) })) }));
    if (q.url === "/feed.xml") return send(200, "application/rss+xml", `<?xml version="1.0"?><rss version="2.0"><channel><title>Feed</title><link>http://localhost</link><description>d</description>${FEED.map(([t, n], i) => `<item><title>${x(t)}</title><link>http://127.0.0.1:${srv.address().port}/n/${i}</link><pubDate>${day(n).toUTCString()}</pubDate></item>`).join("")}</channel></rss>`);
    if (q.url === "/app") return send(200, "text/html", `<html><body><div id="root"></div>${"<script src='/x.js'></script>".repeat(4)}</body></html>`);
    if (q.url === "/refuse") return send(403, "text/html", "<html><title>Access Denied</title><body>Access Denied. Reference #18.abc</body></html>");
    const u = new URL(q.url, "http://x"), yt = u.pathname.startsWith("/yt/") && YT[u.pathname.slice(4)];
    if (yt) return q.headers["x-goog-api-key"] === YT_KEY && !u.search.includes(YT_KEY) ? send(200, "application/json", JSON.stringify({ items: yt(u.searchParams) })) : send(400, "application/json", JSON.stringify({ error: { message: "API key not valid.", errors: [{ reason: "badRequest" }], details: [{ reason: "API_KEY_INVALID" }] } }));
    send(404, "text/plain", "no");
  });
  return new Promise((ok) => srv.listen(0, "127.0.0.1", () => ok(srv)));
}
// What a browser puts on the clipboard when the MCA table is copied.
export const COPIED = `<table><tbody>
<tr><td>1</td><td><a href="https://www.mca.gov.in/bin/dms/getdocument?mds=one&type=open">General Circular No. 09/2026: Relaxation of additional fees for annual filing</a></td><td>${dmy(3)}</td></tr>
<tr><td>2</td><td><a href="https://www.mca.gov.in/bin/dms/getdocument?mds=two&type=open">General Circular No. 08/2026: Clarification on holding of AGM through VC or OAVM</a></td><td>${dmy(60)}</td></tr></tbody></table>`;
