# Security policy

Report vulnerabilities through **Security → Report a vulnerability** on this repository. If private reporting is unavailable, ask the maintainers for a private reporting channel without including technical details in the public request.

Include the affected version, deployment configuration, expected impact, and enough detail for the maintainers to confirm the finding. Omit access tokens, private data, and live credentials.

NullReader's gateway ships without authentication and binds to loopback by default. Keep the gateway and backend services within a trusted network, or put authentication and TLS in front of the API. See [deployment guidance](deploy/README.md#network-access).
