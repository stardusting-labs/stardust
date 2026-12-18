# Security

Stardust is an early preview. Report a vulnerability through GitHub private advisories:

https://github.com/stardusting-labs/stardust/security/advisories/new

For the free HelloOrbit MCP client, local stdio server, or composite GitHub
Action, you can also email hello@helloorbit.app. Include the affected version or
commit, the impact, and the smallest safe reproduction.

Please do not attach access tokens, keychain exports, or config files that contain a cursor you do not want published. Never post credentials, private keys, customer data, or other secrets in an issue, pull request, Action log, or test fixture. Use synthetic values in tests. Revoke any credential that may have been exposed before reporting it. A short description and a way to reproduce the issue are enough.

This policy covers the Stardust app and the open client in this repository. It does not cover a separately hosted HelloOrbit service. Send findings about a hosted service to the same email address without probing beyond the minimum needed to describe the concern.

By default the app talks only to `https://helloorbit.app`, or to the server named in config or `STARDUST_SERVER_URL`. The access token stays in the OS keychain for at most 5 minutes and is not written to logs. Links that leave the app must be https on that same host.
