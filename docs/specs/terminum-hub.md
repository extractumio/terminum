# terminum — Message Hub

## 0. Metadata

| Field | Value |
|---|---|
| Version | 1.0 |
| Status | internal pilot |
| Author | Terminum |
| Date and change log | See the git history of this specification. |

## 1. Overview

An owner has to watch several inboxes. Alex opens Hub, sees a payment alert before a newer digest,
reads its thread and attached log, and answers one request. The sender can collect the decision after a restart.

## 2. Scope and non-goals

One owner's external conversations on one server. Keep Kanban reports and the Messages history independent.
No global permission for agents, cross-account thread matching, command execution, public listener, automatic AI,
general plugin loader or generic form language. Adapters run separately so the server needs no provider secrets.
No promise of a complete mirror, exactly-once remote delivery, or multi-user isolation.

## 3. Assumptions, dependencies, open questions

| ID | Assumption | Owner | Status |
|---|---|---|---|
| AS-307 | Signed-in browsers and the server OS account are trusted. | Owner | required |

| ID | Dependency | Owner | Status |
|---|---|---|---|
| DEP-307 | Private state directory, SQLite and Unix sockets. | Server | present |
| DEP-308 | Provider app permissions and managed OAuth credentials. | Operator | required for live access |

| ID | Question | Owner | Status | Decision |
|---|---|---|---|---|
| OQ-307 | Who runs OAuth for a public distribution? | Maintainer | open | Internal pilot uses operator-managed grants. |

## 4. Acceptance cases

| ID | Priority | Case |
|---|---|---|
| AC-307 | [MUST / P0] | The owner adds and disables isolated connections in Hub settings. |
| AC-308 | [MUST / P0] | A service posts once and reads only its own results over HTTP or MCP. |
| AC-309 | [MUST / P0] | The Inbox ranks conversations by impact, severity and urgency and explains each rank. |
| AC-310 | [MUST / P0] | The owner answers a particular request once, even across tabs and restarts. |
| AC-311 | [SHOULD / P1] | The reader shows history, drafts and inert attachments on computers and phones. |
| AC-312 | [SHOULD / P1] | Slack, Jira Cloud and Gmail adapters feed selected conversations and route replies. |
| AC-313 | [SHOULD / P1] | A registered bridge delivers decisions without guessing after a timeout. |

## 5. BDD scenarios

### AC-307 — Connections [MUST / P0]

```gherkin
Scenario: AC-307 happy path — two workspaces
  Given a signed-in owner on /hub/
  When the owner adds Studio and Partners under the gear
  Then each gets its own random credential shown once and a priority ceiling of P2
  And no connector is started by the browser

Scenario: AC-307 failure — revocation
  Given a pending request and an open MCP session for Studio
  When the owner revokes Studio
  Then its next call gets 401 and the pending request is cancelled
  And Partners keeps working and old Studio messages cannot receive new replies

Scenario: AC-307 edge — a name in use
  Given Studio exists
  When the owner adds another connection named Studio
  Then it gets 409 "Connection name already used." and no credential
  And Studio can be deleted only once revoked; then its name can be added again as a new connection
```

### AC-308 — Ingress [MUST / P0]

```gherkin
Scenario: AC-308 happy path — retry across transports
  Given Studio posts event build-847 using the example in section 9
  When it repeats the request through hub_post_message
  Then both results carry the same message ID and only one row exists

Scenario: AC-308 failure — collision or wrong caller
  When Studio reuses build-847 with different text
  Then it gets 409 and the original remains unchanged
  And Partners gets 404 for Studio's result and an unauthenticated caller gets 401

Scenario: AC-308 edge — malformed request
  When a choice ID repeats or the request specifies a callback URL
  Then the service gets 400 or 422 without a new row
```

### AC-309 — Attention [MUST / P0]

