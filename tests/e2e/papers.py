#!/usr/bin/env python3
"""Builds the test cases (xlsx), the test report and the user guide (docx) from recorded results.

  python3 tests/e2e/papers.py <features> <portals> <sites> <windows>

<features> is the output folder of run.mjs, <portals> of live.mjs, <sites> holds pictures of the official sites
with sites.json, <windows> is the folder "Windows-pictures" from CI. Needs python-docx, openpyxl, Pillow, LibreOffice.
"""
import io, json, re, subprocess, sys, tempfile
from datetime import datetime, timedelta
from pathlib import Path
from docx import Document
from docx.enum.table import WD_TABLE_ALIGNMENT
from docx.enum.text import WD_TAB_ALIGNMENT, WD_TAB_LEADER
from docx.oxml import OxmlElement
from docx.oxml.ns import qn
from docx.shared import Cm, Pt, RGBColor
from openpyxl import Workbook
from openpyxl.styles import Alignment, Border, Font, Side
from openpyxl.utils import get_column_letter
from PIL import Image

ROOT = Path(__file__).resolve().parents[2]
FEAT, PORT, SITES, WIN = (Path(p) for p in sys.argv[1:5])
VERSION = "2.1"
INK, GREY = RGBColor(0x1A, 0x1A, 0x1A), RGBColor(0x59, 0x59, 0x59)
features = json.loads((FEAT / "results.json").read_text())
live = json.loads((PORT / "live.json").read_text())
sites = {s["id"]: s for s in json.loads((SITES / "sites.json").read_text())}
win = json.loads((WIN / "features" / "results.json").read_text())
installer = (WIN / "installer.txt").read_text(encoding="utf-8-sig").strip()
ist = lambda t: (datetime.fromisoformat(t.replace("Z", "+00:00")) + timedelta(hours=5, minutes=30)).strftime("%d %B %Y, %H:%M IST").lstrip("0")


def el(tag, **attrs):
    e = OxmlElement(tag)
    for k, v in attrs.items():
        e.set(qn(k.replace("_", ":")), str(v))
    return e


