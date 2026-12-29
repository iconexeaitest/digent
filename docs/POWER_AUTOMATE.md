# Power Automate recipes

Digent talks to Power Automate in both directions:

- **Outbound.** Digent sends events to a flow, either as an HTTP POST to the flow's trigger URL or as a JSON file in a watched folder.
- **Inbound.** A flow calls Digent's API to start a run or to record a senior's decision.

For inbound calls, Power Automate (a cloud service) must be able to reach Digent. Two ways to do that:

- **Digent on a server or VM** with a public HTTPS address (put it behind a reverse proxy such as Caddy or IIS), plus `DIGENT_API_KEY`.
- **Digent on an office PC**: use the outbound folder channel with the OneDrive connector, and let seniors approve by email link on the office network. No inbound access is needed.

The key can start runs, prepare and release digests, and record a decision. `reviewer` in a decision must be the email of a senior in Recipients or of a user who may approve, and not the person who sent the draft for review; anything else is refused.

## Events Digent sends

Each event is a JSON object with `event`, `emitted_at`, `app`, `digest_id`, `digest_sha256` and `subject`, plus:

| event | Extra fields | Typical use |
|---|---|---|
| `digest.review_requested` | `reviewers`, `included_items`, `review_page`, `decision_api`, `html`, `text` | Post to Teams, or start a Teams Approval |
| `digest.approved` / `digest.rejected` | `decided_by`, `note` | Notify the office channel |
| `digest.release` | `clients` (array), `approved_by`, `html`, `text` | Send the client email from a shared Outlook mailbox |

`digest.release` is only sent when `[digest] client_channel` is `power_automate` or `both`, and only after approval. Digent's own database refuses to record a client delivery for a digest that is not approved.

---

## Flow 1: Send the approved digest from Outlook (no SMTP needed)

This is the best route for Microsoft 365 tenants that block SMTP AUTH.

1. In Power Automate, create an **Instant cloud flow** with the trigger **When an HTTP request is received**.
2. Paste this as the *Request Body JSON Schema*:
   ```json
   {"type":"object","properties":{
     "event":{"type":"string"},"digest_id":{"type":"string"},"digest_sha256":{"type":"string"},
     "subject":{"type":"string"},"html":{"type":"string"},
     "clients":{"type":"array","items":{"type":"string"}},
     "reviewers":{"type":"array","items":{"type":"string"}},
     "review_page":{"type":"string"},"decided_by":{"type":"string"},"note":{"type":"string"}}}
   ```
3. Add **Condition**: `event` is equal to `digest.release`.
4. In the *Yes* branch, add **Apply to each** over `clients`, containing **Send an email (V2)** (Office 365 Outlook):
   - To: `Current item`
   - Subject: `subject`
   - Body: `html` (switch the body field to code view `</>` first)
   - From (Send as): your shared mailbox, if you have one
5. Save. Copy the generated **HTTP POST URL**.
6. On the Digent machine, set the URL as an environment variable. It contains a signature, so treat it as a password:
   ```powershell
   setx DIGENT_PA_WEBHOOK_URL "https://prod-00.westindia.logic.azure.com/workflows/..."
   ```
7. In `digent.toml`, set `client_channel = "power_automate"`, then restart Digent.

## Flow 2: Senior approves in Teams

1. Use the same HTTP-trigger flow, or a second one. Add a condition `event` = `digest.review_requested`.
2. Add **Start and wait for an approval**:
   - Approval type: *Approve/Reject – First to respond*
   - Title: `subject`
   - Assigned to: `join(triggerBody()?['reviewers'], ';')`
   - Details: `Open the draft: ` + `review_page`
3. Add **HTTP** (premium connector):
   - Method `POST`, URI `https://<your-digent-host>/api/digests/@{triggerBody()?['digest_id']}/decision`
   - Headers: `X-Api-Key` = your key, `Content-Type` = `application/json`
   - Body:
     ```json
     {
       "decision": "@{toLower(outputs('Start_and_wait_for_an_approval')?['body/outcome'])}",
       "digest_sha256": "@{triggerBody()?['digest_sha256']}",
       "reviewer": "@{first(outputs('Start_and_wait_for_an_approval')?['body/responses'])?['responder/email']}",
       "note": "@{first(outputs('Start_and_wait_for_an_approval')?['body/responses'])?['comments']}"
     }
     ```
   The outcome is `Approve` or `Reject`, and Digent accepts either word in any case. If the draft was edited or recalled in the meantime, the hash no longer matches. Digent then answers `409` and records nothing.

## Flow 3: OneDrive folder (no inbound access, no premium connector)

1. In `digent.toml`, set `outbox_dir = "C:\\Users\\you\\OneDrive - Firm\\Digent"` (any synced folder).
2. Create an **Automated cloud flow** with **When a file is created (OneDrive for Business)** on that folder.
3. Add **Get file content**, then **Parse JSON** (use the schema from Flow 1).
4. Branch on `event`, as in the flows above. Typical branches: post `review_requested` to a Teams channel, and send `release` through Outlook.

## Flow 4: Trigger a run on your own schedule

To control the schedule from Power Automate or Windows Task Scheduler instead of Digent's own cron:

- Set `[schedule] enabled = false`.
- Cloud flow: **Recurrence** → **HTTP** `POST https://<host>/api/runs` with body `{"submit": true, "wait": true}`. The response is the run summary.
- Power Automate Desktop or Task Scheduler on the same PC: run `C:\Digent\digent.exe --config C:\Digent\digent.toml run --submit`.