```gherkin
Scenario: AC-309 happy path — deadline
  Given a trusted P0-capable source with a critical 2/3/1 alert due in 31 minutes
  When 30 minutes remain
  Then the next list shows P0, ahead of a newer digest, with the three scores and ceiling
  And opening the conversation does not resolve it

Scenario: AC-309 edge — unrelated updates
  Given two pending requests in build-847 and a later digest
  When the owner answers the most urgent one
  Then the remaining pending request supplies the row's summary and reply target
  And a P2-only sender cannot promote its message to P0 by text or hints
```

### AC-310 — Replies [MUST / P0]

```gherkin
Scenario: AC-310 happy path — pull
  When the owner confirms Hold for build-847
  Then the requesting service can read answered and hold by message ID after restart
  And the page says the answer is saved, without claiming external execution

Scenario: AC-310 failure — concurrent decision
  When two browsers choose different answers to the same request
  Then exactly one commits and the other gets 409 with its draft intact
  And a retry of the same accepted intent and answer returns the saved result

Scenario: AC-310 edge — expiry
  When server time reaches expires_at at the reply transaction after acquiring its write lock
  Then the reply gets 409 and the service sees expired even without a timer
  And an earlier cancellation remains cancelled
```

### AC-311 — Reading [SHOULD / P1]

```gherkin
Scenario: AC-311 happy path — reader width
  Given a window wider than 860 px and no saved Hub split
  Then the Inbox and reader each occupy half the space left by the shared splitter band and any docked preview
  When the owner drags the divider horizontally or focuses it and uses Left or Right
  Then the reader changes width and keeps its share across reloads in this browser
  And both panes stay usable as the window changes size or a file opens
  And double-clicking the divider restores equal widths

Scenario: AC-311 edge — phone
  Given a window at most 860 px wide
  Then the Inbox and reader use separate full-width views with no divider
  And returning to a wide window restores the chosen split

Scenario: AC-311 happy path — file
  When the owner opens checkout.md while drafting an answer
  Then the text is readable beside the conversation or over it on a phone
  And closing it restores the draft for the selected message only

Scenario: AC-311 edge — an older request
  Given a pending question followed by 53 informational events in its thread
  When the owner opens that conversation
  Then the winning request is visible alongside the latest page
  And No reply cancels that question without sending a response

Scenario: AC-311 failure — changed view
  When a user filter removes the current conversation
  Then the old editor and file close and the draft stays associated with its message
  And an older response cannot redraw them
  And archiving a thread with an outstanding request returns 409
```

### AC-312 — Providers [SHOULD / P1]

```gherkin
Scenario: AC-312 happy path — explicit destinations
  Given a channel thread, an issue and an email in three configured accounts
  When the owner answers each
  Then the adapter addresses the channel root, the issue by ID and the selected email recipient respectively
  And replies from the owner do not generate new requests

Scenario: AC-312 failure — changed access
  When the selected account or reply address no longer matches the original
  Then the adapter refuses delivery and shows failed
  And it never changes identity or broadens the audience
```

### AC-313 — Delivery [SHOULD / P1]

```gherkin
Scenario: AC-313 happy path — registered destination
  When a configured bridge claims a saved decision and receives a positive receipt
  Then its service can mark that answer delivered and the owner sees the status

Scenario: AC-313 edge — local state loss
  Given a bridge has registered its destination
  When a restart tries to bind a different destination to the same connection
  Then the server rejects the change before any claim

Scenario: AC-313 failure — lost receipt
  When a bridge stops after claiming or loses a provider response
  Then the owner sees an unconfirmed delivery
  And restart cannot claim the same decision again

Scenario: AC-313 failure — a webhook destination
  Given an operator's Webhook connection
  When its endpoint is not HTTPS on port 443, or carries credentials, a query or a fragment
  Then the bridge stops with "Use an HTTPS destination on port 443 without credentials, query or fragment." and claims nothing
  And a signing secret under 32 bytes stops it with "Use a signing secret of at least 32 bytes."
  When the endpoint's host resolves to any address that is not public
  Then the delivery fails with "Webhook requires a public address." and nothing is sent
  When it delivers a claimed answer
  Then it connects only to the address it checked, follows no redirect, and signs the body with Hub-Timestamp, Hub-Delivery and Hub-Signature (hex HMAC-SHA256 of the timestamp, a dot, the delivery ID, a dot and the body)
```

