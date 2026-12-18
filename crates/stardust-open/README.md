# HelloOrbit MCP, CLI, and GitHub Action

This package is part of Stardust. It is an open client for the reviewed
HelloOrbit MCP manifest. It contains no server, engine, repository scanner, or
paid-tool code. The caller supplies the model. HelloOrbit supplies four read-only
tools; each result is evidence for human review, not a compliance verdict.

The three deterministic tools run entirely on the customer machine. The
optional endpoint observation tool uses the configured HelloOrbit HTTPS API.
The client never accepts a source tree, starts a paid scan, or changes a
customer target. Local tools make no network connection. For a remote endpoint
observation, it accepts only a `domain` value and sends that value to the
configured HelloOrbit HTTPS endpoint. The service returns cryptographic
metadata. The client does not collect source code, files, secrets, or tenant
data. The observation engine stays on the HelloOrbit server.

## Binaries

- `helloorbit-mcp`: local stdio MCP server for a customer-provided model
- `helloorbit`: command-line client
- `helloorbit-action`: GitHub Action runner

The package supports MCP protocol `2025-06-18` through `rmcp =3.12.1`.

## Local tools

These tools need no account, network connection, token, or remote server:

- `stardust_public_methodology`
- `stardust_classify_tls_observation`
- `stardust_prepare_evidence_checklist`

`stardust_check_public_endpoint` is different: it calls the configured
HelloOrbit endpoint observation API and is subject to server-side policy. A
remote tool that is not in this reviewed manifest is never listed or called.

## Configuration

For remote operations, set:

```sh
export HELLOORBIT_MCP_URL='https://helloorbit.app/api/pqc/v1/stardust/free/mcp'
export HELLOORBIT_AUTH_REQUIRED='1'
```

HTTPS is required except for loopback test fixtures. `--url URL` overrides only
the URL for that command. Only `HELLOORBIT_MCP_URL` is read; legacy environment
variable names are not accepted.

Sign-in is off by default. For local tools, leave `HELLOORBIT_AUTH_REQUIRED`
unset or `0`; no credential is read. When the sign-in switch is off, a remote
token may be supplied as `HELLOORBIT_MCP_TOKEN` (without the `Bearer ` prefix).
The token is not logged, and debug output redacts it.

When sign-in is enabled, `helloorbit login` uses the documented HelloOrbit
account device routes:

- `POST https://helloorbit.app/api/pqc/v1/account/device/code`
- `POST https://helloorbit.app/api/pqc/v1/account/device/token`

It prints the verification link and opens it in your browser. If the browser
does not open, use the printed link. Both requests use a JSON body. The device request sends `{}`. The token
request sends only `grant_type` and `device_code`.
`HELLOORBIT_OAUTH_DEVICE_URL` and `HELLOORBIT_OAUTH_TOKEN_URL` can override
these routes for a deployment you control. Availability depends on that
deployment. The access token and its issuing origin are stored in the
operating-system keychain under `app.helloorbit.mcp` / `default`, never in a
token file. A keychain credential is sent only to its issuing origin. An
explicitly supplied environment token remains caller-directed. A signed-out
remote command prints the login URL and exits non-zero.

## Local stdio MCP server

Build from the Stardust repository root with Rust 1.100.1 (the repository toolchain):

```sh
cargo build --locked --release -p stardust-open --bin helloorbit-mcp
cargo build --locked --release -p stardust-open --bin helloorbit
cargo build --locked --release -p stardust-open --bin helloorbit-action
```

With no remote URL, `helloorbit-mcp` serves the three local tools. To force
local-only mode even when a URL exists, pass `--local-only`. To add the remote
endpoint tool, configure `HELLOORBIT_MCP_URL`; the model still runs on the
customer machine and all deterministic tool calls stay local.

Example MCP client configuration:

```json
{
  "mcpServers": {
    "helloorbit": {
      "command": "/absolute/path/to/helloorbit-mcp",
      "args": ["serve"],
      "env": {
        "HELLOORBIT_MCP_URL": "https://helloorbit.app/api/pqc/v1/stardust/free/mcp",
        "HELLOORBIT_AUTH_REQUIRED": "1"
      }
    }
  }
}
```

