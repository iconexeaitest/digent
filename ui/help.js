// Help pages. Pictures are screenshots of this version, stored inside the program.
"use strict";
const HELP = (() => {
  const pic = (name, alt) => `<figure><img src="/help/${name}.webp" alt="${alt}" loading="lazy"><figcaption>${alt}</figcaption></figure>`;
  return [
    { id: "start", title: "The week in five steps", html: `
      <ol><li><b>Read.</b> Digent reads the portals every Monday morning, or when you press Read portals now.</li>
      <li><b>Draft.</b> What is new goes into a draft, with official titles, dates and links. Nothing is summarised or reworded.</li>
      <li><b>Review.</b> The office removes what clients do not need and sends the draft to the senior.</li>
      <li><b>Approve.</b> The senior approves or rejects, in the app or from the link in the email.</li>
      <li><b>Release.</b> Clients receive exactly the approved version. Any later change needs a new approval.</li></ol>
      <p>The blue panel on the dashboard always names the next thing to do.</p>${pic("dashboard", "The dashboard. The strip at the top shows how far this week's digest has come.")}
      <h3>Reading the two charts</h3><p>What the portals published counts notices by section and week; a darker cell means more notices. Portal coverage shows the last runs of each source, newest on the right. Point at any cell for the detail.</p>` },
    { id: "users", title: "Users and roles", html: `
      <p>The first start creates the admin. The admin adds the others under Users.</p>
      <ul><li><b>Admin</b> does everything, including users, settings and the list of senior reviewers.</li>
      <li><b>Reviewer</b> reads the draft, approves or rejects it, and sees the audit log.</li>
      <li><b>Worker</b> reads portals, edits the draft, records hand checks, keeps the client list and sends for review.</li></ul>
      ${pic("users", "Users, with the second-person rule on the right.")}
      <h3>Second person</h3><p>Whoever sends a digest for review cannot approve it. If you run the office alone, an admin can switch this off; the audit log records it.</p>
      <h3>Passwords</h3><p>At least 12 characters. Five wrong attempts lock that name for 15 minutes. If the only admin is locked out, open a command window in the program's folder on the PC that holds the data and run <code>digent-server reset-password NAME</code>.</p>` },
    { id: "draft", title: "Preparing a draft", html: `
      <ol><li>Open the draft from the dashboard.</li><li>Untick items that should not go to clients. They stay on record.</li><li>Add a note at the top if you want one.</li>
      <li>Check the list of portals behind the draft. If one could not be read, look at it yourself and use Add an item.</li><li>Press Send for review.</li></ol>
      ${pic("draft", "A draft. Items on the left, the email clients will get on the right.")}
      <p>After it is sent the content is locked. Recall to draft unlocks it and cancels the emailed links.</p>` },
    { id: "review", title: "Reviewing", html: `
      <p>Seniors can decide in two places. Both record who decided and which version.</p>
      <h3>From the email</h3><p>The link opens a page with the whole digest. It works once and expires. No password is needed, so do not forward that email.</p>${pic("review", "The page a senior opens from the email.")}
      <h3>In the app</h3><p>Sign in as a reviewer, open the digest and press Approve or Reject. A rejection needs a reason, which the office sees.</p>${pic("approve", "Approving in the app.")}` },
    { id: "checks", title: "MCA and hand checks", html: `
      <p>The MCA website refuses automated readers. Digent does not disguise itself as a person to get in. It covers MCA in two ways.</p>
      <h3>Rules and notifications: automatic</h3><p>They take effect by publication in the Gazette of India, so Digent reads them there, straight from egazette.gov.in, with a link to the signed PDF.</p>
      <h3>General Circulars: a hand check</h3><p>Circulars are not published in the Gazette. Once a week a person opens the MCA page, copies the table and pastes it into Digent.</p>${pic("checks", "A hand check: open the page, copy the list, paste it, tick what is new.")}
      <p>The review email states who checked and when. If nobody did, it says that too.</p>` },
    { id: "sources", title: "Adding a portal", html: `
      <ol><li>Under Sources press Add a source, then A portal page or feed.</li><li>Paste the address of the page that lists the notices.</li><li>Digent shows what it would pick up. If that looks right, name it and save.</li></ol>
      ${pic("wizard", "What Digent found on a page, before anything is saved.")}
      <p>If a page is refused or builds itself in the browser, add it as a portal to check by hand. For any ministry's rules, use A ministry in the Gazette of India.</p>
      <h3>What the results mean</h3><ul><li><b>Read</b>: the list was read. Zero new items means nothing new.</li><li><b>Nothing matched</b>: the page opened but its layout may have changed.</li><li><b>Blocked by portal</b>: it refused the request.</li><li><b>Needs a hand check</b>: nobody has recorded one for this period.</li></ul>` },
    { id: "categories", title: "Categories and filters", html: `
      <p>Every source belongs to a category. Categories are the sections of the email and the filter buttons on the dashboard, Notices, Sources and each digest. Add your own under Categories: Economics, Geopolitics and Data Protection are there to start with.</p>
      ${pic("categories", "Categories, in the order of the email.")}
      <ul><li>One notice in the wrong place? Change its category on the Notices page. An open draft follows; a digest already in review does not change.</li><li>On the dashboard choose an area to see it day by day. Click a cell of the map to list its notices.</li></ul>
      ${pic("filter-cell", "The map for one area, with one day chosen.")}` },
    { id: "youtube", title: "YouTube channels", html: `
      <ol><li>Get a free key for the YouTube Data API v3 in the office's Google Cloud account.</li><li>Set the environment variable <code>DIGENT_YOUTUBE_KEY</code> and restart Digent.</li><li>Sources, Add a source, A YouTube channel. Search by name, @handle or address and choose the category.</li></ol>
      ${pic("youtube-add", "Choosing the channel and its category.")}
      <h3>Transcripts and quotations</h3><p>YouTube gives programs no transcripts of other people's videos, so you paste them: open the video, Show transcript, copy, then Add the transcript in Digent. The words become searchable. In a draft, select a passage and press Quote the selected passage. Clients see it word for word; Digent refuses words that are not in the transcript.</p>` },
    { id: "mcp", title: "AI assistants (MCP)", html: `
      <p>An assistant that speaks MCP can search notices and read digests in Digent. It cannot approve, send or change anything.</p>
      <ol><li>Set <code>DIGENT_MCP_KEY</code> to a random key of 16 characters or more and restart Digent.</li><li>Give the assistant the address of Digent followed by <code>/mcp</code> and the key as bearer token, or let it start the program <code>digent mcp</code>.</li></ol>
      <p>What the assistant reads goes to its provider, unapproved drafts included. <code>docs/MCP.md</code> in the repository has the details.</p>` },
    { id: "email", title: "Email and links", html: `
      <p>At first Digent writes emails to the folder <code>data/mail-outbox</code> instead of sending them, so you can try everything safely.</p>
      <h3>Sending through SMTP</h3><ol><li>Open <code>digent.toml</code> in the Digent folder and fill in the <code>[smtp]</code> part.</li><li>Put the password in the environment variable <code>DIGENT_SMTP_PASSWORD</code>, never in the file.</li><li>Restart Digent, then send a test email under Settings.</li></ol>
      <h3>Reviewers on another PC</h3><p>Set <code>public_url</code> to an address they can open. Over the internet use https through a reverse proxy.</p>
      <h3>Power Automate and Google Drive</h3><p>Both are described in the <code>docs</code> folder of the repository. Power Automate signs in with <code>DIGENT_API_KEY</code>.</p>` },
    { id: "ask", title: "Searching and asking", html: `
      <p>Press <code>/</code> anywhere and type. Digent searches every notice it has read and answers working questions from its own notes. It uses no AI service.</p>
      ${pic("ask", "A search with a period in plain words.")}<ul><li>GST circulars last month</li><li>Companies Rules december</li><li>what is pending</li><li>difference between notification and circular</li></ul>` },
    { id: "security", title: "Security and backup", html: `
      <ul><li>On one PC, Digent answers only that PC.</li><li>You are signed out after an hour without activity.</li><li>Every action is in the audit log. Each entry carries a hash of the one before it, so a change made outside Digent shows.</li><li>Passwords are stored only as Argon2id hashes. SMTP and Drive secrets stay in environment variables.</li></ul>
      ${pic("audit", "The audit log, with the result of its own check at the top.")}
      <h3>Backup</h3><p>Close Digent and copy its folder. On Windows that is <code>%LOCALAPPDATA%\\Digent</code>. To restore, copy it back.</p>` },
  ];
})();