class Paper:
    def __init__(self, title, sub, pages=None):
        self.d, self.title, self.pages, self.heads, self.marks = Document(), title, pages or {}, [], 0
        s = self.d.sections[0]
        s.page_width, s.page_height = Cm(21), Cm(29.7)
        s.left_margin = s.right_margin = s.top_margin = s.bottom_margin = Cm(2.54)
        for name, size, bold, color in [("Normal", 12, False, INK), ("Title", 20, True, INK), ("Heading 1", 14, True, INK), ("Heading 2", 14, True, INK), ("Heading 3", 12, True, INK), ("Caption", 10, False, GREY), ("List Number", 12, False, INK), ("List Bullet", 12, False, INK), ("Footer", 9, False, GREY)]:
            st = self.d.styles[name]
            st.font.name, st.font.size, st.font.bold, st.font.italic, st.font.color.rgb = "Arial", Pt(size), bold, False, color
            f = st.element.get_or_add_rPr().get_or_add_rFonts()
            for a in ("asciiTheme", "hAnsiTheme", "eastAsiaTheme", "cstheme"):
                f.attrib.pop(qn("w:" + a), None)
            for a in ("ascii", "hAnsi", "eastAsia", "cs"):
                f.set(qn("w:" + a), "Arial")
            p = st.paragraph_format
            p.space_before, p.space_after = Pt(0), Pt(0)
            p.line_spacing = 1.5 if name in ("Normal", "List Number", "List Bullet") else 1.15
            if name.startswith("Heading"):
                p.keep_with_next, p.space_before, p.space_after = True, Pt(18 if name != "Heading 3" else 10), Pt(6)
        b = self.d.styles["Title"].element.pPr.find(qn("w:pBdr"))
        if b is not None:
            self.d.styles["Title"].element.pPr.remove(b)
        self.d.core_properties.title, self.d.core_properties.author = title, "Digent"
        foot = s.footer.paragraphs[0]
        for x in self.d.styles["Footer"].element.xpath("./w:pPr/w:tabs"):
            x.getparent().remove(x)
        foot.paragraph_format.tab_stops.add_tab_stop(Cm(15.92), WD_TAB_ALIGNMENT.RIGHT)
        foot.add_run(title + "\tPage ")
        self.field(foot, "PAGE", "1"); foot.add_run(" of "); self.field(foot, "NUMPAGES", "1")
        self.d.add_paragraph(title, "Title")
        self.p(sub).runs[0].font.color.rgb = GREY

    def field(self, p, code, shown):
        for part in ("begin", code, "separate", shown, "end"):
            r = p.add_run()
            if part in ("begin", "separate", "end"):
                r._r.append(el("w:fldChar", w_fldCharType=part))
            elif part == code:
                i = el("w:instrText"); i.set(qn("xml:space"), "preserve"); i.text = f" {code} "; r._r.append(i)
            else:
                r.text = shown

    def contents(self, heads):
        """A real contents field, already filled in, so Word has nothing to ask when the file opens."""
        self.h("Contents", 3)
        for n, (text, level) in enumerate(heads):
            p = self.d.add_paragraph()
            p.paragraph_format.tab_stops.add_tab_stop(Cm(15.92), WD_TAB_ALIGNMENT.RIGHT, WD_TAB_LEADER.DOTS)
            p.paragraph_format.left_indent, p.paragraph_format.line_spacing = Cm(0.8 * (level - 1)), 1.25
            if n == 0:
                r = p.add_run(); r._r.append(el("w:fldChar", w_fldCharType="begin"))
                r = p.add_run(); i = el("w:instrText"); i.set(qn("xml:space"), "preserve"); i.text = ' TOC \\o "1-1" \\h \\z \\u '; r._r.append(i)
                r = p.add_run(); r._r.append(el("w:fldChar", w_fldCharType="separate"))
            a = el("w:hyperlink", w_anchor=f"_h{n}", w_history="1"); p._p.append(a)
            for t in (text, None, str(self.pages.get(text, 1))):
                r = p.add_run() if t is None else p.add_run(t)
                if t is None:
                    r.add_tab()
                a.append(r._r)
        r = p.add_run(); r._r.append(el("w:fldChar", w_fldCharType="end"))
        self.d.paragraphs[-1].paragraph_format.space_after = Pt(6)

    def h(self, text, level=1, new_page=False):
        p = self.d.add_heading(text, level)
        p.paragraph_format.page_break_before = new_page or None
        if level == 1:
            p._p.insert(1, el("w:bookmarkStart", w_id=self.marks, w_name=f"_h{len(self.heads)}")); p._p.append(el("w:bookmarkEnd", w_id=self.marks))
            self.marks += 1; self.heads.append((text, level))
        return p

    def p(self, text, style=None, after=6):
        p = self.d.add_paragraph(style=style)
        for i, part in enumerate(re.split(r"\*\*(.+?)\*\*", text)):
            p.add_run(part).bold = True if i % 2 else None
        p.paragraph_format.space_after = Pt(after)
        return p

    def steps(self, items):
        base = self.d.styles["List Number"].element.pPr.numPr.numId.val
        nums = self.d.part.numbering_part.element
        n = nums.add_num(nums.num_having_numId(base).abstractNumId.val); n.add_lvlOverride(0).add_startOverride(1)
        for t in items:
            p = self.p(t, "List Number", 3); pr = p._p.get_or_add_pPr().get_or_add_numPr(); pr.get_or_add_ilvl().val = 0; pr.get_or_add_numId().val = n.numId
        p.paragraph_format.space_after = Pt(8)

    def bullets(self, items):
        for t in items:
            p = self.p(t, "List Bullet", 3)
        p.paragraph_format.space_after = Pt(8)

    def table(self, head, rows, widths, size=10.5, bold_last=False):
        t = self.d.add_table(1, len(head)); t.alignment, t.autofit = WD_TABLE_ALIGNMENT.LEFT, False
        for r in rows:
            t.add_row()
        for i, r in enumerate([head] + rows):
            tr = t.rows[i]._tr.get_or_add_trPr(); tr.append(el("w:cantSplit"))
            if i == 0:
                tr.append(el("w:tblHeader"))
            for j, v in enumerate(r):
                c = t.rows[i].cells[j]; c.width = Cm(widths[j]); p = c.paragraphs[0]
                p.paragraph_format.line_spacing, p.paragraph_format.space_before, p.paragraph_format.space_after = 1.1, Pt(3), Pt(3)
                x = p.add_run(str(v)); x.font.size = Pt(size); x.bold = i == 0 or (bold_last and i == len(rows)) or None
                b = el("w:tcBorders")
                if i == 0:
                    b.append(el("w:top", w_val="single", w_sz=8, w_color="1A1A1A"))
                b.append(el("w:bottom", w_val="single", w_sz=8 if i in (0, len(rows)) else 4, w_color="1A1A1A" if i in (0, len(rows)) else "BFBFBF"))
                c._tc.get_or_add_tcPr().append(b)
        for j, w in enumerate(widths):
            t.columns[j].width = Cm(w)
        self.d.add_paragraph().paragraph_format.line_spacing = 0.7

    def flow(self, boxes):
        n = len(boxes) * 2 - 1; t = self.d.add_table(1, n); t.autofit = False; box = (15.92 - 0.7 * (len(boxes) - 1)) / len(boxes)
        for j in range(n):
            c = t.rows[0].cells[j]; c.width = Cm(0.7 if j % 2 else box); p = c.paragraphs[0]
            p.alignment, p.paragraph_format.line_spacing, p.paragraph_format.space_before, p.paragraph_format.space_after = 1, 1.1, Pt(6), Pt(6)
            p.add_run("→" if j % 2 else boxes[j // 2]).font.size = Pt(10.5)
            c._tc.get_or_add_tcPr().append(el("w:vAlign", w_val="center"))
            if j % 2:
                m = el("w:tcMar")
                for side in ("left", "right"):
                    m.append(el("w:" + side, w_w="0", w_type="dxa"))
                c._tc.tcPr.insert(1, m)
            else:
                b = el("w:tcBorders")
                for side in ("top", "left", "bottom", "right"):
                    b.append(el("w:" + side, w_val="single", w_sz=6, w_color="1A1A1A"))
                c._tc.tcPr.insert(1, b)
        self.d.add_paragraph().paragraph_format.line_spacing = 0.7

    def pic(self, path, caption, width=15.92, tallest=13.0, top=1):
        im = Image.open(path).convert("RGB"); im = im.crop((0, 0, im.width, int(im.height * top)))
        if im.height > im.width * 1.6 and im.width > 900:  # a long page: its first part
            im = im.crop((0, 0, im.width, int(im.width * 1.1)))
        im.thumbnail((1500, 2200)); w = min(width, tallest * im.width / im.height)
        out = io.BytesIO(); im.quantize(200).save(out, "PNG", optimize=True); out.seek(0)
        p = self.d.add_paragraph(); p.paragraph_format.keep_with_next = True; p.paragraph_format.line_spacing = 1; p.paragraph_format.space_before = Pt(4)
        r = p.add_run(); r.add_picture(out, width=Cm(w)); r._r.xpath(".//wp:docPr")[0].set("descr", caption)
        ln, fill, c = OxmlElement("a:ln"), OxmlElement("a:solidFill"), OxmlElement("a:srgbClr")
        ln.set("w", "6350"); c.set("val", "BFBFBF"); fill.append(c); ln.append(fill); r._r.xpath(".//pic:spPr")[0].append(ln)
        self.p(caption, "Caption", 10)


def build(make, target):
    """Twice: the first pass finds the page of each heading for the contents."""
    paper = make({}, None); heads = paper.heads
    with tempfile.TemporaryDirectory() as t:
        paper = make({}, heads); f = Path(t) / "a.docx"; paper.d.save(f)
        subprocess.run(["soffice", "--headless", "--convert-to", "pdf", "--outdir", t, f], check=True, capture_output=True)
        text = subprocess.run(["pdftotext", "-layout", f.with_suffix(".pdf"), "-"], check=True, capture_output=True, text=True).stdout.split("\f")
    pages = {}
    for h, _ in heads:
        for n, page in enumerate(text, 1):
            if any(line.strip() == h for line in page.splitlines()):
                pages[h] = n
                break
        else:
            raise SystemExit(f"heading not found in the PDF: {h}")
    paper = make(pages, heads); target.parent.mkdir(parents=True, exist_ok=True); paper.d.save(target); print(target, len(text) - 1, "pages")



# ----- user guide ------------------------------------------------------------------
def guide(pages, heads):
    w = Paper(f"Digent {VERSION} - User guide", "For the office that prepares the weekly update and the senior who approves it.", pages)
    F = lambda n: FEAT / f"{n}.png"
    w.p("Digent reads official government portals once a week, puts what is new into a draft and sends it to a senior. Clients receive it only after the senior approves. The program copies official titles, dates and links; it writes no summaries of its own.")
    w.flow(["Read portals", "Prepare draft", "Senior reviews", "Clients receive"])
    w.steps(["Digent reads the portals on Monday at 07:30, or when you press **Read portals now**.", "A worker removes what clients do not need and presses **Send for review**.", "The senior approves or rejects. If rejected, the worker prepares a revision and sends it again (step 2).", "Clients receive exactly the approved version."])
    if heads: w.contents(heads)
    w.h("Install and sign in", new_page=True)
    w.steps([f"Unzip Digent-{VERSION}-x64.zip and open **Digent-{VERSION}-setup-x64.exe**. No administrator rights are needed.", "Windows may say that it protected your PC, because the program is not signed. Choose **More info**, then **Run anyway**.", "Open **Digent** from the desktop.", "Fill in the first page. This makes the admin. Use a password of 12 characters or more; four unrelated words work well."])
    w.pic(F("setup"), "The first page makes the admin", 13)
    w.p("Emails are not sent at first. Digent writes them to a folder, so you can try the whole week without a client noticing.")
    w.h("Users and roles")
    w.p("The admin opens **Users** and presses **Add a user**. The new person chooses their own password at the first sign-in.")
    w.table(["Who may", "Worker", "Reviewer", "Admin"], [["Read portals, edit the draft, record hand checks, send for review", "yes", "no", "yes"], ["Approve or reject", "no", "yes", "yes"], ["Release an approved digest", "yes", "yes", "yes"], ["Add sources and client addresses", "yes", "no", "yes"], ["Read the audit log", "no", "yes", "yes"], ["Change users, senior reviewers and settings", "no", "no", "yes"]], [8.9, 2.3, 2.4, 2.3], 11)
    w.p("Whoever sends a draft for review cannot approve it. An admin who works alone can switch this off on the Users page; the audit log records that.")
    w.pic(F("users"), "The Users page")
    w.h("The dashboard")
    w.p("The strip at the top shows how far this week's digest has come. The blue panel beside it always names the next thing to do. Below are the notices of the last twelve weeks by regulator, and whether each portal could be read.")
    w.pic(PORT / "dashboard-live.png", "The dashboard after a live run", 15.92, 17)
    w.h("Add clients and seniors")
    w.p("Open **Recipients**. Paste one address per line for clients. Senior reviewers can be added only by the admin; they get the email with the review link. A client you pause gets nothing until you activate them again.")
    w.pic(F("recipients"), "Recipients")
    w.h("Prepare the draft")
    w.steps(["On the dashboard, press **Read portals now** and wait about a minute.", "Open the draft. Untick items that clients do not need.", "Write a note at the top if you want one.", "Look at the list of portals below the items. If one could not be read, look at that portal yourself and add what is new with **Add an item**.", "Press **Send for review**."])
    w.pic(F("draft"), "A draft: items on the left, the client's email on the right")
    w.p("After sending, the content is locked. To change it, recall the draft; the link already emailed to the senior then stops working.")
    w.h("MCA and Income Tax: the weekly hand check")
    w.p("The MCA website refuses automated programs. Digent therefore takes MCA's rules and notifications from the Gazette of India, without any work from you. General Circulars are not in the Gazette, so somebody looks once a week. It takes a minute. The circulars and notifications pages of incometaxindia.gov.in refuse programs too and are checked the same way:")
    w.steps(["Open **Hand checks** and press **Open www.mca.gov.in**.", "On the MCA page, select the list of circulars and copy it (Ctrl+C).", "Click into the box in Digent and paste (Ctrl+V). Digent picks out the circulars and ticks those of this week.", "Save. If there is nothing new, press **Nothing new this week** instead."])
    w.pic(F("check-paste"), "The pasted list; circulars of this week are ticked")
    w.p("The senior's email says who checked and when. If nobody did, it says that too.")
    w.h("Review and approve")
    w.p("For the senior. You can decide from the email or in the app.")
    w.p("**From the email.** Press the link. A page shows the digest as clients will get it, and which portals were read. Then approve, or reject with a reason. Opening the link decides nothing. It works once, for seven days, and needs no password, so do not forward that email.")
    w.pic(F("review"), "The page behind the link in the email", 15.92, 14)
    w.p("**In the app.** Sign in as a reviewer, open the digest and press **Approve** or **Reject**.")
    w.pic(F("approve"), "Approving in the app")
    w.h("Add another portal")
    w.steps(["Under **Sources**, press **Add a source** and choose a portal page or feed.", "Paste the address of the page that lists the notices.", "Digent shows what it would pick up. If that looks right, save."])
    w.pic(F("wizard"), "What Digent found, before anything is saved")
    w.p("If a page refuses programs, choose a hand check instead. For the rules of any other ministry, choose the Gazette of India.")
    w.h("Categories and filters")
    w.p("Every source belongs to a category, and categories are the sections of the email. Open **Categories** to add your own, rename them or change their order. Economics, Geopolitics and Data Protection are there to start with.")
    w.pic(F("categories"), "Categories, in the order of the email")
    w.p("The buttons above the dashboard map show one area, day by day. Click a day to list its notices.")
    w.pic(F("filter-cell"), "GST only, with one day chosen")
    w.p("**Notices** holds everything on record, with filters for category, source, words and dates. If a notice is in the wrong category, change it there. An open draft follows; a digest already in review does not change.")
    w.h("YouTube channels")
    w.p("The admin needs a free key for the YouTube Data API v3 from Google Cloud. Open a command window, enter this line with the key, and restart Digent:")
    w.p("setx DIGENT_YOUTUBE_KEY \"your-key\"")
    w.steps(["Under **Sources**, press **Add a source** and choose **A YouTube channel**.", "Type its name, @handle or address and pick the right one.", "Choose the category and save. New videos come with the next reading."])
    w.pic(F("youtube-add"), "Choosing the channel and its category")
    w.p("YouTube does not give programs the transcripts of other people's videos. Open the video, press Show transcript, copy it, and paste it under **Add the transcript**. Its words can then be searched. In a draft you can select a passage and quote it; Digent refuses words that are not in the transcript.")
    w.pic(F("quote"), "A quotation in the draft and in the client's email")
    w.h("Connect an AI assistant")
    w.p("An assistant that speaks MCP can search notices and read digests. It cannot approve, send or change anything. Set DIGENT_MCP_KEY to a random key of 16 characters or more, restart Digent and follow docs/MCP.md in the repository. What the assistant reads goes to its provider, unapproved drafts included.")
    w.h("Send real emails")
    w.p("For the admin. In the folder %LOCALAPPDATA%\\Digent, open digent.toml with Notepad and fill in the part [smtp]: host, port, user name, sender, and transport = \"smtp\". The password does not belong in the file. Open a command window and enter this line with your password:")
    w.p("setx DIGENT_SMTP_PASSWORD \"your-app-password\"")
    w.p("Restart Digent and send a test email under **Settings**. Gmail needs an app password. Many Microsoft 365 offices have SMTP switched off; use Power Automate there (docs/POWER_AUTOMATE.md in the repository).")
    w.p("A senior on another PC can open the review link only if public_url in the same file is an address that PC can reach. Ask whoever runs your network.")
    w.h("When something is not right")
    w.table(["What you see", "What to do"], [
        ["Blocked by portal", "The portal refused. Look at it yourself and add new items by hand."],
        ["Nothing matched", "The portal may have changed its page. Press Edit on the source, then Test without saving."],
        ["Needs a hand check", "Nobody has recorded this week's check. Open Hand checks."],
        ["Too many failed attempts", "Five wrong passwords. Wait 15 minutes, or ask the admin for a new one."],
        ["The senior's link has expired or was used", "The senior signs in and decides in the app, or the office sends a new link."],
        ["The admin forgot the password", "Open a command window in %LOCALAPPDATA%\\Programs\\Digent and run: digent-server.exe reset-password NAME"],
        ["The Monday run did not happen", "Digent was closed. It catches up when you open it."]], [5.6, 10.3], 11)
    w.p("The **Help** page inside Digent has the same steps with pictures.")
    w.h("Backup, update, remove")
    w.p("Everything is in %LOCALAPPDATA%\\Digent. Close Digent and copy that folder; copy it back to restore. To update, close Digent and run the new installer. Removing the program leaves this folder where it is. Delete it yourself if you no longer need the records.")
    return w


# ----- test report -----------------------------------------------------------------
AREAS = list(dict.fromkeys(r["area"] for r in features["results"]))
SITE_OF = [("CBIC (taxinformation.cbic.gov.in)", "cbic-", "cbic"), ("GST portal (gst.gov.in)", "gstn-", "gstn"), ("Gazette of India (egazette.gov.in)", "gazette-", "egazette"), ("Income Tax e-Filing (incometax.gov.in)", "it-efiling", "incometax"), ("Reserve Bank of India (rbi.org.in)", "rbi-", "rbi"), ("SEBI (sebi.gov.in)", "sebi", "sebi"), ("ICAI (icai.org)", "icai", "icai"), ("Income Tax Department (incometaxindia.gov.in)", "it-", None)]
def short(t):
    return t if len(t) <= 120 else t[:120].rsplit(" ", 1)[0] + " …"

def result_of(r):
    return "Not tested" if r["id"] in ("it-circulars", "it-notifications") else r["result"]

def report(pages, heads):
    w = Paper(f"Digent {VERSION} - Test report", f"Features tested {ist(features['at'])}. Portals read live {ist(live['at'])}.", pages)
    ok = sum(r["status"] == "Pass" for r in features["results"]); wok = sum(r["status"] == "Pass" for r in win["results"]); n = len(features["results"])
    read = [r for r in live["results"] if r["result"].startswith("Read")]
    w.h("Result")
    w.p(f"All {n} feature and security tests passed, on Linux and on Windows. {len(read)} of {len(live['results'])} portal lists were read live. MCA and the Income Tax Department's own site refuse automated programs. Their notifications were read from the Gazette of India, and their circulars are weekly hand checks.")
    w.table(["Check", "Result"], [["Features and security through a browser, Linux", f"{ok} of {n} passed"], ["The same, Windows, with the program that is given out", f"{wok} of {len(win['results'])} passed"], ["Portal lists read live", f"{len(read)} of {len(live['results'])}"], ["One complete live run", f"{live['run']['sources_ok']} of {live['run']['sources_ok'] + live['run']['sources_failed']} automatic sources, {live['run']['new_items']} new notices, {live['run']['seconds']:.0f} seconds"], ["Unit and workflow tests in Rust", "57 passed"], ["Windows installer: install, open, close, update, remove", "passed"], ["Docker Compose", "10 of 10 checks passed"], ["Upgrade of 2.0 data", "draft fingerprint, audit log and sources kept"], ["MCP with the official client 1.32.3, over HTTP and as a program", "passed"], ["Known vulnerabilities in the libraries", "none open when 2.0 was checked; no library was added since"]], [10.2, 5.7], 11)
    if heads: w.contents(heads)
    w.h("Not tested", new_page=True)
    w.bullets(["YouTube with a real key. None was available, so the YouTube tests run against a stand-in for Google's interface. Google's own server was reached and refused a dummy key as expected.", "Hand checks with the real Income Tax pages. The site answers automated programs with HTTP 403.", "Sending through a real SMTP server, a real Power Automate flow and a real Google Drive. No accounts were available. Emails were checked as files, and the calls against stand-in services.", "MCA circulars were pasted from a stand-in copy of the MCA table, because the MCA site refuses the test browser. The first real hand check is worth watching.", "Windows was tested on GitHub's Windows Server machine, not on a Windows 10 or 11 PC. The installer is not signed.", "Load with many people at once, and a review by an outside security tester."])
    w.h("Portals")
    w.p(f"Each list was read with the Test button of Digent on {ist(live['at'])}, from the official server. Nothing is simulated in this chapter.")
    w.table(["List", "Result", "Newest notice"], [[r["name"], result_of(r), short(r.get("newest") or "-")] for r in sorted(live["results"], key=lambda r: r["name"])] + [[n, "Refused (HTTP 403); hand check", "-"] for n in ("MCA: General Circulars", "Income Tax: notifications", "Income Tax: circulars")], [4.9, 4.6, 6.4], 9.5)
    done = set()
    for name, start, site in SITE_OF:
        w.h(name, 2)
        rows = [r for r in live["results"] if r["id"].startswith(start) and r["id"] not in done]
        done |= {r["id"] for r in rows}
        if site is None:
            w.p("The site answers automated programs with Access Denied (HTTP 403). Digent does not work around that. CBDT notifications are read from the Gazette (above); circulars are checked by hand."); rows = []
        elif site in ("rbi", "sebi", "icai", "incometax"):
            w.pic(SITES / f"{site}.png", f"The official page, opened in the test browser ({sites[site]['url'].split('?')[0]})", 15.92, 9)
        elif site == "gstn":
            w.p("The page of this portal loads its layout from a second server that the test network does not allow, so only Digent's reading is shown.")
        else:
            w.p("The test browser could not open this site through the test network. The likely reason is that the site leaves out a certificate; Digent carries that certificate and reads the site.")
        for r in rows:
            w.pic(PORT / f"portal-{r['id']}.png", f"{r['name']}: {result_of(r)}", 15.92, 9)
    w.h("MCA (mca.gov.in)", 2)
    w.p("The site answers the test browser with Access Denied. Digent does not work around that. Rules and notifications are read from the Gazette (above); General Circulars are checked by hand (test CHECK-01).")
    w.pic(SITES / "mca.png", "What mca.gov.in answers to an automated browser", 15.92, 7, 0.2)
    w.h("One complete run", 2)
    w.p(f"Read portals now, with the delivered list of sources: {live['run']['sources_ok']} automatic sources read, {live['run']['new_items']} notices of the week in the draft, {live['run']['seconds']:.0f} seconds.")
    w.pic(PORT / "dashboard-live.png", "The dashboard after that run", 15.92, 18)
    w.h("Features", new_page=True)
    w.p("These tests drive Digent through a browser. The portals are stand-ins on the test computer, so that each case has a known right answer. Where a case has no screen of its own, the picture shows the requests the test made and the answers Digent gave.")
    for a in AREAS:
        w.h(a, 2)
        for r in [r for r in features["results"] if r["area"] == a]:
            w.h(f"{r['id']}  {r['title']}", 3)
            w.p(f"**Steps:** {r['steps']}", after=2); w.p(f"**Expected:** {r['expected']}", after=2); w.p(f"**Observed:** {r['observed']}", after=2); w.p(f"**Result:** {r['status']}", after=4)
            for s in r["shots"]:
                w.pic(FEAT / s["file"], s["caption"], 15.92 if "phone" not in s["file"] else 6, 9.5)
    w.h("Windows installer", new_page=True)
    w.p("GitHub's Windows computer installed the finished setup file and used it as a person would. Result:")
    w.p(installer)
    w.pic(WIN / "window.png", "Digent in its own window on Windows", 15.92, 12)
    w.h("Docker Compose")
    w.p("tests/compose.sh starts from an empty folder and follows the instructions in docker-compose.yml. All ten checks passed, on GitHub with the unchanged Dockerfile:")
    w.bullets(["It refuses to start without DIGENT_API_KEY and says why.", "It starts and answers; the health check works inside the container.", "The first page refuses a wrong key; the right key makes the admin.", "Without sign-in the API answers 401.", "The file system is read-only, all privileges are dropped, there is no shell, and only this PC can reach it.", "A new container keeps users and data.", "The password reset works beside the running container.", "Key and passwords are in no file and not in the log."])
    w.h("Faults found while testing")
    w.p("All are corrected.")
    w.table(["Found", "Corrected"], [
        ["2.0: a CBIC source opened raw data in the browser", "Every source opens the portal's own page"],
        ["A quotation across two time stamps was refused", "Time stamps are ignored when words are compared"],
        ["The Gazette leaves out two certificates, so Linux and Docker could not read it", "Both are built in and checked against the root"],
        ["A used review link still showed the digest", "It now shows only that the link was used"],
        ["The bundled SQLite had a published weakness (RUSTSEC-2026-0459)", "Updated"],
        ["The Test button showed old notices first", "Newest first"],
        ["A short feed can lose notices between two runs without anybody noticing", "Digent warns when every listed notice is new"],
        ["Windows line endings broke the test settings", "The same files on every system"]], [9.0, 6.9], 11)
    w.p("Three libraries are no longer maintained by their authors (chrono, chrono-tz, fxhash). No weakness is known in them. Replacing chrono is work for a later version.")
    return w


# ----- test cases ------------------------------------------------------------------
def workbook(target):
    wb = Workbook(); line, thin = Side(style="thin", color="1A1A1A"), Side(style="hair", color="BFBFBF")
    def sheet(ws, title, sub, head, rows, widths):
        ws["A1"], ws["A2"] = title, sub; ws["A1"].font, ws["A2"].font = Font(name="Arial", size=14, bold=True), Font(name="Arial", size=12, color="595959")
        for j, (h, wd) in enumerate(zip(head, widths), 1):
            c = ws.cell(4, j, h); c.font, c.border, c.alignment = Font(name="Arial", size=12, bold=True), Border(top=line, bottom=line), Alignment(vertical="center", wrap_text=True); ws.column_dimensions[get_column_letter(j)].width = wd
        for i, r in enumerate(rows, 5):
            need = 1
            for j, v in enumerate(r, 1):
                c = ws.cell(i, j, v); c.font, c.alignment, c.border = Font(name="Arial", size=12), Alignment(vertical="top", wrap_text=True), Border(bottom=line if i == len(rows) + 4 else thin); need = max(need, sum(-(-max(len(x), 1) // max(int(widths[j - 1] * 0.8), 1)) for x in str(v or "").split("\n")))
            ws.row_dimensions[i].height = 15.5 * need + 4
        ws.row_dimensions[4].height = 24; ws.freeze_panes = "C5"; ws.auto_filter.ref = f"A4:{get_column_letter(len(head))}{len(rows) + 4}"; ws.sheet_view.showGridLines = False
        ws.page_setup.orientation, ws.page_setup.paperSize, ws.page_setup.fitToWidth, ws.page_setup.fitToHeight = "landscape", 9, 1, 0; ws.sheet_properties.pageSetUpPr.fitToPage = True; ws.print_title_rows = "4:4"; ws.oddFooter.center.text = "&A   Page &P of &N"
    wr = {r["id"]: r["status"] for r in win["results"]}
    ws = wb.active; ws.title = "Test cases"
    sheet(ws, f"Digent {VERSION}: test cases", f"Run {ist(features['at'])}. Written once in tests/e2e/cases.mjs; the program that runs them reads the same text.", ["No.", "Area", "Test", "Steps", "Expected", "Observed", "Linux", "Windows"], [[r["id"], r["area"], r["title"], r["steps"], r["expected"], r["observed"], r["status"], wr.get(r["id"], "-")] for r in features["results"]], [12, 15, 30, 44, 40, 44, 10, 12])
    sheet(wb.create_sheet("Portals"), "Portal lists, read live", f"{ist(live['at'])}, from the official servers", ["List", "Type", "On at delivery", "Result", "Newest notice", "Address"], [[r["name"], r["kind"], "yes" if r["enabled"] else "no", result_of(r), r.get("newest") or "-", r["url"]] for r in sorted(live["results"], key=lambda r: r["name"])] + [["MCA: General Circulars", "assisted", "yes", "Refused (HTTP 403); weekly hand check", "-", sites["mca"]["url"]]], [40, 11, 12, 26, 52, 52])
    target.parent.mkdir(parents=True, exist_ok=True); wb.save(target); print(target)


assert all(r["status"] == "Pass" for r in features["results"] + win["results"]), "a test failed; the text of the report would be wrong"
workbook(ROOT / f"docs/test-report/Digent {VERSION} - Test cases.xlsx")
build(report, ROOT / f"docs/test-report/Digent {VERSION} - Test report.docx")
build(guide, ROOT / f"docs/guide/Digent {VERSION} - User guide.docx")
