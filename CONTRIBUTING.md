# Contributing

Open an issue for a reproducible bug or a change you would like to discuss. Include the version, requested formats, expected result, and the task detail when it helps explain what happened. Remove credentials and private URLs from reports. Use the [security policy](SECURITY.md) for vulnerability reports.

Use the Rust version in [rust-toolchain.toml](rust-toolchain.toml). On Linux, the [Docker build stage](deploy/Dockerfile) lists the native build dependencies. Run these checks before submitting a pull request.

```sh
cargo fmt --all --check
cargo test --locked --workspace
docker compose -f deploy/compose.yml config --quiet
```

For Studio, the web console in [frontend/studio](frontend/studio), use [Bun](https://bun.sh) in that folder.

```sh
bun install --frozen-lockfile
bun run check
bun run test
```

Keep each pull request focused. For parser or routing changes, use a small, reproducible fixture and verify the affected output. Integration tests marked `#[ignore]` require the services described in their ignore messages.

Contributions are submitted under Apache-2.0 unless explicitly stated otherwise, as described in section 5 of the [license](LICENSE). Include the applicable licenses and attribution when contributing third-party material.
