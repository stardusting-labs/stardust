# Privacy

This page restates the Privacy section of [README.md](README.md). It adds no new claims.

Stardust does not send telemetry.

`--demo` uses sample items and makes no network calls. It does not read integration secrets or prepare integration posts. A `Send test` click does not read a destination or send anything.

Stored on this computer:

- The config file holds the schedule, character position, skin, size, onboarding state, last checked time, and an optional server address. It also holds integration ids, public hosts and endpoints, public client ids, consent, and routing settings. An older alerts cursor, if one is still in the file, is cleared and is not sent. The file does not hold the access token.
- The OS keychain holds the ORBIT access token and the integration secrets that you save: destination URLs, signing secrets, PagerDuty routing keys, and MCP or Slack OAuth tokens.
- `delivery-log.json` sits beside the config file. The log keeps alert receipts and up to 512 test and state records. It does not remove alert receipts automatically. It removes the oldest test and state records when the log holds 512 of them. Each record contains destination and delivery IDs, delivery kind, number of attempts, result and reason, timestamps, HTTP status, and severity. The log does not contain alert titles, destination URLs, payloads, signing secrets, routing keys, or access or refresh tokens.

Network calls, when you are not in `--demo`:

- `POST /api/pqc/v1/account/device/code` and `POST /api/pqc/v1/account/device/token` during sign-in.
- `GET /api/pqc/v1/desktop/status` and `GET /api/pqc/v1/desktop/alerts` on each check, with the keychain token as a bearer header. A 404 with an empty body means those routes are turned off. The alerts response is the current list, with no cursor.
- Optional summary or per-alert posts to Slack, Teams, Discord, PagerDuty, or a JSON webhook that you enable.
- Optional calls to a saved ORBIT MCP endpoint or Slack MCP at `https://mcp.slack.com/mcp` when you run `integration connect`. Each uses the keychain token and sends `initialize` and `tools/list`. No MCP tool runs on a timer.
- Optional Slack OAuth calls when you run `integration oauth`. Stardust opens Slack's authorization page with the `chat:write` scope, listens on a loopback address for the redirect, and sends the authorization code to `https://slack.com/api/oauth.v2.user.access`.
- Opening your browser to an https page on the configured host when you click a bubble or start sign-in. With `launch-sign-in-window` on, the running app opens it for sign-in only when you choose Open ORBIT in browser. `stardust sign-in` in a terminal still opens it. Slack OAuth also opens its authorization page.

With `launch-sign-in-window` on, Copy code places the user code on the OS clipboard when you choose it. The code is not a secret, and nothing else is copied.
