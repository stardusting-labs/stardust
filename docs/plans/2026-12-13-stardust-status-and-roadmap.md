# Stardust status and roadmap

Date: 2026-12-13

Client baseline: `stardust` commit `14ef35a` (`origin/main`).

Server contract baseline: `rust-orbit` commit `d87f71e07a5f1b7369c53fc873020ba7c47f2f26`, `docs/contracts/stardust-desktop-api-v1.md`.

This report covers the desktop product, the HelloOrbit desktop API, the open
client drafts, and the mobile questions. It does not enable a server flag, a
client feature, a microphone, or a download page.

## Executive summary

Stardust already works as a local desktop companion for demo data and for the
older sign-in path. The pet, schedule, bubble, tray, notifications, settings,
autostart, and local integration code are present. CI builds the workspace on
Linux, macOS, and Windows. Only Linux runs the full test and lint gate.

The product is not ready for a general user release. HelloOrbit calls the
staging API a default-off surface. Its routes are not on the preview host. The
client calls two session operations that are not in the contract. Real staging
sign-in, refresh, sign-out, and alert reads still need end-to-end evidence. The
current voice draft also expects an answer service, but the server contract
returns only a transcript.

The next five steps are:

1. Make the client and the HelloOrbit contract agree, then prove the device
   flow against staging.
2. Make sign-in, refresh, sign-out, and reconnect behave as one reliable
   session state machine.
3. Make alert delivery controllable and observable, with no duplicate or
   silent sends.
4. Make the desktop app accessible and installable for a small external
   preview.
5. Keep voice as a default-off experiment until the server and product
   contracts agree on what it returns.

Mobile comes after these steps. It needs a native shell and a new mobile
contract. It must not change the desktop trust boundaries by accident.

## Current architecture

### Responsibility split

| Part | Owner | Current responsibility |
| --- | --- | --- |
| Pet, tray, bubble, settings, sign-in window, notifications, autostart | `stardust` | Native windows, input, local display, and OS integration |
| Schedule, quiet hours, check state, alert policy, config, token rules | `stardust-core` | Platform-neutral product logic with unit tests |
| HTTPS, device sign-in, status, alerts, refresh, revoke, integrations | `stardust-core` | HTTPS JSON calls, response limits, errors, and keychain-related flows |
| Microphone dependency | `stardust` | `cpal 0.18.2` is in the dependency tree. No production capture flow is wired on `origin/main` |
| Device grant, bearer check, organization scope, status counts, stored alerts | HelloOrbit staging | Device approval, 300-second bearer, status, alerts, and optional transcript |
| Schedule and pet state | Stardust | The server states that `schedule_owner` is always `client` |

The client uses `ureq` with Rustls. It does not use a WebView for the current
pet or settings UI. HelloOrbit says that selecting an alert opens an existing
workspace page in the browser. The server does not store the desktop bearer.

### Data and trust boundaries

- The config file holds the schedule, pet state, integration ids, public host
  data, and other local settings. It does not hold the ORBIT bearer.
- The OS keychain holds the access token, an optional refresh token, and
  enabled integration secrets.
- `--demo` must use local samples and make no network call. The current
  integration path breaks this boundary, as described below.
- A pet workspace link opens only an HTTPS path on the configured host.
  Integration sends are separate. Slack OAuth opens Slack's authorization
  page and calls Slack's token endpoint.
- The server derives organization scope from the bearer. It accepts no
  organization query parameter for status or alerts.
- Device and user codes, and bearers, must not appear in logs. Voice audio and
  transcripts must not be stored by the server.
- Stardust sends no telemetry.

### Contract surface

The HelloOrbit contract defines:

- `POST /api/pqc/v1/account/device/code`
- `POST /api/pqc/v1/account/device/approve`
- `POST /api/pqc/v1/account/device/token`
- `GET /api/pqc/v1/desktop/status`
- `GET /api/pqc/v1/desktop/alerts`
- `POST /api/pqc/v1/desktop/voice/turn`, as a separate draft

The contract has no refresh grant and no revoke route. The client currently
uses `POST /api/pqc/v1/account/device/token` with a `refresh_token` grant and
`POST /api/pqc/v1/account/device/revoke`. HelloOrbit has no cancel-device-code
route. Local cancel therefore stops polling but cannot revoke the code.

