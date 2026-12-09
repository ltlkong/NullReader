<p align="center">
  <img src="assets/logo.png" width="144" alt="NullReader logo">
</p>

<h1 align="center">NullReader</h1>

<p align="center">
  <strong>A Rust-native distributed engine for web crawling and extraction.</strong>
</p>
<p align="center">
  <strong>English</strong> |
  <a href="README.zh-CN.md">简体中文</a>
</p>
<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-Apache--2.0-blue?style=flat-square" alt="License"></a>
  <a href="https://hub.docker.com/r/nullreader/nullreader">
    <img src="https://img.shields.io/docker/pulls/nullreader/nullreader?style=flat-square&logo=docker" alt="Docker Pulls">
  </a>
  <img src="https://img.shields.io/badge/Rust-Native-000000?style=flat-square&logo=rust" alt="Rust">
  <img src="https://img.shields.io/badge/MCP-Supported-blue?style=flat-square" alt="MCP">
  <img src="https://img.shields.io/badge/Self--Hosted-Ready-green?style=flat-square" alt="Self Hosted">
</p>

<p align="center">
  Scrape a page, crawl a site, map its URLs, or collect search results through one self-hosted API.
  Turn web pages into <strong>structure-preserving Markdown for AI</strong>, as well as HTML, structured records, and screenshots.
</p>

<p align="center">
  <a href="#quickstart">Quickstart</a> ·
  <a href="#studio">Studio</a> ·
  <a href="#connect-an-agent-over-mcp">MCP</a> ·
  <a href="#markdown-for-ai">Markdown</a> ·
  <a href="#api">API</a> ·
  <a href="#architecture">Architecture</a> ·
  <a href="#local-benchmarks">Benchmarks</a> ·
  <a href="deploy/README.md">Deployment</a> ·
  <a href="llms.txt">LLM Docs</a>
</p>

## Why NullReader?

| Capability | How it works |
| --- | --- |
| **Feedback-driven crawl planning** | The planner learns from observed outcomes and timings. It uses site-level route history to estimate which scraper and network exit can deliver the requested formats within the task budget. |
| **Structure-preserving Markdown** | The parser recognizes headings, nested lists, tables, and code blocks, keeping the relationships inside the page visible to AI models. |
| **Distributed worker pools** | Planning, fetching, and parsing run as separate services. Scraper and parser workers claim work from shared queues, so you can scale those stages independently. |
| **Readiness-aware rendering** | The page judge uses response, DOM, and browser activity signals to decide whether a page is ready. The planner can select another route when an attempt cannot deliver the page. |
| **Inspectable execution** | Task details show route decisions, attempt outcomes, and timings. Result files are individually addressable through the same API. |
| **Web console** | Studio runs any request in the browser and shows its result as Markdown, as the page drawn, or as structured data. It also lists tasks with their plans and timings, and manages proxies and seed sets. |

## Quickstart

Run the commands from the repository root with Docker and Compose.

The bundled deployment runs all seven NullReader roles in one `nullreader` container, which also publishes the Gateway API port. The task coordinator, SQL database, object storage, and two renderers run separately. The distributed deployment runs each role in its own container and publishes the API port from `gateway`. Both run Studio, the web console, in its own `studio` container, which publishes the console port.

### Use the published image

