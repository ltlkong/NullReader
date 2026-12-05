# Deploying NullReader

Run either deployment from the repository root with Docker Compose 2.24.4 or newer. Both use the same NullReader image and expose the same Gateway API.

| Mode | Compose file | NullReader containers |
| --- | --- | --- |
| Bundled | `deploy/compose.bundled.yml` | One application container runs the gateway, planner, worker, parser, and three scraper processes. It also initializes the relay certificate. |
| Distributed | `deploy/compose.yml` | One container per role, plus a one-shot certificate initializer. Scale scraper and parser pools independently. |

The task coordinator, SQL database, object store, and two browser renderers run separately in both modes.

The `nullreader` container publishes the Gateway port in bundled mode. The `gateway` container publishes it in distributed mode. The scrapers reach renderer endpoints over Compose networks.

## Use a published image

Copy [the environment example](../.env.example) to `.env`. Set `NULLREADER_IMAGE=nullreader/nullreader:latest`. Use `v0.1.3` to pin this release. Docker selects the matching image for Linux x86-64 or ARM64. You can also set the gateway address and log filter in the same file. [Docker Hub tags](https://hub.docker.com/r/nullreader/nullreader/tags)

```sh
cp .env.example .env
# Edit .env and set NULLREADER_IMAGE=nullreader/nullreader:latest.
docker compose --env-file .env -f deploy/compose.bundled.yml pull
docker compose --env-file .env -f deploy/compose.bundled.yml up -d --no-build --wait
```

The [quickstart](../README.md#quickstart) covers building from source.

When upgrading from `v0.1.2`, update the Compose files together with the image. Compose moves the published port to the application container during the upgrade.

## Distributed deployment

Use the same `.env` with the distributed Compose file.

```sh
docker compose --env-file .env -f deploy/compose.yml up -d --no-build --pull always --wait
```

When switching modes, bring down the previous Compose file first. Both modes use the same project name and named volumes by default, so the new deployment can reuse task data and artifacts.

## Configure the stack

| Setting | Purpose |
| --- | --- |
| `NULLREADER_PORT` | Gateway host binding. Default `127.0.0.1:8088`. Include the host address to keep an alternate port local, for example `127.0.0.1:9088`. |
| `RUST_LOG` | Log filter passed to NullReader containers. |
| `NULLREADER_IMAGE` | Image shared by the NullReader roles. Useful when running an image already built for this stack. |
| [deploy/nullreader.yaml](nullreader.yaml) | Compose defaults, including the route ladder, seed locations, and storage settings. |
| [config.example.yaml](../config.example.yaml) | Reference settings for running the binaries with your own configuration. |

### Mount a custom YAML file

For task deadlines, output defaults, route selection, backend addresses, or storage credentials, copy the [Compose defaults](nullreader.yaml) and edit the copy. Start the base stack once to initialize its bundled bucket. For an external object store, create the bucket named in your configuration before startup.

```sh
cp deploy/nullreader.yaml deploy/config.yaml
# Edit deploy/config.yaml before starting with the override.
docker compose --env-file .env \
  -f deploy/compose.yml -f deploy/compose.config.yml \
  up -d --no-build --wait
```

The distributed override mounts the file read-only in each application service. Set `NULLREADER_CONFIG_FILE` in `.env` to select a different file. Relative paths resolve from `deploy/`. On each start, the light scraper derives its relay address from its own container. Restart the services after changing the YAML.

For the bundled deployment, set `planner_url` to `http://127.0.0.1:8090` and `worker_url` to `http://127.0.0.1:8092` in your mounted configuration. The following command mounts that YAML in the application container.

```sh
docker compose --env-file .env \
  -f deploy/compose.bundled.yml -f deploy/compose.bundled.config.yml \
  up -d --no-build --wait
```

The standard configuration accepts `VALKEY_URL`, `POSTGRES_URL`, and `S3_ENDPOINT` when injected into the services through a Compose override. With the custom YAML, set those addresses in the file. Adjust service dependencies if replacing bundled infrastructure. The task coordinator must support `HSETEX`.

If your existing Compose YAML uses `chrome.cdp_url: http://127.0.0.1:9222`, replace that setting with `cdp_address: chrome:9222` under `chrome` when upgrading. This points the scraper at the renderer on the dedicated browser network.

By default, outbound traffic leaves through the host's network. To configure proxies, use the management API or supply a proxy file at the worker's configured `proxies_file` path before its initial seed load. Use [the proxy example](../seed/proxies.example.yaml) as a template and keep the actual file local.

## Scale and troubleshoot

Read bundled logs with `docker compose -f deploy/compose.bundled.yml logs nullreader`. For independent scaling, use the distributed file.

```sh
docker compose -f deploy/compose.yml up -d --no-build --scale parser=2 --scale scraper-wreq=2
docker compose -f deploy/compose.yml logs gateway planner worker
curl -fsS http://127.0.0.1:8088/v1/capabilities
```

`/healthz` checks process liveness. A successful scrape followed by a blob download checks the full serving path. Compose volumes persist task state, artifacts, and relay certificates across normal stops.

## Renderers

- **The lightweight renderer** exposes CDP to the light scraper on the Compose network. The scraper's per-render relay handles the page's network requests, and the scraper's HTTP session fetches resources from target sites. Certificate initialization runs inside the bundled application or in the distributed `relay-ca` service. The renderer mounts the certificate, and the light scraper mounts the signing key. See the [light renderer diagram](../README.md#scraper-routes).
- **The full browser** receives DevTools commands from its scraper over a dedicated bridge. The scraper opens browser callbacks on its address on that bridge and looks up the debugger again when reconnecting after a browser restart.

## MCP access

The gateway accepts MCP requests for loopback hosts by default. For a shared deployment, add the public hostname or host:port to the `gateway.mcp_allowed_hosts` YAML list and require authentication at ingress. Connect with a native Streamable HTTP client. See the [agent quickstart](../README.md#connect-an-agent-over-mcp).

## Network access

The default deployment is for a trusted host. The gateway has no built-in authentication, and its API includes administration endpoints. Keep the application and storage services on private networks. For shared access, enforce authentication, TLS, and request limits at ingress. The bundled store credentials suit local use. Protect the relay CA key and keep private-host fetching disabled unless the deployment requires it.