The contract says the device and user codes last 600 seconds. The bearer lasts
300 seconds. The poll interval starts at 5 seconds. `slow_down` adds 5 seconds,
up to 30 seconds. A grant is single use. The server stores only hashes of the
device code and normalized user code.

### Adjacent server surfaces

Two other server surfaces matter to this roadmap, but neither belongs to the
Stardust desktop contract.

**Workspace Pulsar Voice.** `rust-orbit` has a signed-in web route at
`POST /api/pqc/v1/workspace/pulsar/turn`. It needs the `ag-ui` build feature
and `ORBIT_PULSAR_VOICE_GENUI_V1=1`. The browser turns speech into text and
sends text only. The server answers with AG-UI events. The current host has no
speech or model provider, so the staging route answers `pulsar_unavailable`.
It uses the browser session and current-owner checks, not the desktop bearer.
The optional `ORBIT_AI_RAILS_V1` flag checks input and output. Voice metering
has a separate `ORBIT_PQC_VOICE_CREDITS_V1` path. This is a useful base, but it
is not a working provider-backed service.

**Control-room Signals.** `GET /api/pqc/signals` sits behind
`ORBIT_PQC_SIGNALS_V1=1`. It evaluates six rule kinds over a checked-in
fixture. It reads no database, cloud account, or AI model. The web tiles show
scope and unexamined inputs. The route is not evidence of live detection. A
real desktop or mobile Signals feature needs a real-data contract first.

## What works now

### Default product path

- The astronaut and star pets render at 2x and 3x. Position, visibility, skin,
  and size survive a restart.
- The tray shows normal, alert, and error states. The pet also shows happy and
  sleeping states.
- Interval schedules, clock schedules, weekday limits, quiet hours, Check now,
  and failure backoff work in the shared core. High severity can bypass quiet
  hours.
- A check gets status once and alerts once. The bubble shows the result for
  about six seconds. A high-severity result can also raise an OS
  notification. A click opens the validated workspace page.
- The settings window supports the keyboard. It shows focus with a `>` and a
  dark band. Autostart works through the Linux desktop entry, macOS launch
  agent, or Windows Run key.
- The terminal device sign-in requests a code, opens the browser, polls, and
  stores the bearer in the OS keychain. A 401 clears a rejected saved token.
  A 404 or connection failure leaves the pet calm and retries with backoff.
- The client supports a refresh token when a server returns one. It removes a
  rejected refresh token and keeps the saved item during a network failure.
- The default settings path can sign out and remove the local keychain item.
- English text uses the built-in bitmap font. No font file or telemetry client
  is bundled.

### Tested product pieces

- Unit tests cover the schedule, calendar edge cases, config, paths, API
  parsing, token handling, device polling, HTTP failure handling, routing,
  quiet hours, integration policy, signed delivery, pet state, and sign-in
  windows.
- Loopback HTTP tests cover success, malformed data, authorization failures,
  response limits, and server-off behavior.
- The launch sign-in window has tests for keyboard use, cancel, denial,
  expiry, offline behavior, missing keychain support, clipboard failure, and
  flag-off behavior.
- Release builds produce Linux, Windows, and macOS archives and a
  `SHA256SUMS` file.

### Local delivery pieces

The catalog has Slack, Teams, Discord, PagerDuty, signed JSON webhook, ORBIT
MCP, and Slack MCP. Destination secrets use the keychain. Delivery tests cover
signing, retries, rate limits, quiet hours, do-not-disturb, and result state.
These integrations still sit behind default-off switches and user consent.

## What is built but default-off

Every `Features` field defaults to false. A config that has no feature section
therefore keeps all of these behaviors off.