## 6. Flow and sequence diagrams

```mermaid
sequenceDiagram
  participant A as Adapter or MCP
  participant H as Hub
  participant U as Owner
  A->>H: Post immutable event
  H-->>A: Committed ID
  U->>H: Read ranked thread
  U->>H: Confirm one message
  A->>H: Pull result
  H-->>A: Saved answer
  A->>H: Claim and report delivery if forwarding
```

AC-307 through AC-313 share the same transaction boundary. Only the signed-in owner answers.
The adapter can fetch an answer after disconnecting. No request waits on a human.

## 7. Current behavior and gaps

| Cases | Surface | Gap or limit | Evidence |
|---|---|---|---|
| AC-307, AC-309, AC-311 | Page | Drafts survive selection changes in the open page only. File preview covers one plain text attachment. | web/static/hub.js `drafts` |
| AC-312 | Connectors | A Webhook's refused delivery records no receipt and stays unconfirmed, while AC-312 says a refused delivery shows failed. | scripts/hub/bridge.py (the receipt after `deliver`) |
| AC-308, AC-310 | Service | 10,000 events per connection. Remote producers need a local relay. | terminumd/src/hub/service.rs:32 |
| AC-312, AC-313 | Connectors | Real tenant access needs DEP-308. Provider web login for public distribution remains OQ-307. | SECURITY.md "Message Hub" |

Follow-up coverage under AC-312 includes reply-all with visible To and Cc, Jira transitions with current
required fields, scoped provider file retrieval, edits and deletion, access-loss reconciliation and gap recovery.
Never expose these operations before their destination and permissions can be verified.

## 8. Recommendation and ownership

The server owns a separate database, authorization and ordering. The page owns presentation.
The operator runs one adapter per account. A process using the service API is the plugin boundary.
Loading third-party code inside the terminal server would give it the owner's terminal privileges.

## 9. Technical details and specifications

**Isolation (AS-307).** Private hub.sock accepts HTTP with a per-connection bearer only. Store its SHA-256 verifier.
Keep this socket separate from the CLI socket and the owner routes under /api/hub. No request bodies or
credentials in logs. Revocation prevents new work, preserves history until explicit deletion and cannot recall an answer already pulled.
Deleting a connection removes its history and verifier. Recreating the name creates a separate namespace.
The DB opens on demand. A store failure, or its lock held for 2 s, returns 503
"Hub storage unavailable." and leaves other sections usable. The socket takes 16 connections at once, one request
each (one more is closed unread); a request's head, then its body and answer, get 5 s each (408).

**Example** POST /v1/messages, JSON up to 64 KiB, timestamps in Unix seconds UTC.

```json
{"event_id":"build-847","thread_key":"build","title":"Release 847","text":"Open the window?",
 "impact":2,"severity":1,"urgency":2,"response":{"kind":"choice","choices":[{"id":"hold","label":"Hold"},{"id":"open","label":"Open"}]}}
```

A co-located process connects to hub.sock (remote services need a local relay).
MCP reads TM_HUB_TOKEN from the client process environment. A revoked caller sees no tools and a tool error.
Sample the clock and check the credential after acquiring the database write lock. Cancel and revoke affect
pending rows only. Replay identical accepted intents after expiry, reject all other attempts with 409.
The service identity comes only from the credential. event_id is the idempotency key for the life of that connection.
The first commit returns 201. Equivalent normalized data returns 200 with the same ID. Messages are immutable.
thread_key defaults to event_id. Response kinds are none (default), text and choice (2–8 distinct options).
A due_at affects ordering only. An optional expires_at closes a request. GET /v1/messages/{id}/response
returns the state (none, pending, expired, cancelled or answered) and any saved answer. POST /v1/messages/{id}/cancel
cancels a pending request. The stdio profile `terminum hub mcp` offers hub_post_message, hub_get_response and
hub_cancel_request only for a valid connection. Access is checked on every call. Ordinary agent tools have no Hub access.

