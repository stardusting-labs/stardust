# Stardust

## Quick start

1. **Install `helloorbit`.**
   - Cargo: `cargo install --git https://github.com/stardusting-labs/stardust --locked stardust-open --bin helloorbit --bin helloorbit-mcp --bin helloorbit-action`
   - Homebrew (macOS or Linux, after the first release): `brew tap stardusting-labs/tap`, then `brew install helloorbit`.
   - After the first release, download a Cosign-signed archive for macOS, Linux, or Windows from [GitHub Releases](https://github.com/stardusting-labs/stardust/releases/latest). Verify `SHA256SUMS` with its published Cosign signature, then compare the archive checksum.

2. **Sign in.** Run `helloorbit login`. It opens your browser, where you approve the short code. The CLI stores the access token in your operating-system keychain. Run `helloorbit logout` to remove it.

3. **Add HelloOrbit to your AI tool.**
   ```sh
   export HELLOORBIT_MCP_URL='https://helloorbit.app/api/pqc/v1/stardust/free/mcp'
   export HELLOORBIT_AUTH_REQUIRED='1'
   ```
   Then run one command:
   - Claude Code: `helloorbit register --client claude-code --yes`
   - Cursor: `helloorbit register --client cursor --yes`
   - Codex: `helloorbit register --client codex --yes`
   - Orca (with Bots enabled): `helloorbit register --client orca --yes`

Then ask your agent: **Check a public domain with HelloOrbit.**

The endpoint check uses the sign-in from step 2. The three deterministic tools run locally without an account or a network connection.

Stardust is an early-preview desktop companion for [ORBIT](https://github.com/stardusting-labs/rust-orbit). Builds are an unsigned preview: Gatekeeper and SmartScreen may warn. It checks ORBIT on a schedule you choose and shows the result in a small speech bubble. A high-severity item also raises an OS notification from that same check.

This is not a chat product. There is no message composer, no conversational assistant, and no language-model call. Choosing a bubble opens the matching ORBIT workspace page in your browser.

The default server is `https://helloorbit.app`.

## What a check shows

Each check asks ORBIT for desktop status, then alerts, once each. The summary has a count, an optional short title, and the last checked time. The bubble stays up for about six seconds, or until you click it. Clicking opens `https://helloorbit.app` plus the item's workspace path. A path that is not on that https host is not opened. If ORBIT is turned off or cannot be reached, the pet stays calm and the next try waits longer. Stardust does not crash and does not retry in a tight loop.

The character can be shown or hidden. The exact screen position is stored either way. While the character is hidden, only the bubble appears, at that stored position. While the character is shown, the bubble sits just above it. A position that falls outside every monitor is clamped for display and left unchanged in the config file. The bubble window exists only while a result is on screen.

## Pet

The tray pet has two skins. Astronaut is the default. Star is the other. Either skin, and a size of 2x or 3x, can be chosen from the tray menu. The choice is saved in the config file and applies without a restart.

Sprites are nearest-neighbour scaled. At 2x the astronaut is 48px and the star is 64px. At 3x those are 72px and 96px. A status mark sits on the pet's top-right corner. The normal face has no mark.

The face follows the latest check, and whether quiet hours are in effect when the pet is drawn:

- Before the first check, the pet is normal. During quiet hours it sleeps.
- A high-severity item uses the alert face, including during quiet hours.
- A failed check uses the error face.
- A check with nothing new uses the happy face, or sleeps during quiet hours.
- Any other new or changed item uses the alert face, or sleeps during quiet hours.

The tray icon uses the normal, alert, or error picture at 16, 32, or 64 pixels, from the monitor scale. Sleep and happy keep the normal tray picture. Art credits and the full MIT license texts are in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Schedule

Timing is yours:

- An interval is elapsed time, from 1 minute through 24 hours (`45m`, `2h`, `90`). The tray menu offers 1, 30, and 60 minutes as shortcuts.
- Clock times are civil times in the schedule timezone, such as `09:00`, `13:00`, and `18:00`.
- Weekdays limit both kinds of slot. The default is every day.
- Quiet hours hide ordinary results. A high-severity item from a scheduled check is still shown. Quiet hours do not add or remove checks.

The next check is the earlier of the next interval step and the next clock time. The tray menu shows that time. A clock time does not move the interval anchor. A missed slot is not replayed. If ORBIT is off or cannot be reached, the next try waits at least 30 seconds, then doubles up to 32 minutes, and never comes sooner than the next slot.

An interval counts absolute elapsed time, including across a daylight-saving change. A clock time that does not exist on a spring-forward day is skipped. A clock time that occurs twice on a fall-back day is used once, at the earlier offset.

The first check waits until the next slot. Check now, in the tray menu, runs one extra check and does not move the interval anchor.

## Install

Stardust releases are an **unsigned preview**. There is no code-signing certificate and no Apple notarization. Gatekeeper on macOS and SmartScreen on Windows may warn before the app opens. That warning is expected for this preview. Compare each archive with `SHA256SUMS` before you run it.

Release archives are built by the `release-build` GitHub Actions workflow, which runs only when someone starts it by hand. The workflow uploads the archives and a `SHA256SUMS` file as workflow artifacts. Publishing a GitHub Release is a separate step.

- Linux: `stardust-linux-x86_64.tar.gz`. Unpack it and run `stardust`. The machine needs the usual Wayland or X11 libraries (`libxkbcommon`, `libwayland-client`, `libx11`).
- macOS: `stardust-macos-universal.zip`, an unsigned universal `.app`. Gatekeeper can block the first open. Allow it under System Settings, Privacy & Security, or right-click the app and choose Open. Move it to the Applications folder before you turn on start at login.
- Windows: `stardust-windows-x86_64.zip`. Unpack it and run `stardust.exe`. SmartScreen can warn because the file is unsigned. Choose More info, then Run anyway, only after the checksum matches.

See also [PRIVACY.md](PRIVACY.md).

## Free check with HelloOrbit

Run a simple free check at https://helloorbit.app.

For deeper checks, build the free MCP from this repository:

```sh
cargo build --release -p stardust-open --bin helloorbit-mcp
```

Add `target/release/helloorbit-mcp` to your MCP client as a stdio server with
the `serve` argument. The local tools work without an account or network.
Endpoint observation accepts only a domain value that you provide. It sends
that domain to HelloOrbit and receives cryptographic metadata. It does not
collect source code, files, secrets, or tenant data. The observation engine
stays on the HelloOrbit server.

Automatic fix PRs, cloud checks, ongoing checks, and team features are
available with paid HelloOrbit plans.

## Settings and first start

The first start opens a small settings window. It is also under Settings in the tray menu. It has:

- Sign in to ORBIT, or Sign out. Sign-in shows the short user code in the window and opens the ORBIT account page in your browser.
- Check every 1, 30, or 60 minutes. Other schedules are set with `stardust schedule set`.
- Start at login, off until you turn it on.
- Show character, pet, and size.

Every row works from the keyboard. Up and Down, or Tab and Shift+Tab, move between rows. Enter or Space changes a row. Left and Right step through a choice. Esc closes the window. The focused row is marked with `>` and a dark band, so focus does not depend on colour alone. The window title names the focused row. Text in the window and in the bubble meets a 4.5:1 contrast ratio, and the letters grow with the monitor scale.

The window and the bubble draw their own letters. A screen reader can read the window title and the tray menu, but not the rows inside the window.

## Sign-in

```text
stardust sign-in
stardust sign-out
```

Sign in from the settings window, from Sign in in the tray menu, or with `stardust sign-in` in a terminal. Stardust asks ORBIT for a device code, shows a short user code, and opens the ORBIT account page when that page is https on the configured host. Approve the code in the browser. Stardust polls until the code is approved or it expires, then stores the access token in the OS keychain. The token is not printed, and it is not written into the config file. `sign-out` deletes that keychain item.

The server is `https://helloorbit.app` unless `server_base_url` is set in the config file or `STARDUST_SERVER_URL` is set in the environment. The environment value wins. A 401 clears the saved token and asks you to sign in again. A 404, or a server that cannot be reached, shows a calm note and retries with backoff.

### Sign-in window at launch

This is off until you turn it on. Quit Stardust first, because a running app writes its own copy of the config back after each check, so a change made while it runs is lost.

```text
stardust feature launch-sign-in-window on
```

With it on, starting Stardust with no usable sign-in opens a sign-in window. The window opens by itself only at launch, including a start at login. Sign in in the tray and the Account row in the settings window also open it. A sign-in that lapses while the app runs is shown in the tray and the bubble, and no window appears. `--headless` and a machine with no display never open it. With no display, Sign in in the tray prints the code and the address to the terminal.

The window shows a large user code, the address of the ORBIT account page, how long the code has left, and rows to open the page, copy the code, or cancel. The window does not open your browser by itself. `stardust sign-in` in a terminal still does. Only enter the code if you started the sign-in, because approving a code signs in whichever computer asked for it. Denied, expired, offline, a server with sign-in off, and a keychain failure each have their own message and a way to try again.

Cancel, Esc, and closing the window all stop polling on this computer, and the app stays in the tray. The code stays valid on ORBIT until it expires, because no route cancels a code. A poll already on its way when you cancel can still finish the sign-in, and the tray shows it. An approval that no poll has collected yet is not picked up, so sign in again.

The window works from the keyboard: arrows or Tab move, and Enter or Space chooses. While it is still asking for a code, Enter does nothing and Esc cancels. Keys and clicks wait half a second after the window opens or changes, so a stray Enter does not act on a row you have not seen. The focused row is marked with `>` and a dark band. A screen reader can read the window title, which names the state and the code, but not the rows.

After you approve, the token goes to the OS keychain, the window closes after two seconds, and a check runs right away. The tray then shows the connection and offers Sign out, and Sign in appears again once the saved sign-in has lapsed. Sign out from the tray, the settings window, or `stardust sign-out` removes the local copy. If the keychain will not delete the record, Stardust says so and stays signed in.

Copy code uses the OS clipboard. On Linux it needs X11 or an X11 bridge under Wayland, and the window says so when it cannot copy. There the copied code stays available until the window closes.

A sign-in lasts at most 5 minutes, so this window can appear again at the next launch.

## Start at login

```text
stardust autostart on
stardust autostart off
stardust autostart status
```

Start at login is off until you turn it on, here or in the settings window. Turning it on adds one entry for your user account that starts `stardust`:

- Linux: `~/.config/autostart/stardust.desktop`.
- macOS: `~/Library/LaunchAgents/app.helloorbit.stardust.plist`. Move Stardust to the Applications folder first. An app opened straight from a downloaded zip runs from a temporary path, and Stardust refuses to point a login entry at it.
- Windows: the `Stardust` value under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.

Turning it off removes that entry.

## Language

Stardust is English only. The tray menu, the settings window, notices, and notifications are in English.

## Run

```text
stardust
stardust --check-once
stardust schedule show
stardust schedule set --interval 45m --time 09:00 --time 13:00 --time 18:00 --weekdays mon-fri --quiet 22:00-07:00
stardust character hide
stardust character position 64 64
```

Config is JSON. On Linux it is `$XDG_CONFIG_HOME/stardust/config.json` or `~/.config/stardust/config.json`.

```json
{
  "character_visible": false,
  "character_position": { "x": 64, "y": 64 },
  "pet_skin": "astronaut",
  "pet_scale": 2,
  "schedule": {
    "interval_minutes": 45,
    "clock_times": ["09:00", "13:00", "18:00"],
    "weekdays": ["mon", "tue", "wed", "thu", "fri"],
    "quiet_hours": "22:00-07:00",
    "timezone": "America/New_York"
  },
  "integrations": [],
  "onboarded": true
}
```

A `language` key left by an earlier build is ignored and removed on the next save. `onboarded` is set after the first settings window is closed.

An ORBIT access token is kept in the system keychain until the server expiry, and never longer than 5 minutes. Stardust will not store one that is already expired. The token is not written into the config file. Sign in again after the access token expires.

## Integrations

Every integration is off until you enable it. The catalog has Slack, Teams, Discord, PagerDuty, a signed JSON webhook, an ORBIT MCP client, and Slack MCP.

Stardust sends from the check that fills the speech bubble. There is no second poll. With routing and the panel off, Slack, Teams, and the JSON webhook receive a summary post. Routing sends one message per new alert to Slack, Teams, Discord, and PagerDuty, and leaves the JSON webhook on summary posts. The panel routes all five kinds per alert and stops summary posts.

By default, a high-severity item goes out from the check that sees it, including during quiet hours. `integration route ID --quiet-bypass off` turns that off for one destination. Other results wait for a scheduled check outside quiet hours. A schedule with clock times and no interval reports 1440 minutes in the webhook field, because that field requires a minute count.

The JSON body matches [ORBIT's outbound webhook event draft](https://github.com/stardusting-labs/rust-orbit/blob/main/docs/integrations/mcp-and-webhooks.md). That draft does not include an MCP server.

The ORBIT MCP entry stays off until you save an https endpoint and a keychain bearer. `integration connect` sends `initialize` and `tools/list`. Stardust does not invent tools and does not call one on a timer.

Slack MCP is optional. `integration oauth` opens Slack's authorization page with the `chat:write` scope and stores the access token and any refresh token in the keychain. `integration connect` sends `initialize` and `tools/list` to `https://mcp.slack.com/mcp`. Stardust does not call a send tool on its own. The Slack app client id is not bundled.

Destination URLs, signing secrets, PagerDuty routing keys, and access or refresh tokens are keychain items. The config file keeps the integration id, kind, on/off switch, public host, public MCP endpoint, public client id, consent, and routing options. Preview tenant and workspace ids are fixed until sign-in exists.

PagerDuty uses its US Events API endpoint unless you save the EU endpoint with `integration url`.

```text
stardust integration list
stardust integration add json ops
stardust integration url ops https://helloorbit.app/hooks
stardust integration enable ops
stardust integration add discord alerts
stardust integration add pagerduty oncall
stardust integration key oncall -
stardust integration add slack-mcp slack
stardust integration oauth slack --client-id CLIENT_ID
stardust integration connect slack
stardust integration remove ops --yes
```

`integration remove ID` asks before it removes the integration and its saved keychain secrets. `--yes` skips the question. If deletion fails, the config entry stays. Secrets already deleted are not restored.

### Integrations panel

`stardust feature integrations-panel on` adds an Integrations page to the settings window and the tray. It is off until you turn it on. With the panel off, summary and routing behavior is as above. Quit Stardust before you turn it on, or start it again afterwards: a running app keeps the features it started with and writes them back to the config file.

The page lists each integration with its kind, name, on/off state, destination host, and last delivery result, and offers Send test. It never shows a full URL or a secret. Adding an integration and saving its destination still use `stardust integration`. The app picks up those changes at its next save or check.

An integration sends nothing until you accept what it sends, to that host. The page asks when you turn it on, and `integration enable ID` asks on the command line. `integration enable ID --accept` answers yes after showing the same text. A new host asks again. Integrations that were already on stay quiet until accepted.

| Destination | What leaves this computer for each alert |
|---|---|
| Slack, Teams, Discord | Alert title, severity, time, and ORBIT link |
| PagerDuty | The same, plus the alert ID and ORBIT host. Your routing key goes with each post so PagerDuty accepts it |
| JSON webhook | The same, plus the check time, alert ID, event ID, placeholder tenant and workspace IDs, and check interval. Each post is signed with your signing secret, which is not sent |

With routing or the panel on, the router applies each integration's minimum severity, hourly limit, and quiet hours. Stardust does not start a new delivery for an alert at one severity after that delivery ends. A retry is the same delivery. A higher severity is a new event. The event ID stays the same for an alert at one severity, so a JSON receiver can drop a repeat. A `Send test` post has the event type `stardust.test`. A PagerDuty test is a change event and does not open an incident.

Stardust keeps the last delivery result for each integration in `delivery-log.json` beside the config file, so it survives a restart. The log keeps alert receipts and up to 512 test and state records. It does not remove alert receipts automatically. It removes the oldest test and state records when the log holds 512 of them. Each record contains destination IDs, delivery IDs, kind, number of attempts, result and reason, timestamps, HTTP status, and severity. The log does not contain alert titles, destination URLs, payloads, signing secrets, routing keys, or access or refresh tokens.

The router retries connection failures, timeouts, HTTP 408, 425, 429, and 5xx from later checks, up to five attempts. The first retry waits 60 seconds, and the wait doubles up to 30 minutes. Other refusals are not retried. An interrupted attempt is marked failed at the next start and is not repeated automatically.

JSON retries for an alert at one severity keep the same event ID and `Orbit-Delivery` value. PagerDuty uses `orbit-` plus the alert ID as `dedup_key`. Slack, Teams, and Discord have no equivalent deduplication key. A retry after a lost response can duplicate a post there.

With the panel on, a destination that answers 404 or 410 is turned off, with a note on the page and one bubble. Other refusals leave it on and show on the page. MCP integrations show "No alert delivery": no alert ever goes to them.

A config file written with this feature on, or holding an accepted integration, does not load in a build from before this feature.

## Privacy

The same text is in [PRIVACY.md](PRIVACY.md).

Stardust does not send telemetry.

Stored on this computer:

- The config file holds the schedule, character position, skin, size, onboarding state, last checked time, and an optional server address. It also holds integration ids, public hosts and endpoints, public client ids, consent, and routing settings. An older alerts cursor, if one is still in the file, is cleared and is not sent. The file does not hold the access token.
- The OS keychain holds the ORBIT access token and the integration secrets that you save: destination URLs, signing secrets, PagerDuty routing keys, and MCP or Slack OAuth tokens.
- `delivery-log.json` sits beside the config file. The log keeps alert receipts and up to 512 test and state records. It does not remove alert receipts automatically. It removes the oldest test and state records when the log holds 512 of them. Each record contains destination and delivery IDs, delivery kind, number of attempts, result and reason, timestamps, HTTP status, and severity. The log does not contain alert titles, destination URLs, payloads, signing secrets, routing keys, or access or refresh tokens.

Network calls:

- `POST /api/pqc/v1/account/device/code` and `POST /api/pqc/v1/account/device/token` during sign-in.
- `GET /api/pqc/v1/desktop/status` and `GET /api/pqc/v1/desktop/alerts` on each check, with the keychain token as a bearer header. A 404 with an empty body means those routes are turned off. The alerts response is the current list, with no cursor.
- Optional summary or per-alert posts to Slack, Teams, Discord, PagerDuty, or a JSON webhook that you enable.
- Optional calls to a saved ORBIT MCP endpoint or Slack MCP at `https://mcp.slack.com/mcp` when you run `integration connect`. Each uses the keychain token and sends `initialize` and `tools/list`. No MCP tool runs on a timer.
- Optional Slack OAuth calls when you run `integration oauth`. Stardust opens Slack's authorization page with the `chat:write` scope, listens on a loopback address for the redirect, and sends the authorization code to `https://slack.com/api/oauth.v2.user.access`.
- Opening your browser to an https page on the configured host when you click a bubble or start sign-in. With `launch-sign-in-window` on, the running app opens it for sign-in only when you choose Open ORBIT in browser. `stardust sign-in` in a terminal still opens it. Slack OAuth also opens its authorization page.

With `launch-sign-in-window` on, Copy code places the user code on the OS clipboard when you choose it. The code is not a secret, and nothing else is copied.

## Dependencies

No font file is bundled. The on-screen letters are an original bitmap, so no OFL font is included. No government dataset is bundled. Check results still come from ORBIT. Pet and tray pictures are bundled. Credits and the MIT license texts are in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

Direct crates:

| Crate | Version | License |
| --- | --- | --- |
| sha2 | 0.10.9 | MIT OR Apache-2.0 |
| uuid | 1.28.0 | Apache-2.0 OR MIT |
| ureq | 2.12.1 | MIT OR Apache-2.0 |
| png | 0.18.1 | MIT OR Apache-2.0 |
| arboard | 3.7.0 | MIT OR Apache-2.0 |

`arboard` provides Copy code in the sign-in window, with its default features off, so it copies text only. It is opened on the first Copy, and not at all otherwise. It adds `lock_api` 0.4.14, `parking_lot` 0.12.5, `parking_lot_core` 0.9.12, and `scopeguard` 1.2.0 (all MIT OR Apache-2.0), and on Windows `clipboard-win` 5.4.3 and `error-code` 3.4.0 (both BSL-1.0).

`uuid` was already in the tree. `sha2` 0.11.1 was already in the tree; 0.10.9 is the version this crate calls. `png` 0.18.1 was already in the tree through the tray icon. This crate calls it, with default features off, to decode the pet sprites. No new transitive crates were added. No new crate was added for the ORBIT client. It uses `ureq` 2.12.1, which was already the HTTPS client. The HTTPS client adds these crates:

| Crate | Version | License |
| --- | --- | --- |
| base64 | 0.22.1 | MIT OR Apache-2.0 |
| block-buffer | 0.10.4 | MIT OR Apache-2.0 |
| cpufeatures | 0.2.17 | MIT OR Apache-2.0 |
| crypto-common | 0.1.7 | MIT OR Apache-2.0 |
| digest | 0.10.7 | MIT OR Apache-2.0 |
| displaydoc | 0.2.7 | MIT OR Apache-2.0 |
| form_urlencoded | 1.2.2 | MIT OR Apache-2.0 |
| generic-array | 0.14.7 | MIT |
| getrandom | 0.2.17 | MIT OR Apache-2.0 |
| icu_collections | 2.4.0 | Unicode-3.0 |
| icu_locale_core | 2.4.0 | Unicode-3.0 |
| icu_normalizer | 2.4.0 | Unicode-3.0 |
| icu_normalizer_data | 2.4.0 | Unicode-3.0 |
| icu_properties | 2.4.0 | Unicode-3.0 |
| icu_properties_data | 2.4.0 | Unicode-3.0 |
| icu_provider | 2.4.0 | Unicode-3.0 |
| idna | 1.1.0 | MIT OR Apache-2.0 |
| idna_adapter | 1.2.2 | Apache-2.0 OR MIT |
| litemap | 0.8.3 | Unicode-3.0 |
| potential_utf | 0.1.6 | Unicode-3.0 |
| ring | 0.17.14 | Apache-2.0 AND ISC |
| rustls | 0.23.46 | Apache-2.0 OR ISC OR MIT |
| rustls-pki-types | 1.15.1 | MIT OR Apache-2.0 |
| rustls-webpki | 0.103.16 | ISC |
| stable_deref_trait | 1.2.1 | MIT OR Apache-2.0 |
| subtle | 2.6.1 | BSD-3-Clause |
| synstructure | 0.14.0 | MIT |
| tinystr | 0.8.5 | Unicode-3.0 |
| untrusted | 0.9.0 | ISC |
| url | 2.5.8 | MIT OR Apache-2.0 |
| utf8_iter | 1.0.4 | Apache-2.0 OR MIT |
| wasi | 0.11.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |
| webpki-roots | 0.26.11 and 1.0.10 | CDLA-Permissive-2.0 |
| writeable | 0.6.4 | Unicode-3.0 |
| yoke | 0.8.4 | Unicode-3.0 |
| yoke-derive | 0.8.4 | Unicode-3.0 |
| zerofrom | 0.1.8 | Unicode-3.0 |
| zerofrom-derive | 0.1.8 | Unicode-3.0 |
| zerotrie | 0.2.5 | Unicode-3.0 |
| zerovec | 0.11.9 | Unicode-3.0 |
| zerovec-derive | 0.11.7 | Unicode-3.0 |

## Idle memory

Measured on Linux x86_64 with the release binary, the character hidden, a 24 hour interval, no speech bubble, every integration off, and the tray icon installed. Five `VmRSS` samples were read from `/proc/<pid>/status` after a short warmup. The median was 9.1 MiB (9276 KiB). `scripts/measure-idle.sh` repeats that sample.

## License

Stardust is licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in this work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.

Bundled art keeps its own license (CC0 1.0 and MIT). See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) and [SECURITY.md](SECURITY.md).