| Feature | Current state | Evidence needed before enabling |
| --- | --- | --- |
| `auto-sign-in` | Starts browser device sign-in from the check timer and shows connection state | Staging device-flow evidence, keychain tests on each OS, and a clear signed-out state |
| `jittered-backoff` | Adds bounded random waits after failures | Failure and load tests that show less synchronized traffic without hiding outages |
| `routing` | Sends one message per new alert through enabled direct integrations | Duplicate, retry, quiet-hour, and failure tests for each destination |
| `integrations-panel` | Adds settings/tray UI, consent, delivery results, and signed JSON delivery | UI acceptance on each OS, secret cleanup, and delivery audit evidence |
| `launch-sign-in-window` | Opens the sign-in window at launch, adds tray session state, and revokes on sign-out | A new HelloOrbit contract for refresh and revoke, plus real keychain and staging tests |
| `gpui-kit` spike | Optional example only. It does not replace the shipping UI | A separate UI decision. It is not a release dependency now |
| `cpal` microphone | Dependency only on `origin/main` | Product authorization, OS permission handling, and a capture path |
| Cloud voice client, PR #18 | `STARDUST_VOICE_V1=1` opts in the core client. The branch is not merged and has no production panel | A new response contract, server approval, STT approval, and an accessible UI |
| Workspace Pulsar Voice | Needs the `ag-ui` build and `ORBIT_PULSAR_VOICE_GENUI_V1=1`. No host has a provider | A provider, evidence contract, tenant authorization, metering, and live evaluation |
| Control-room Signals | `ORBIT_PQC_SIGNALS_V1=1` serves fixture-only rule results | Real data sources, tenant scope, freshness, and failure semantics |
| HelloOrbit desktop routes | `ORBIT_PQC_DESKTOP=1` enables the staging routes. Voice also needs `ORBIT_PQC_DESKTOP_VOICE=1`, project, location, and IAM | Separate operator approval, grant-table migration, and staging tests |

## What is broken, absent, or untested

### Product and contract gaps

1. **The client is ahead of the session contract.** The client implements
   refresh and revoke, but the HelloOrbit contract defines neither. The README
   describes refresh behavior that the current staging contract cannot
   provide. A contract-conforming sign-in therefore lasts at most 300 seconds.
2. **The default host is not the contract host.** The default
   `https://helloorbit.app` is not the staging host, and the contract mounts no
   route on preview. A default user can see the calm unavailable state, not a
   working desktop API.
3. **Staging needs operator work.** The grant table SQL exists, but the server
   does not apply it. Device writes return 503 when the table is missing. The
   voice project, `us` location, and IAM are not set. No evidence in this
   survey proves a live staging device approval.
4. **Voice response shapes differ.** PR #18 expects `kind`, `answer`, and
   `citations`. The contract returns `transcript`, `speech_detected`,
   `language`, and `audio_ms`. The server explicitly does not call a chat
   model. PR #18 cannot become a working answer feature without a new
   decision on both sides.
5. **Desktop Pulsar Voice is absent.** The desktop client has no Pulsar Voice
   integration. The separate workspace route is not in the desktop contract
   and has no provider. Reuse its intent and safety work only after a new
   desktop contract defines the session, text, evidence, and response shape.
6. **Desktop Signals is absent.** The client has no Signals tile or API. The
   server's fixture route does not provide live Signals. Treat real Signals as
   a new data contract, not as a client-only feature.

### Client defects and limits

1. `--demo` can send an enabled integration to its real destination. The demo
   check still prepares and delivers integration posts in
   `crates/stardust/src/app.rs`. This breaks the README promise that demo mode
   does not open a network connection.
2. `--demo sign-out` is refused only while `launch-sign-in-window` is on.
   With that flag off, `crates/stardust/src/app.rs` calls the normal sign-out
   path. Demo mode can therefore delete a real local token.
3. A running app writes its own config copy after checks. The README tells the
   user to quit before changing a feature with the CLI. Concurrent edits can
   still lose a change.
4. Integration setup has add, enable, disable, and connect paths, but no
   remove path. Users can turn an entry off, but cannot delete its saved
   destination or secret through the CLI.
5. PRIVACY.md names Slack, Teams, JSON, and MCP, but the current catalog also
   has Discord and PagerDuty. Slack OAuth also leaves the configured
   HelloOrbit host. The privacy text needs to match the real sends.
6. The settings and sign-in windows draw their own text. A screen reader can
   read window titles and tray items, but not every row or action. This is a
   release blocker for an accessibility claim.
7. Copy code on Linux needs X11 or an X11 bridge. A Wayland-only session can
   fail to copy even though the sign-in itself works.
8. The app is English only. It has no supported localization path for the
   current bitmap UI.

### Release and test gaps

1. Linux CI runs fmt, clippy, tests, cargo-deny, and gitleaks. macOS and
   Windows CI only run `cargo check`; they do not run the full test suite.
2. There is no regular automated test of a real tray, window, notification,
   keychain, clipboard, or login item on a desktop session.