**Rank.** Scores range from 0 to 3. Defaults are 1 for missing scores. Impact measures reach, severity measures damage,
urgency measures delay. Raise urgency to at least 2 within four hours and 3 within 30 minutes, including overdue.
P0 needs critical=true, impact ≥2, severity 3 and urgency 3. P1 needs total ≥7, severity 3 or an immediate request.
P2 needs total ≥4 or a request. Otherwise P3. Apply the connection ceiling, then the owner's per-message override.
Compare all pending requests with the latest informational event. Each thread_key is one topic. A newer
informational event supersedes the older one, so send unrelated digests under a separate key.
An immediate request has effective urgency 3. Closed requests fall back to P3 and only represent
a thread with no open request or informational event. Show each pending question with its own reply target.
Sort rows by effective priority, earliest due time (missing last), pending first, then newest receive sequence.
A new event restores an archived conversation. The interface explains the rank, marks visible events read and supports archive and restore.
No reply cancels a single pending request. It races with an answer under the same lock.
Load the most recent 50 messages plus the selected request if older. Older pages are available on demand.

**Safety.** The text and one optional plain text file within the 64 KiB limit are inert. No path resolution or remote resources.
A send names an immutable message ID and client intent. Confirm choices using the owner-set service name,
original question and stable choice ID. Check state and identity inside the write transaction.
The service can collect a saved answer repeatedly. Only a successful one-time claim permits a forwarding attempt.
A lost receipt is unconfirmed until reconciled. A backup must be restored with bridges stopped and pending replies reviewed.

**Provider boundary.** Internal pilot adapters poll explicitly selected channels, issues or labels. Pin the account
and destination, revalidate before publishing, exclude self and reject ambiguous recipients and restricted comments.
Slack uses channel and root timestamp, Jira uses the stable issue ID, Gmail uses the selected message and thread headers.
A bridge uses POST /v1/messages/{id}/claim then POST /v1/messages/{id}/receipt
with delivered or failed. A claim belongs only to that connection. Block archive while unconfirmed.
GET /v1/probe identifies the connection. POST /v1/bind pins a hash of the operator configuration on first use.
GET /v1/answers returns up to 100 unclaimed answer message IDs scoped to the caller.
The bridge owns its checkpoint. On failure it stops with a diagnostic. The [operator guide](../USAGE.md#message-hub)
lists partial coverage. Provider checkpoints and pending events require separate cleanup after revocation. No inference from matching subjects or task names.
A webhook is a fixed operator destination, never supplied by a message. Provider-specific OAuth setup, permissions,
partial sync and retention must be reviewed before handling personal data.

## 10. Delivery stages

| Stage | Cases | What the owner can do |
|---|---|---|
| Stage 1 | AC-307, AC-308, AC-309, AC-310 | Answer a ranked service request and have its sender collect it. |
| Stage 2 | AC-311, AC-312, AC-313 | Read attachments and answer connected services through an adapter. |

## 11. Checklist with Definition of Done

- [x] AC-307 — Isolated connections and revoked discovery in web/test/e2e_livehub.mjs; a name in use in `ac307_a_name_in_use`.
- [x] AC-308 — Cross-transport retries and wrong callers in web/test/e2e_livehub.mjs.
- [x] AC-309 — deadlines_and_mixed_thread in terminumd/src/hub/tests.rs and web/test/e2e_livehub.mjs.
- [x] AC-310 — competing_answers_and_single_claim and invalid_or_expired in terminumd/src/hub/tests.rs.
- [x] AC-311 — Drafts, files and filtering in web/test/e2e_livehub.mjs. Resizing in web/test/e2e_hubsplit.mjs.
- [ ] AC-312 — Isolated fixtures in scripts/tests/test_hub.py. Pilot accounts require DEP-308.
- [x] AC-313 — Delivery and receipt loss in scripts/tests/test_hub.py and terminumd/src/hub/tests.rs; the webhook's destination and signature in `test_webhook`.
