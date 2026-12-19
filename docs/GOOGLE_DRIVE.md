# Google Drive archive (Apps Script)

Digent can file every approved digest in Google Drive and keep a running log in a
Google Sheet. It does this through a small Apps Script that you deploy in your own
Google account. Digent never holds a Google password or token; it only knows the
script's web app URL and a shared secret.

What the script does on each call:

| Event from Digent | Drive | Sheet "Digent log" |
|---|---|---|
| `digest.review_requested` | nothing | one row |
| `digest.approved` | saves the digest as `.html` and `.pdf` in `Digent/<yyyy>/<MM Month>/` | one row with the file link |
| `digest.rejected` | nothing | one row with the reason |
| `digest.sent` | nothing | one row |

Re-sending the same approval does not create a second file. Nothing in the script
mails clients; approval and release stay in Digent.

## 1. Create the script

1. Open https://script.google.com and choose **New project**. Name it `Digent bridge`.
2. Replace the contents of `Code.gs` with `integrations/google-apps-script/Code.gs` from this repository.
3. **Project Settings** → tick **Show "appsscript.json" manifest file in editor**, then replace that file with `integrations/google-apps-script/appsscript.json`.
4. **Project Settings → Script properties** → add:
   - `DIGENT_SECRET`: a long random string (32+ characters). Keep a copy for step 3.
   - `DIGENT_FOLDER_ID` (optional): the ID of the Drive folder to file into (the part after `/folders/` in its URL). Leave it out to use a `Digent` folder in My Drive.
   - `DIGENT_PDF` (optional): `no` to skip the PDF copy.
5. In the editor, choose the `setup` function and press **Run**. Google asks for Drive and Sheets access for your own account; allow it. The log shows the folder link.

## 2. Deploy it as a web app

1. **Deploy → New deployment → Web app**.
2. **Execute as: Me**. **Who has access: Anyone**. Digent calls the script without a Google sign-in, so "Anyone" is required; the shared secret is what keeps others out. The URL is long and unguessable; treat it like a password.
3. Copy the **Web app URL** (it ends in `/exec`). Opening it in a browser shows `{"ok":true,...,"configured":true}`.

After editing the script later, use **Deploy → Manage deployments → Edit → New version**; the URL stays the same.

## 3. Tell Digent

Set two environment variables on the machine running Digent and restart it:

```powershell
setx DIGENT_GAS_URL "https://script.google.com/macros/s/.../exec"
setx DIGENT_GAS_SECRET "the same string as DIGENT_SECRET"
```

For Docker, put them in `.env`. **Settings** in the app shows "Google Drive (Apps Script): Set". The next review request appears as a row in the Sheet; the first approval creates the year and month folders.

## Troubleshooting

Each call is recorded under **Deliveries** on the digest page as `google_apps_script`.

| Shown | Cause |
|---|---|
| `Apps Script refused: secret does not match` | `DIGENT_GAS_SECRET` and the `DIGENT_SECRET` script property differ |
| `Apps Script did not return JSON` | The deployment is not set to "Anyone", or the URL is the editor URL, not the `/exec` one |
| `HTTP 404` | The deployment was archived; deploy again and update `DIGENT_GAS_URL` |

A Drive failure never blocks or undoes a client release. Fix the cause, and later
events are filed normally; past digests can be saved by hand from the digest page
preview.