3. The current lockfile needs the advisory refresh in the prepared PR
   branches. The refresh updates `serde_json`, `url`, and `form_urlencoded`.
4. Release archives are unsigned. The macOS notarization step and Windows
   signing step are placeholders. A user must pass a Gatekeeper or SmartScreen
   warning.
5. The release is a manual workflow artifact. No automatic update path or
   signed release channel exists.
6. The macOS app metadata still says version `0.1.1` while the current tag is
   `v0.1.2-draft`. Version handling must become part of the release check.

## Priority 1: Make the HelloOrbit contract true end to end

**Effort:** Medium.

**Risk:** High, because this changes authentication and authorization
behavior.

**Why first:** No default-on sign-in or alert feature is reliable while the
client and server disagree.

### Work

- Decide whether refresh and revoke belong in desktop API v1. If they do, add
  their request, response, errors, retention, and audit rules to the
  HelloOrbit contract, then implement and test them.
- If they do not belong in v1, make the client use the 300-second bearer only.
  Remove claims that a refresh token extends the session. Keep local sign-out
  working without a server revoke route.
- Add a staging-only test run with an approved grant table. Cover approve,
  deny, pending, slow polling, expiry, reuse, membership denial, missing table,
  and flag-off responses.
- Cover status and alerts for an empty organization, stored observations,
  unknown severity, another organization's rows, and a missing observation
  table.
- Test the exact preview-host behavior. Show a calm unavailable state and do
  not send repeated requests faster than the backoff.
- Record the staging base URL, flags, schema state, build SHAs, and results in
  a release evidence file. Do not record codes, tokens, or user data.

### Exit criteria

- The client uses only documented routes, or the server contract documents
  every route the client uses.
- A fresh device code reaches an approved, single-use bearer in staging.
- Expired and reused grants fail.
- Status and alerts stay within the bearer's organization.
- Refresh and sign-out behavior matches the written contract and the README.
- The test run uses no production user account and no production desktop flag.

## Priority 2: Make the session one reliable state machine

**Effort:** Medium.

**Risk:** High, because a bad transition can sign a user out or leave a token
behind.

**Why now:** The launch window, timer sign-in, tray, keychain, and CLI each
handle part of the session. Users see one session, not separate features.

### Work

- Define the states `SignedOut`, `RequestingCode`, `WaitingForApproval`,
  `SignedIn`, `Refreshing`, `Expired`, `Unavailable`, and `Failed`.
- Define one transition table for tray, settings, CLI, timer, and launch
  window events. Include duplicate clicks, cancel, deny, expiry, 401, 404,
  offline, keychain failure, and a late poll result.
- Fix `stardust --demo sign-out` so demo mode cannot remove a real token under
  any feature combination.
- Stop silent config overwrite. Reload before a write, or make one process the
  owner and route CLI feature changes through it.
- Make token expiry and refresh behavior visible without showing token data.
  Explain the five-minute session limit when the server returns no refresh
  token.
- Test real keychain behavior and account switching on Linux, macOS, and
  Windows. Keep the loopback tests, but do not treat them as OS evidence.

### Exit criteria

- Every entry point reaches the same state after the same event.
- Demo mode never changes real credentials.
- A failed keychain delete leaves the UI signed in and says why.
- A failed refresh does not remove a usable item during a network outage.
- An expired session gives one clear action and does not open repeated
  windows.
- The README, Privacy page, and UI state the same session lifetime.

## Priority 3: Make alert delivery controllable and observable

**Effort:** Large.

**Risk:** High, because retries can duplicate an external page or message.

**Why here:** Stardust becomes useful when the right alert reaches the right
destination once. More destinations come after control and evidence.

### Work

- Make `--demo` network-isolated before any integration work. Return before
  post preparation and routing. Add a test with an enabled integration that
  proves a demo check sends no request. Fix the README statement only if the
  product decision changes. The safer default is no network.
- Add integration removal with confirmation. Delete the config entry and its
  keychain URL, secret, or token as one operation, and report any partial
  failure.
- Add a delivery log that uses stable local ids, destination id, attempt,
  result, and time. Do not log bearer tokens, webhook secrets, message bodies,
  or sensitive host data.
- Make retry policy explicit for connection failure, timeout, 429, and 5xx.
  Use bounded backoff and a stable idempotency key where the destination
  supports one.