Each release publishes two images: `nullreader/nullreader` for the services and `nullreader/studio` for the console. The `latest` tags support Linux x86-64 and ARM64. Pin the same release tag on both, such as `v0.1.4`, for a reproducible deployment. Upgrading from `v0.1.3` needs one step first: [upgrade notes](deploy/README.md#use-a-published-image). Docker Hub: [nullreader/nullreader](https://hub.docker.com/r/nullreader/nullreader/tags) · [nullreader/studio](https://hub.docker.com/r/nullreader/studio/tags)

```sh
NULLREADER_IMAGE=nullreader/nullreader:latest \
NULLREADER_STUDIO_IMAGE=nullreader/studio:latest \
  docker compose -f deploy/compose.bundled.yml up -d --no-build --pull always --wait
```

Set `NULLREADER_IMAGE` and `NULLREADER_STUDIO_IMAGE` in your `.env` file to use the same tags in later Compose commands. The deployment guide covers gateway and console binding, logging, and custom YAML configuration. [Deployment guide](deploy/README.md#use-a-published-image)

### Build from source

Use local tags for the source build, which builds both images. This also works if your `.env` already selects the published images.

```sh
NULLREADER_IMAGE=nullreader:dev NULLREADER_STUDIO_IMAGE=nullreader-studio:dev \
  docker compose -f deploy/compose.bundled.yml build nullreader studio
NULLREADER_IMAGE=nullreader:dev NULLREADER_STUDIO_IMAGE=nullreader-studio:dev \
  docker compose -f deploy/compose.bundled.yml up -d --no-build --wait
```

### Run the roles separately

Use the distributed deployment to scale scraper and parser pools independently. [Distributed deployment](deploy/README.md#distributed-deployment)

### Open the console

Open Studio at [http://127.0.0.1:3000](http://127.0.0.1:3000) to run a request and read its result in the browser. [Studio](#studio)

### Try the REST API

The gateway listens at `http://127.0.0.1:8088`. Open [the interactive API reference](http://127.0.0.1:8088/docs), or try a scrape with `curl` and `jq`.

```sh
api=http://127.0.0.1:8088

task=$(curl -fsS "$api/v1/scrape" \
  -H 'Content-Type: application/json' \
  -d '{"url":"https://example.com","formats":["markdown"]}')

key=$(printf '%s\n' "$task" | jq -er '
  select(.status == "success")
  | .artifacts[]
  | select(.format == "markdown")
  | .storage_key
')

curl -fsS "$api/v1/blobs/$key"
```

The last command prints the page's Markdown. If the task is still pending, use its `task_id` with `GET /v1/tasks/{id}` and read the artifact once it is ready.

## Studio

Studio is the web console for the API, in English and Chinese, with a light and a dark theme.

<p align="center">
  <img src="assets/studio-overview.webp" width="49%" alt="Studio's overview: a request box, the success rate, median time, scrapers and proxies, the recent tasks, and the setup to connect an agent over MCP">
  <img src="assets/studio-playground.webp" width="49%" alt="Studio's playground: a scrape of example.com read as Markdown, with a glance at its title, language, and words">
</p>

| Section | What it shows |
| --- | --- |
| Overview | Where the console starts: a request typed, figures that open their sections, the newest tasks, and the setup to connect an AI agent to the MCP server. |
| Playground | Run a scrape, crawl, map, search, batch scrape (its addresses from a CSV, TSV, Excel, or text file), or parse (a file uploaded), and read the result: Markdown in a reader, the page drawn in a sandboxed frame, and structured outputs. |
| Tasks | The tasks, newest first, each with its result and its detail: the plan, the steps, and their timings. |
| System | The scrapers and parsers running, the formats, and the limits. |
| Proxies | The proxy seeds with their health. Add or delete a seed. |
| Seeds | Edit the seed sets: `judge`, `actions`, `planner`, `parser`, and `url-clean`. |

Studio runs in its own container, `studio`. Its nginx serves the console's static build and forwards `/v1`, `/docs`, and `/mcp` to the gateway, so the console, the API reference, and the MCP server share one origin: `http://127.0.0.1:3000` by default. Set `NULLREADER_STUDIO_PORT` to change the console's binding, as `NULLREADER_PORT` sets the gateway's. [Deployment settings](deploy/README.md#configure-the-stack)

## Connect an agent over MCP

Start NullReader, then connect your agent to `http://127.0.0.1:8088/mcp` over **Streamable HTTP**. With the Codex CLI, register the gateway in one command.

```sh
codex mcp add nullreader --url http://127.0.0.1:8088/mcp
```

| What the agent wants | MCP tool |
| --- | --- |
| Read one page | Call `scrape` with `{"url":"https://example.com/"}`. It returns Markdown directly when ready. |
| Find pages | Use `search` for web results, `map` to list URLs on a site, or `crawl` to collect page artifacts. |
| Continue a pending task | Pass the returned `task_id` to `get_task`. The same task can return Markdown when it finishes. |
| Read more of a long result | Pass the `storage_key` and `next_offset` as `offset` to `read_artifact`. Each text chunk is at most 24 KiB. |

Screenshots and other binary artifacts use the blob API. Configure shared deployments at ingress. [MCP deployment settings](deploy/README.md#mcp-access)

## Markdown for AI

The [HTML-to-Markdown engine](packages/doc-markdown/src/lib.rs) reads the document structure and cleans up navigation and interface clutter where it can identify it. It produces Markdown that an AI agent or retrieval pipeline can chunk by section and interpret with the surrounding context intact.

| Page structure | Markdown output |
| --- | --- |
| Section headings | Heading levels carry the document hierarchy. |
| Ordered, unordered, and nested lists | List markers and indentation retain item order and parent-child relationships. |
| Data tables | Table headers and aligned rows keep values associated with their columns. |
| Code samples | Fenced blocks preserve whitespace and separate code from explanatory text. |

Request `markdown` for reading and retrieval, or add `tables`, `links`, or `records` when downstream code needs structured data.

## API

| Endpoint | Use |
| --- | --- |
| `POST /v1/scrape` | Fetch one page as Markdown, HTML, links, tables, records, a screenshot, or other supported formats. |
| `POST /v1/batch/scrape` | Scrape a list of pages in one task. |
| `POST /v1/crawl` | Follow links and sitemaps within a site and collect page artifacts. |
| `POST /v1/map` | List a site's URLs. |
| `POST /v1/search` | Collect results from supported search engines. |
| `POST /v1/parse` | Upload a file (a page, PDF, office document, CSV or JSON) and convert it to the formats asked. |
| `GET /v1/tasks/{id}` | Check progress or retrieve the task's result. |
| `GET /v1/tasks/{id}/detail` | Inspect the plan, attempts, and reasons for stopping. |
| `GET /v1/blobs/{storage_key}` | Download a result file. |
| `GET /v1/capabilities` | Discover the formats and producers available in this deployment. |

Task creation waits for a result by default. Set `"sync": false` to get `202 Accepted` immediately, then poll the URL in the `Location` header. A synchronous request can also return `202` if its HTTP wait expires before the task finishes.

Crawl and search can return results collected before a deadline or an upstream failure. Consult the task detail when you need to know why collection stopped. For schemas and examples, use `/docs` or `/v1/openapi.json`.

## Architecture

![Service topology showing Studio and the HTTP, task coordination, SQL, and object storage connections](assets/architecture.svg)

### How services coordinate

API clients and agents call the Gateway directly, and the console's calls reach it through Studio's container. The Gateway forwards task creation to the Planner over HTTP. The Planner chooses the route and publishes work to shared task pools. Scraper and parser replicas connect directly to the task coordinator and claim jobs with atomic operations. Pub/Sub signals wake workers, and task state and storage keys let stages coordinate across processes. A winning scrape publishes the required parse jobs with the captured document's key. Its outcome and timing also feed the Planner's route statistics for future tasks.

### How files move

1. The **Scraper** fetches the page or drives a browser over CDP, evaluates readiness, and uploads the captured document to the **Worker** over internal HTTP. Screenshots can be uploaded directly as artifacts.
2. The **Worker** streams the upload into object storage under a task-scoped key. The **Parser** reads the stored document by key through the same Worker API, converts it into the requested formats, and uploads each output as a separate object. The **Planner** also uses this API to read child artifacts and write the result lists for Map and Search.
3. The **Planner** persists the finished task and its artifact references in the SQL task database. The client reads the returned keys and downloads each file from `/v1/blobs/{storage_key}`. The Gateway forwards the request to the Worker, which streams the object from storage.

For a single-page Markdown job, a result key takes the form `a/<date>/<task-id>/<step-id>/markdown.md`. The same capture can also produce `links.json` or `tables.json` under that step's prefix.

### Scraper routes

| Scraper kind | Role |
| --- | --- |
| Direct fetch | Direct HTTP fetches. The default Compose configuration uses it for robots.txt and sitemap discovery. |
| Lightweight renderer | Fetches the document and renders it when the page needs JavaScript. |
| Full browser | Uses a separate browser container for full rendering and screenshot output. |

![Light scraper with its HTTP session and relay, and the lightweight renderer in a separate container](assets/light-renderer.svg)

The light scraper owns the HTTP session and a per-render relay. When it needs to render, it opens a renderer context over CDP and configures that context to use the relay. The relay answers the first navigation from the HTML already captured and forwards allowed subresource requests through the same HTTP session. The scraper reads the rendered DOM over CDP and hands the captured document to the usual Worker and Parser pipeline.

Compose runs the lightweight renderer in a separate container. The `relay-ca` setup makes the certificate trusted by the renderer for the relay's HTTPS connections. See the [deployment guide](deploy/README.md#renderers) for container wiring.

## Local benchmarks

Local-origin load tests on December 3, 2026. Each cell reports throughput and p50 latency from one run with zero request failures. The tools ran with different configurations, detailed in the benchmark notes.

| Local fixture | Requests in flight | NullReader | Firecrawl | Crawl4AI |
| --- | ---: | ---: | ---: | ---: |
| Small page (387 B) | 128 | **732 req/s · 165 ms** | 21 req/s · 6,105 ms | 25 req/s · 4,645 ms |
| Small page with a 500 ms origin delay | 128 | **187 req/s · 612 ms** | 14 req/s · 7,930 ms | 11 req/s · 10,922 ms |
| Large page (about 880 KB) | 64 | **205 req/s · 293 ms** | 2.5 req/s · 23,837 ms | 2.3 req/s · 26,101 ms |

See the [local benchmark notes](docs/benchmarks.md) for hardware, configuration differences, and run-to-run variation.

## Advanced Stealth

Advanced Stealth is available through `nr-engine`, a separately distributed closed-source extension for demanding browser-based crawling workloads. It integrates with NullReader's distributed task execution and artifact pipeline.

## Self-hosting

Two loopback ports are published by default: the gateway's and Studio's. Neither has built-in authentication, and Studio's origin forwards the whole `/v1` API, management endpoints included. For shared access, put authentication and TLS in front of both and restrict access to the management endpoints. See [deployment and configuration](deploy/README.md) and [security reporting](SECURITY.md).

To work on the source, start with [contributing](CONTRIBUTING.md).

## License

The public NullReader source is licensed under [Apache-2.0](LICENSE). See [NOTICE](NOTICE) and [third-party licenses](THIRD_PARTY_LICENSES.md) for bundled components and attributions.
