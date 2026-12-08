# Deploying NullReader

Run either deployment from the repository root with Docker Compose 2.24.4 or newer. Both use the same NullReader and Studio images and expose the same Gateway API and web console.

| Mode | Compose file | NullReader containers |
| --- | --- | --- |
| Bundled | `deploy/compose.bundled.yml` | One application container runs the gateway, planner, worker, parser, and three scraper processes. It also initializes the relay certificate. The `studio` container serves the console. |
| Distributed | `deploy/compose.yml` | One container per role, plus a one-shot certificate initializer and the `studio` container for the console. Scale scraper and parser pools independently. |

The task coordinator, SQL database, object store, and two browser renderers run separately in both modes.

The `nullreader` container publishes the Gateway port in bundled mode. The `gateway` container publishes it in distributed mode. In both modes the `studio` container publishes the console port: its nginx serves Studio's static build and forwards `/v1`, `/docs`, and `/mcp` to the gateway over the Compose network, so the console, the API reference, and the MCP server share one origin. The scrapers reach renderer endpoints over Compose networks.

## Use a published image

A release publishes two images: `nullreader/nullreader` for the NullReader roles and `nullreader/studio` for the console. Copy [the environment example](../.env.example) to `.env`. Set `NULLREADER_IMAGE=nullreader/nullreader:latest` and `NULLREADER_STUDIO_IMAGE=nullreader/studio:latest`. Use the same release tag on both, such as `v0.1.4`, to pin a release. Docker selects the matching image for Linux x86-64 or ARM64. You can also set the gateway and console addresses and the log filter in the same file. Docker Hub tags: [nullreader/nullreader](https://hub.docker.com/r/nullreader/nullreader/tags) · [nullreader/studio](https://hub.docker.com/r/nullreader/studio/tags)

```sh
cp .env.example .env
# Edit .env and set NULLREADER_IMAGE=nullreader/nullreader:latest
# and NULLREADER_STUDIO_IMAGE=nullreader/studio:latest.
docker compose --env-file .env -f deploy/compose.bundled.yml pull
docker compose --env-file .env -f deploy/compose.bundled.yml up -d --no-build --wait
```

The [quickstart](../README.md#quickstart) covers building both images from source.

When upgrading from `v0.1.3`, remove the Valkey volume before starting `v0.1.4`: the seed sets it stored no longer check, and the services do not start with them. Stop the deployment with the Compose file you run, then remove the volume:

```sh
docker compose --env-file .env -f deploy/compose.bundled.yml down
docker volume rm nullreader_valkey
```

Valkey holds the live tasks, the seed sets, the proxies, and what the planner learned of each site. Task results stay in Postgres and object storage. Upload seed sets you edited again and add proxies again; a `seed/proxies.yaml` is loaded again at start.

When upgrading from `v0.1.2`, update the Compose files together with the image. Compose moves the published port to the application container during the upgrade.

Postgres is version 19 on its own volume, `postgres19`. A deployment that ran Postgres 17 starts with an empty database; its old volume, `postgres`, is left as it was.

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
| `NULLREADER_STUDIO_PORT` | Studio host binding. Default `127.0.0.1:3000`. Include the host address to keep an alternate port local, for example `127.0.0.1:3001`. |
| `RUST_LOG` | Log filter passed to NullReader containers. |
| `NULLREADER_IMAGE` | Image shared by the NullReader roles. Useful when running an image already built for this stack. |
| `NULLREADER_STUDIO_IMAGE` | Studio's image. Default `nullreader-studio:latest`, built from source. The published image is `nullreader/studio`. |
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

Read bundled logs with `docker compose -f deploy/compose.bundled.yml logs nullreader`, and the console's with `logs studio`. For independent scaling, use the distributed file.

```sh
docker compose -f deploy/compose.yml up -d --no-build --scale parser=2 --scale scraper-wreq=2
docker compose -f deploy/compose.yml logs gateway planner worker
curl -fsS http://127.0.0.1:8088/v1/capabilities
```

`/healthz` checks process liveness. A successful scrape followed by a blob download checks the full serving path. Compose volumes persist task state, artifacts, and relay certificates across normal stops.

## Renderers

- **The lightweight renderer** exposes CDP to the light scraper on the Compose network. The scraper's per-render relay handles the page's network requests, and the scraper's HTTP session fetches resources from target sites. Certificate initialization runs inside the bundled application or in the distributed `relay-ca` service. The renderer mounts the certificate, and the light scraper mounts the signing key. See the [light renderer diagram](../README.md#scraper-routes).
- **The second lightweight renderer**, moli, and its scraper `scraper-wreqmoli` are in the distributed file but not started by default. Start them with the `moli` profile: `docker compose -f deploy/compose.yml --profile moli up -d`. The bundled file does not run them.
- **The full browser** receives DevTools commands from its scraper over a dedicated bridge. The scraper opens browser callbacks on its address on that bridge and looks up the debugger again when reconnecting after a browser restart.

## MCP access

The gateway accepts MCP requests for loopback hosts by default. For a shared deployment, add the public hostname or host:port to the `gateway.mcp_allowed_hosts` YAML list and require authentication at ingress. Studio forwards `/mcp` with the caller's host, so an agent connecting through the console's origin needs that origin's host in the same list. Connect with a native Streamable HTTP client. See the [agent quickstart](../README.md#connect-an-agent-over-mcp).

## Network access

The default deployment is for a trusted host. Two ports are published, the gateway's and Studio's, both on loopback. Neither has built-in authentication, the gateway's API includes administration endpoints, and Studio's origin forwards that whole API. Keep the application and storage services on private networks. For shared access, enforce authentication, TLS, and request limits at ingress, in front of both. The bundled store credentials suit local use. Protect the relay CA key and keep private-host fetching disabled unless the deployment requires it.