- Show the last accepted, failed, skipped, and test delivery in the settings
  UI. Explain quiet-hours, do-not-disturb, severity, and missing-consent
  skips.
- Keep high-severity OS notification and direct delivery on the same check.
  Do not add a second alert poll.
- Align PRIVACY.md and README with Discord and PagerDuty. List Slack OAuth,
  Slack, Teams, Discord, PagerDuty, JSON webhook, ORBIT MCP, and Slack MCP
  traffic. State which destinations are controlled by the user.
- Run loopback failure tests for each direct destination. Run a small,
  user-approved webhook test for signed JSON before enabling broader use.

### Exit criteria

- A demo check makes no network request, even with an integration enabled.
- A user can remove an integration and its secrets.
- One alert creates at most one logical delivery per destination.
- A retry cannot create an unbounded duplicate loop.
- The UI explains every delivered, failed, and skipped state.
- A failure does not affect the pet check or another destination.
- Tests cover restart during backoff and after a partial delivery.

## Priority 4: Prepare an accessible external preview

**Effort:** Medium to large.

**Risk:** Medium, mostly platform and release risk.

**Why here:** A small preview needs a clear install path and basic access
without requiring a terminal workaround.

### Work

- Expose settings and sign-in rows to the platform accessibility tree, or use
  an accessible control for those windows. Keep visible focus and keyboard
  behavior.
- Test screen reader names, roles, states, and code announcements on each OS.
- Fix the Linux clipboard path or explain the limitation before the user
  chooses Copy code.
- Add a release check for one shared version across Cargo metadata, the macOS
  app bundle, archive names, changelog, and release tag.
- Complete macOS signing and notarization, and Windows signing, before a
  public download claim. Keep checksum generation.
- Add automated smoke tests for first start, settings, sign-in-off state,
  autostart, notification permission, and clean quit on a real desktop
  session.
- Keep `/stardust` and the homepage availability flags off until the signed
  assets and support text are ready.
- Keep English-only support as an explicit preview boundary. Do not promise
  localization in this roadmap. Review that boundary before entering a
  non-English market.

### Exit criteria

- Keyboard and screen reader users can complete setup and sign-in.
- A new user can install without an undocumented security bypass.
- macOS and Windows artifacts have the intended signature state.
- The app, archive, and tag report one version.
- A clean desktop smoke test passes on each OS.
- The public download claim matches the real artifacts.
- The release notes state the English-only and unsigned/signed status.

## Priority 5: Decide the voice product before wiring the pet

**Effort:** Large.

**Risk:** High, because the feature handles audio, identity, retention, and
new provider cost.

**Why last:** Voice has the least settled contract and the highest privacy and
provider cost. It must not delay the core alert product.

### Work

- Decide between a transcription-only desktop aid and Pulsar Voice. Do not
  treat them as one feature.
- For transcription only, replace PR #18's answer/citation client model with
  the desktop contract's transcript model. Do not invent an answer in the
  client.
- For Pulsar Voice, compare the desktop draft with the existing workspace
  route. Reuse its closed intents, confirmation model, safety checks, and
  AG-UI event work where they fit. Do not create a second intent system.
- Define a desktop contract for the chosen model. It must state whether it
  accepts audio or text, how the desktop bearer maps to the current owner,
  how evidence is read, and what the client receives. The current workspace
  route uses a browser session and rejects requests without an owner.
- A provider must be approved and wired before any answer claim. Until then,
  show the existing not-available state and treat workspace
  `pulsar_unavailable` as a normal response.
- Define authorization, source evidence, answer generation, citations,
  retention, evaluation, metering, and failure behavior in that contract.
  Include another tenant's resource, replay, expired confirmation, a changed
  plan, and prompt injection in stored evidence.
- Keep capture behind an explicit press. Do not add a wake word, background
  recording, speech playback, or a hidden microphone state.
- Define the maximum clip, network timeout, provider failure, privacy text,
  and deletion behavior before wiring a panel.
- Test microphone permission denied, no device, disconnect, long press,
  cancel, offline, 401, 403, 413, and 503. The server must repeat all limits.

### Exit criteria

- The client and server use the same response schema.
- The product text does not call a transcript an answer.
- The design records whether it reuses the workspace route or keeps a
  separate desktop route. It does not duplicate the intent system.
- The server, STT project, location, IAM, and client flag each have separate
  approval. A provider is also approved before an answer claim.
