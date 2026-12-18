---
name: helloorbit
description: Use HelloOrbit's reviewed read-only PQC evidence tools for TLS classification, evidence checklists, and public endpoint observations. The three deterministic tools run locally without an account; the endpoint tool needs a configured HelloOrbit server.
---

# HelloOrbit

Use this skill when a user asks for HelloOrbit's public PQC evidence method,
classification of a caller-supplied TLS named-group id or certificate signature
OID, an evidence checklist, or a public endpoint observation.

HelloOrbit results are evidence for a qualified human reviewer, not a security
or compliance verdict. Never claim that a caller-supplied observation was
independently verified. Do not send source trees, secrets, tenant data, or
targets you are not authorized to check to the endpoint tool.

## Tools

These three tools run entirely on the customer machine. They need no account,
network connection, token, or remote server:

- `stardust_public_methodology` takes no arguments. It returns the evidence
  vocabulary, review steps, support path, and limits.
- `stardust_classify_tls_observation` takes `named_group_id` (integer 0-65535)
  and optional `certificate_signature_oid` (numeric dotted OID). It classifies
  only the supplied identifier; it does not connect to a host.
- `stardust_prepare_evidence_checklist` takes `evidence_kinds`, an array of
  unique labels from `tls-observation`, `certificate-metadata`, `key-metadata`,
  `vendor-statement`, `migration-plan`, `test-result`,
  `deployment-inventory`, and `approval-record`. Labels are claims, not proof.

`stardust_check_public_endpoint` is different. It calls the configured
HelloOrbit endpoint observation API and is subject to server-side policy. Use
it only for a domain the user is authorized to check. It accepts only a
`domain` value and rejects other arguments before transport. It is unavailable
in local-only mode.

Call the tools through the HelloOrbit MCP server when it is connected. If the
CLI is installed, the same local calls are:

```sh
helloorbit call --tool stardust_public_methodology
helloorbit call --tool stardust_classify_tls_observation \
  --arguments '{"named_group_id":4588}'
helloorbit call --tool stardust_prepare_evidence_checklist \
  --arguments '{"evidence_kinds":["tls-observation","vendor-statement"]}'
```

For the remote endpoint tool, configure the HTTPS URL for your HelloOrbit
deployment:

```sh
export HELLOORBIT_MCP_URL='https://helloorbit.app/api/pqc/v1/stardust/free/mcp'
export HELLOORBIT_AUTH_REQUIRED='1'
helloorbit call --tool stardust_check_public_endpoint \
  --arguments '{"domain":"example.com"}'
```

`--show-payload` prints the canonical MCP payload without contacting a server.
`--public` removes local paths and private fields. Do not retry a rate-limited
endpoint call in a loop.

## Plans and sign-in limits

Plan metadata may name Free preview, Standard, Professional, or Enterprise.
These labels do not configure an MCP usage quota: usage remains unmetered by
this client and any quota remaining value is unknown. Enterprise availability
in a catalog is not tenant-specific Enterprise entitlement. Never turn a plan
label into a claim that a paid scan or endpoint observation is authorized.

Local tools always work signed out. Sign-in is off by default. Remote sign-in
uses HelloOrbit's account device flow and stores the access token and issuing
origin in the operating-system keychain under `app.helloorbit.mcp` / `default`.
A keychain credential is sent only to that issuing origin. Never create or
request a token file. A signed-out remote command prints the login URL and
exits non-zero; do not try to bypass that result.

For Orca, add the local proxy with:

```sh
helloorbit register --client orca --yes
```

Keep the local `helloorbit-mcp serve` command. Do not replace it with a remote
URL, because a direct connection bypasses the local argument checks. If the
remote server needs sign-in, run `helloorbit login` once.