/**
 * Digent -> Google Drive bridge.
 *
 * Deploy as a web app (Execute as: Me, Who has access: Anyone). Digent POSTs each
 * digest event here. This script:
 *   - checks the shared secret (Script property DIGENT_SECRET),
 *   - on digest.approved, saves the approved digest as an HTML file (and a PDF copy)
 *     in Drive under  <root>/<year>/<MM month>/,
 *   - appends one row per event to the "Digent log" Sheet in the root folder.
 *
 * Nothing here sends mail to clients. Approval stays in Digent.
 *
 * Script properties (Project Settings > Script properties):
 *   DIGENT_SECRET     required. Same value as DIGENT_GAS_SECRET on the Digent machine.
 *   DIGENT_FOLDER_ID  optional. Drive folder to file into. Blank = a "Digent" folder in My Drive.
 *   DIGENT_PDF        optional. "no" to skip the PDF copy.
 */

var LOG_SHEET_NAME = 'Digent log';
var LOG_HEADERS = ['Logged at', 'Event', 'Digest id', 'Subject', 'Status', 'Period', 'Items',
                   'Decided by', 'Note', 'SHA-256', 'File'];

function doPost(e) {
  var lock = LockService.getScriptLock();
  lock.waitLock(20000);
  try {
    var body = JSON.parse((e && e.postData && e.postData.contents) || '{}');
    var props = PropertiesService.getScriptProperties();
    var secret = props.getProperty('DIGENT_SECRET');
    if (!secret) return reply_({ ok: false, error: 'DIGENT_SECRET is not set in Script properties' });
    if (!safeEqual_(String(body.secret || ''), secret)) return reply_({ ok: false, error: 'secret does not match' });

    var root = rootFolder_(props);
    var fileUrl = '';
    if (body.event === 'digest.approved' && body.html) {
      fileUrl = saveDigest_(root, body, props.getProperty('DIGENT_PDF') !== 'no');
    }
    logRow_(root, body, fileUrl);
    return reply_({ ok: true, file: fileUrl || 'logged' });
  } catch (err) {
    return reply_({ ok: false, error: String(err && err.message || err) });
  } finally {
    lock.releaseLock();
  }
}

/** Health check: open the web app URL in a browser. Shows no data. */
function doGet() {
  return reply_({ ok: true, app: 'digent-drive-bridge', configured: !!PropertiesService.getScriptProperties().getProperty('DIGENT_SECRET') });
}

function saveDigest_(root, body, withPdf) {
  var when = new Date(body.period_end || body.emitted_at || new Date());
  var tz = Session.getScriptTimeZone();
  var year = childFolder_(root, Utilities.formatDate(when, tz, 'yyyy'));
  var month = childFolder_(year, Utilities.formatDate(when, tz, 'MM MMMM'));
  var base = safeName_((body.period_end || '') + ' ' + (body.subject || 'Digest')) + ' [' + String(body.digest_id).slice(0, 8) + ']';

  // Re-sending the same approval must not create duplicates.
  var existing = month.getFilesByName(base + '.html');
  if (existing.hasNext()) return existing.next().getUrl();

  var html = month.createFile(base + '.html', body.html, MimeType.HTML);
  html.setDescription('Digent digest ' + body.digest_id + ' sha256 ' + body.digest_sha256 +
                      ' approved by ' + (body.decided_by || ''));
  if (withPdf) {
    var pdf = Utilities.newBlob(body.html, MimeType.HTML, base + '.html').getAs(MimeType.PDF).setName(base + '.pdf');
    month.createFile(pdf);
  }
  return html.getUrl();
}

function logRow_(root, body, fileUrl) {
  var sheet = logSheet_(root);
  sheet.appendRow([
    new Date(), body.event || '', body.digest_id || '', body.subject || '', body.status || '',
    (body.period_start || '') + ' to ' + (body.period_end || ''), body.included_items || '',
    body.decided_by || body.approved_by || '', body.note || '', body.digest_sha256 || '', fileUrl || ''
  ]);
}

function logSheet_(root) {
  var files = root.getFilesByName(LOG_SHEET_NAME);
  var ss;
  if (files.hasNext()) {
    ss = SpreadsheetApp.open(files.next());
  } else {
    ss = SpreadsheetApp.create(LOG_SHEET_NAME);
    DriveApp.getFileById(ss.getId()).moveTo(root);
    var s = ss.getSheets()[0];
    s.appendRow(LOG_HEADERS);
    s.getRange(1, 1, 1, LOG_HEADERS.length).setFontWeight('bold').setFontFamily('Arial');
    s.setFrozenRows(1);
  }
  return ss.getSheets()[0];
}

function rootFolder_(props) {
  var id = props.getProperty('DIGENT_FOLDER_ID');
  if (id) return DriveApp.getFolderById(id);
  var it = DriveApp.getRootFolder().getFoldersByName('Digent');
  return it.hasNext() ? it.next() : DriveApp.getRootFolder().createFolder('Digent');
}

function childFolder_(parent, name) {
  var it = parent.getFoldersByName(name);
  return it.hasNext() ? it.next() : parent.createFolder(name);
}

function safeName_(s) {
  return String(s).replace(/[\\/:*?"<>|#%]+/g, ' ').replace(/\s+/g, ' ').trim().slice(0, 150);
}

function safeEqual_(a, b) {
  if (a.length !== b.length) return false;
  var diff = 0;
  for (var i = 0; i < a.length; i++) diff |= a.charCodeAt(i) ^ b.charCodeAt(i);
  return diff === 0;
}

function reply_(obj) {
  return ContentService.createTextOutput(JSON.stringify(obj)).setMimeType(ContentService.MimeType.JSON);
}

/** Run once from the editor to grant Drive and Sheets access and create the folder and log. */
function setup() {
  var root = rootFolder_(PropertiesService.getScriptProperties());
  logSheet_(root);
  Logger.log('Digent folder: ' + root.getUrl());
}