- No audio or transcript appears in logs, disk, analytics, or test evidence.
- The UI remains default-off and gives a clear not-available state.
- A security and privacy review accepts the provider and retention terms.

## Mobile comes after the desktop contract

A later native-shell mobile assistant can use the shared Rust core. The shell
can be SwiftUI on iOS and Kotlin on Android. Use a WebView only for the parts
that need the existing workspace UI. Keep authentication, tokens, evidence
access, and signature checks in native code.

The first mobile scope should be:

- push alert briefings that open the matching workspace deep link;
- voice questions over stored evidence only;
- biometric approve or hold of a fix PR, with the decision shown before the
  system prompt;
- deep links to the existing console for details and changes.

Mobile must not copy the desktop draft's answer model without a server
contract. It needs push registration, mobile session lifetime, deep-link
validation, biometric failure behavior, and a clear split between a native
shell and WebView content. Do not put a long-lived bearer in a WebView.

### Fix PR approve and hold

The current HelloOrbit fix-PR surface only opens and tracks a draft pull
request. It does not approve, hold, or merge one. The customer reviews and
merges it today. Mobile needs a new server action before the UI can claim one.

First define what the two actions mean. A useful first choice is:

- **Approve** allows one already generated fix proposal to open its draft PR.
- **Hold** stops that proposal before it opens a branch or PR.

If the owner instead wants approval after PR creation, define the new state
transition. Do not call it merge approval unless the server really merges.

The server must authorize the current user and owner role again. It must bind
one short-lived, single-use challenge to the tenant, repository, finding,
proposal, action, and expiry. For an existing PR, it must also bind the PR
number and head SHA. It must make retries idempotent, reject replay, and write
an audit record. A changed head SHA or expired challenge needs a new decision.

The phone biometric check is only a local gate. The server must not treat a
biometric result as a credential. Native code releases a short-lived
signature or confirmation only after the local check succeeds. The server
still checks its own session and authorization. The UI shows the action and
target before the system prompt.

Mobile is not in the top five because the desktop session and delivery
contracts must be stable first.

## PR train and branch heads

The following branches were prepared in this lane. Each passed format, clippy
with warnings denied, workspace tests, cargo-deny, gitleaks, and the live Jev
`pre-pr` gate.

| PR | Local branch | Head | State and required action |
| --- | --- | --- | --- |
| #19 | `fix/pr19-toolchain-green` | `b0b1e6c` | Adds Rust `1.100.1` and the advisory lockfile refresh. Update the draft branch, then leave it draft until the coordinator reviews |
| #13 | `fix/pr13-jev-green` | `ce8e503` | Adds the `TYPESAFE_API_KEY` fallback and the advisory lockfile refresh. The original patch is already on main. Replacing the old PR head needs a force push |
| #18 | `fix/pr18-voice-green` | `7aaebea` | Adds only the advisory lockfile refresh. Keep this draft and default-off. Do not merge it as an answer feature |
| Roadmap | `docs/2026-12-13-stardust-roadmap` | See the branch head after commit | Open as its own documentation PR |

The current branch also carries the `serde_json 1.0.157`, `url 2.5.9`, and
`form_urlencoded 1.2.3` lockfile refresh so the roadmap branch passes the same
current dependency gate.

## Explicit non-goals

- Do not add a chat composer to the current desktop contract.
- Do not move scheduling to the server.
- Do not turn on `ORBIT_PQC_DESKTOP`, `ORBIT_PQC_DESKTOP_VOICE`, or a client
  feature by default as part of this plan.
- Do not add wake-word listening, background microphone capture, speech
  synthesis, or on-device models.
- Do not claim that the client can download Stardust from HelloOrbit.
- Do not call a transcript an evidence-grounded answer.
- Do not send production alerts or approval decisions from a test run.
- Do not put long-lived credentials in a mobile WebView.

## Decision needed from the owner

Choose the session contract before implementation starts:

1. Add refresh and revoke to HelloOrbit desktop API v1. This gives a better
   desktop session, but it adds server scope and security review.
2. Keep the current 300-second contract and remove refresh/revoke claims from
   the client. This is smaller, but users must sign in again after expiry.

The roadmap assumes the first choice for `launch-sign-in-window`, because the
current window and README already promise refresh and revoke. If the owner
chooses the second option, reduce Priority 1 and Priority 2 and keep the
launch window off.