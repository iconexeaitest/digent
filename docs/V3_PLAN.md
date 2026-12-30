# Version 3 plan

Agreed with the owner on 30 December 2026. Only 3.0 is approved for building. 3.1 and 3.2 are the direction, not yet an order.

## 3.0 Personal data

**Today (2.1).** Names and addresses are plain text in `recipients` and `users`, and reviewers' addresses in `review_tokens`. The audit log holds addresses in `recipients.added`, `recipient.removed` and `digest.sent`. Check for further places before starting: digests, dispatches, the mail outbox, program log, Power Automate and Drive payloads.

**Build**

1. Encrypt names and addresses of clients, seniors and users in the database with a well-known authenticated cipher from a maintained library. Looking up an address and refusing duplicates must still work (a keyed hash beside the encrypted value).
2. Keep the key outside the data folder: Windows' protected storage (DPAPI) for the desktop app, an environment variable or Docker secret elsewhere. Never write it to the data folder or the log.
3. A recovery copy of the key. The admin must confirm having saved it before existing data is encrypted. Without the key Digent says so and does not start with empty lists.
4. New audit entries name a client by number, never by address.
5. The old audit log cannot be edited without breaking its chain. Archive it apart, keep it verifiable, and start a new one that records the hash of the old one's last entry.
6. "Erase this client": removes name and address, keeps the number and the record of what was sent. A retention period for removed clients, set by the admin.
7. Mask addresses on screen; show in full to those who may edit them.
8. Upgrade from 2.1 data, with a backup first. An interrupted upgrade must leave usable data. Old plain text must also be gone from free pages, the WAL and any backup Digent made itself, or the admin must be told where it remains.

**Unchanged.** No client email without an approval bound to the SHA-256 of that draft. The database triggers stay. Emails travel over TLS as now; single messages are not encrypted, because most clients could not open them.

**Tests.** Allowed and refused cases for each item: no address in any file of the data folder, wrong or missing key, erase, interrupted upgrade, both audit chains verified. Then the existing suites, Windows and Docker.

**Law.** The DPDP Act 2023 and Rules 2025 are the reason for this version. Check the wording and the commencement dates against the official text before the documents cite them. Do not claim that Digent makes an office compliant.

## 3.1 Compliance calendar for each client (later)

Client profile, a due-date master with an official link for every date, fixed and visible matching rules, approval of the master and of a client-by-client table, corrections when a due date is extended. GST, TDS and income tax, PF and ESI first. A client with an incomplete profile is held back and listed, never sent a partial calendar.

Open: may one client have several GSTINs (assumed yes)? Does the office have a due-date list it trusts?

## 3.2 (later)

ROC and state items such as professional tax. "Filed or not filed" tracking is left out.