`helloorbit register --client claude-code|codex|cursor|orca --yes` writes this
configuration after explicit consent. It defaults to the `helloorbit-mcp`
binary beside the running `helloorbit` executable and never writes a
credential. Orca registration delegates to Orca's own
`orca bot tools add` command instead of editing Orca configuration files.

## Use HelloOrbit in your agent workspace

After setting the URL and auth environment shown above, use one line for your
workspace:

- Claude Code: `helloorbit register --client claude-code --yes`
- Codex: `helloorbit register --client codex --yes`
- Cursor: `helloorbit register --client cursor --yes`
- Orca: `helloorbit register --client orca --yes`

Orca's general form is `orca bot tools add <URL or start command>`. Keep the
local `helloorbit-mcp serve` command so the proxy checks remote tool arguments
before they leave the machine. Do not replace it with a remote URL. The
registration helper passes the URL and sign-in setting to the local proxy. If
the remote server needs sign-in, run `helloorbit login` once. Without a remote
URL, all three deterministic tools work locally in every workspace. The
portable agent skill is `skills/helloorbit/SKILL.md`.

## CLI

```sh
helloorbit tools
helloorbit call --tool stardust_public_methodology
helloorbit call \
  --tool stardust_classify_tls_observation \
  --arguments '{"named_group_id":4588}'
helloorbit call \
  --tool stardust_prepare_evidence_checklist \
  --arguments-file ./checklist.json
helloorbit call --tool stardust_public_methodology --show-payload
helloorbit call --tool stardust_public_methodology --public
helloorbit call --tool stardust_check_public_endpoint --sarif
```

Local calls do not read auth state. Arguments must be one JSON object of at
most 8 KiB. `--show-payload` prints the exact canonical payload without
contacting a server. `--public` removes local paths and private fields before
printing. Errors are fixed messages and never echo arguments or credentials.

The published payload schema is
`schemas/tool-call-payload-v1.json`. SARIF output is limited to the reviewed
subset in `schemas/sarif-2.1.0-subset.json`: a public endpoint observation is
reported as a note for human review, without source locations.

## GitHub Action

The composite action is local-only. It does not request a GitHub OIDC token,
accept a bearer-token input, or call a remote endpoint. Use the CLI for a
configured remote MCP route.

```yaml
permissions:
  contents: read
steps:
  - uses: dtolnay/rust-toolchain@<full-length-commit-sha>
  - id: helloorbit
    uses: stardusting-labs/stardust/crates/stardust-open@<full-length-commit-sha>
    with: { tool: stardust_public_methodology }
  - run: printf '%s\n' "$RESULT"
    env:
      RESULT: ${{ steps.helloorbit.outputs.result }}
```

Replace both placeholders with full-length commit SHAs you have reviewed. The
Action builds from its own manifest in `crates/stardust-open`, not from the
caller's Cargo workspace. Never run it with `pull_request_target` and a checkout
of untrusted code.

Available inputs are `command` (`list` or `call`), `tool`, `arguments`,
`format` (`json` or `sarif`), `show-payload`, and `on-quota` (`fail` or `warn`).
The `url` input is reserved for the future remote mode. The action does not use
it to send a request or a credential.
Results are public projections before JSON or SARIF output, so local finding
paths and private fields are not written to the workflow log. Quota failures
honor `on-quota`; the action does not start a paid scan or publish an endpoint.

## Verification

Run focused checks from the Stardust repository root:

```sh
cargo test --locked -p stardust-open
cargo fmt --all -- --check
cargo clippy -p stardust-open --all-targets -- -D warnings
```

The action does not publish a crate or create a release.

## Security and license

See [SECURITY.md](../../SECURITY.md) for reporting instructions. This crate is
licensed under either of [LICENSE-APACHE](../../LICENSE-APACHE) or
[LICENSE-MIT](../../LICENSE-MIT), at your option. The HelloOrbit notice is in
[THIRD_PARTY_NOTICES.md](../../THIRD_PARTY_NOTICES.md).