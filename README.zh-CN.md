<p align="center">
  <img src="assets/logo.png" width="144" alt="NullReader logo">
</p>

<h1 align="center">NullReader</h1>

<p align="center">
  <strong>基于 Rust 构建的高性能分布式网页抓取与数据提取引擎。</strong>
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
  <a href="README.md">English</a> | <strong>简体中文</strong>
</p>

<p align="center">
  通过统一的自托管 API，实现网页抓取、整站爬取、URL 发现及搜索结果采集。
  将网页转换为<strong>面向 AI 的结构保留型 Markdown</strong>，同时支持 HTML、结构化数据及网页截图等输出格式。
</p>

<p align="center">
  <a href="#快速开始">快速开始</a> ·
  <a href="#studio">Studio</a> ·
  <a href="#mcp-接入">MCP</a> ·
  <a href="#面向-ai-的-markdown">Markdown</a> ·
  <a href="#api">API</a> ·
  <a href="#系统架构">系统架构</a> ·
  <a href="#性能测试">性能测试</a> ·
  <a href="deploy/README.md">部署指南</a> ·
  <a href="llms.txt">LLM 文档</a>
</p>

## 为什么选择 NullReader？

| 核心特性 | 实现方式 |
| --- | --- |
| **反馈驱动的抓取调度** | 调度器根据历史抓取结果和执行耗时持续优化策略，结合站点级抓取路径记录，在任务预算内评估并选择合适的抓取器和网络出口。 |
| **保留网页结构的 Markdown** | 解析器识别标题、嵌套列表、表格及代码块，保留网页内部的层级与关联关系，便于 AI 模型理解。 |
| **分布式 Worker 池** | 任务调度、网页抓取及内容解析作为独立服务运行。抓取器和解析器通过共享任务队列获取任务，支持各阶段独立水平扩展。 |
| **基于页面就绪状态的渲染机制** | 页面判定模块综合 HTTP 响应、DOM 及浏览器活动信号判断页面是否就绪。当当前抓取路径无法交付所需内容时，调度器可以选择其他路径。 |
| **可观测的任务执行过程** | 任务详情包含抓取路径决策、执行结果及各阶段耗时。所有产物均可通过统一 API 独立访问。 |
| **Web 控制台** | Studio 在浏览器中运行任意请求，并以 Markdown、渲染后的网页或结构化数据展示结果。它还列出任务及其规划和耗时，并管理代理与种子集。 |

## 快速开始

请在项目根目录下使用 Docker 和 Docker Compose 执行以下命令。

合并模式在一个 `nullreader` 容器里运行全部 7 个内部进程，由这个容器发布 Gateway API 端口。任务协调器、SQL 数据库、对象存储和两个渲染器独立运行。分布式模式为每个角色启动独立容器，由 `gateway` 发布 API 端口。两种模式都在独立的 `studio` 容器中运行 Web 控制台 Studio，由该容器发布控制台端口。

### 使用已发布的镜像

每个版本发布两个镜像：服务镜像 `nullreader/nullreader` 和控制台镜像 `nullreader/studio`。`latest` 标签支持 Linux x86-64 和 ARM64 架构。如需可复现的部署环境，建议为两个镜像固定使用同一个版本标签，例如 `v0.1.4`。从 `v0.1.3` 升级需要先做一步：[升级说明](deploy/README.md#use-a-published-image)。

Docker Hub：[nullreader/nullreader](https://hub.docker.com/r/nullreader/nullreader/tags) · [nullreader/studio](https://hub.docker.com/r/nullreader/studio/tags)

```sh
NULLREADER_IMAGE=nullreader/nullreader:latest \
NULLREADER_STUDIO_IMAGE=nullreader/studio:latest \
  docker compose -f deploy/compose.bundled.yml up -d --no-build --pull always --wait
```

在 `.env` 文件中设置 `NULLREADER_IMAGE` 和 `NULLREADER_STUDIO_IMAGE`，即可在后续 Docker Compose 命令中使用相同的镜像标签。

部署指南包含网关与控制台地址绑定、日志及自定义 YAML 配置等说明。

[部署指南](deploy/README.md#use-a-published-image)

### 从源码构建

使用本地镜像标签进行源码构建，以下命令会同时构建两个镜像。即使 `.env` 文件已经指定了已发布的镜像，也可以使用以下命令。

```sh
NULLREADER_IMAGE=nullreader:dev NULLREADER_STUDIO_IMAGE=nullreader-studio:dev \
  docker compose -f deploy/compose.bundled.yml build nullreader studio
NULLREADER_IMAGE=nullreader:dev NULLREADER_STUDIO_IMAGE=nullreader-studio:dev \
  docker compose -f deploy/compose.bundled.yml up -d --no-build --wait
```

### 分布式部署

需要独立扩容 Scraper 或 Parser 时，使用分布式部署。 [部署指南](deploy/README.md#distributed-deployment)

### 打开控制台

在浏览器中打开 [http://127.0.0.1:3000](http://127.0.0.1:3000)，即可使用 Studio 运行请求并查看结果。 [Studio](#studio)

### 体验 REST API

API 网关默认监听 `http://127.0.0.1:8088`。

访问[交互式 API 文档](http://127.0.0.1:8088/docs)，或使用 `curl` 和 `jq` 体验网页抓取功能。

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

最后一条命令将输出网页对应的 Markdown 内容。

如果任务尚未完成，可以使用返回的 `task_id` 调用 `GET /v1/tasks/{id}` 查询任务状态，并在产物就绪后获取结果。

## Studio

Studio 是 API 的 Web 控制台，提供英文和中文界面，以及浅色和深色主题。

<p align="center">
  <img src="assets/studio-overview.webp" width="49%" alt="Studio 概览页：请求输入框、成功率、耗时中位数、抓取器与代理、最新任务，以及通过 MCP 接入 Agent 的配置">
  <img src="assets/studio-playground.webp" width="49%" alt="Studio 试验场：以 Markdown 阅读视图查看 example.com 的抓取结果，并显示标题、语言和字数">
</p>

| 页面 | 内容 |
| --- | --- |
| 概览（Overview） | 控制台的起始页：输入请求、可直达对应页面的统计卡片、最新任务，以及将 AI Agent 连接到 MCP 服务器的配置方法。 |
| 试验场（Playground） | 运行 scrape、crawl、map、search、batch scrape（网址来自 CSV、TSV、Excel 或文本文件）或 parse（上传文件），并查看结果：Markdown 阅读视图、在沙箱框架中渲染的网页，以及结构化输出。 |
| 任务（Tasks） | 按时间倒序列出任务，可查看每个任务的结果和详情：规划、执行步骤及各步骤耗时。 |
| 系统（System） | 正在运行的抓取器和解析器、支持的输出格式及各项限制。 |
| 代理（Proxies） | 代理种子及其健康状态，可添加或删除种子。 |
| 种子（Seeds） | 编辑种子集：`judge`、`actions`、`planner`、`parser` 和 `url-clean`。 |

Studio 运行于独立的 `studio` 容器中。容器内的 nginx 提供控制台的静态文件，并将 `/v1`、`/docs` 和 `/mcp` 转发至 Gateway，因此控制台、API 文档与 MCP 服务器共享同一个源，默认为 `http://127.0.0.1:3000`。

通过 `NULLREADER_STUDIO_PORT` 可修改控制台的地址绑定，与 `NULLREADER_PORT` 设置 Gateway 地址的方式相同。

[部署配置](deploy/README.md#configure-the-stack)

## MCP 接入

启动 NullReader 后，即可使用 **Streamable HTTP** 协议，将 AI Agent 连接至：

`http://127.0.0.1:8088/mcp`

以 Codex CLI 为例，只需一条命令即可完成注册：

```sh
codex mcp add nullreader --url http://127.0.0.1:8088/mcp
```

| Agent 需求 | MCP 工具 |
| --- | --- |
| 读取单个网页 | 调用 `scrape`，传入 `{"url":"https://example.com/"}`。任务就绪后直接返回 Markdown。 |
| 发现网页 | 使用 `search` 获取搜索结果，使用 `map` 发现站点 URL，或使用 `crawl` 收集多个网页的产物。 |
| 查询未完成的任务 | 将返回的 `task_id` 传入 `get_task`，任务完成后可返回 Markdown 内容。 |
| 分段读取长文本 | 将 `storage_key` 和 `next_offset`（作为 `offset` 参数）传入 `read_artifact`。每次读取的文本块最大为 24 KiB。 |

截图及其他二进制产物通过 Blob API 获取。对于多人共享的部署环境，请在入口层配置访问控制。

[MCP 部署配置](deploy/README.md#mcp-access)

## 面向 AI 的 Markdown

NullReader 的 [HTML-to-Markdown 引擎](packages/doc-markdown/src/lib.rs) 基于网页文档结构进行解析，并在能够识别的情况下清理导航栏及无关界面元素。

生成的 Markdown 保留原始文档的上下文和结构关系，使 AI Agent 或检索系统能够按照章节进行文本分块和内容理解。

| 网页结构 | Markdown 输出 |
| --- | --- |
| 章节标题 | 保留标题层级及文档结构。 |
| 有序列表、无序列表及嵌套列表 | 通过列表标记与缩进保留元素顺序及父子关系。 |
| 数据表格 | 保留表头和行列关系，确保数据与对应字段正确关联。 |
| 代码示例 | 使用围栏代码块保留空白字符，并将代码与说明文字分离。 |

对于阅读和检索场景，可以直接请求 `markdown` 格式。当下游程序需要结构化数据时，还可以同时请求 `tables`、`links` 或 `records`。

## API

| API 接口 | 功能 |
| --- | --- |
| `POST /v1/scrape` | 抓取单个网页，支持 Markdown、HTML、链接、表格、结构化记录、截图等格式。 |
| `POST /v1/batch/scrape` | 在一个任务中批量抓取一组网页。 |
| `POST /v1/crawl` | 根据站点内部链接和 Sitemap 进行整站爬取，并收集网页产物。 |
| `POST /v1/map` | 发现并列出站点 URL。 |
| `POST /v1/search` | 从支持的搜索引擎中采集搜索结果。 |
| `POST /v1/parse` | 上传文件（网页、PDF、Office 文档、CSV 或 JSON），转换为所需格式。 |
| `GET /v1/tasks/{id}` | 查询任务进度或获取任务结果。 |
| `GET /v1/tasks/{id}/detail` | 查看任务规划、执行尝试及终止原因。 |
| `GET /v1/blobs/{storage_key}` | 下载任务产物。 |
| `GET /v1/capabilities` | 查询当前部署支持的输出格式及产物生成组件。 |

任务创建接口默认采用同步模式，等待任务结果返回。

设置 `"sync": false` 可以启用异步模式，接口将立即返回 `202 Accepted`，随后通过响应头 `Location` 中的 URL 查询任务状态。

如果同步请求的 HTTP 等待时间先于任务执行结束，接口同样可能返回 `202`。

Crawl 和 Search 支持返回任务截止时间或上游服务故障之前已收集的部分结果。通过任务详情接口可以进一步了解任务终止原因。

完整接口定义及请求示例请访问 `/docs` 或 `/v1/openapi.json`。

## 系统架构

![NullReader 分布式服务架构，展示 Studio 以及 HTTP、任务协调、SQL 数据库及对象存储之间的连接关系](assets/architecture.svg)

### 服务协调机制

API 客户端和 AI Agent 直接调用 Gateway，控制台发出的请求则经由 Studio 容器到达 Gateway。

Gateway 通过 HTTP 将任务创建请求转发至 Planner。

Planner 负责选择抓取路径，并将任务发布至共享任务池。多个 Scraper 和 Parser 实例直接连接任务协调器，通过原子操作领取任务。

系统使用 Pub/Sub 信号唤醒 Worker，并通过任务状态和存储 Key 实现跨进程协调。

成功交付网页的抓取任务会携带原始文档的存储 Key，发布后续解析任务。同时，其抓取结果及执行耗时将反馈至 Planner 的路径统计系统，为后续任务提供决策依据。

### 数据流转机制

1. **Scraper** 负责获取网页或通过 CDP 驱动浏览器，判断页面就绪状态，并通过内部 HTTP 接口将捕获的网页文档上传至 **Worker**。截图可以直接作为任务产物上传。

2. **Worker** 将上传的数据以流式方式写入对象存储，并生成与任务关联的存储 Key。**Parser** 通过 Worker API 读取原始文档，转换为用户请求的格式，再将各个输出文件作为独立对象上传。**Planner** 同样通过该接口读取子任务产物，并生成 Map 和 Search 的结果列表。

3. **Planner** 将已完成的任务及其产物引用持久化至 SQL 任务数据库。客户端根据返回的存储 Key，通过 `/v1/blobs/{storage_key}` 下载各个结果文件。Gateway 将下载请求转发至 Worker，由 Worker 从对象存储中流式返回文件。

对于单页面 Markdown 抓取任务，产物的存储 Key 格式如下：

`a/<date>/<task-id>/<step-id>/markdown.md`

同一份网页文档还可以在相同的步骤路径下生成 `links.json` 或 `tables.json` 等产物。

### 抓取路径

| 抓取器类型 | 职责 |
| --- | --- |
| 直接 HTTP 抓取 | 直接发送 HTTP 请求。在默认 Docker Compose 配置中，用于 robots.txt 和 Sitemap 发现。 |
| 轻量级渲染器 | 获取网页文档，并在页面需要 JavaScript 执行时进行渲染。 |
| 完整浏览器 | 使用独立浏览器容器完成完整网页渲染及截图。 |

![轻量级抓取器、HTTP Session、Relay 与独立渲染器容器之间的关系](assets/light-renderer.svg)

轻量级 Scraper 独立管理 HTTP Session，并为每次渲染建立专用 Relay。

当网页需要渲染时，Scraper 通过 CDP 创建渲染器上下文，并配置该上下文使用 Relay。

Relay 使用此前已获取的 HTML 响应首次页面导航，并通过同一个 HTTP Session 转发允许加载的子资源请求。

渲染完成后，Scraper 通过 CDP 获取渲染后的 DOM，并将捕获的网页文档交由 Worker 和 Parser 继续处理。

在 Docker Compose 中，轻量级渲染器运行于独立容器内。`relay-ca` 服务负责配置渲染器信任的证书，使 Relay 能够处理 HTTPS 连接。

容器间的具体连接方式请参考[部署指南](deploy/README.md#renderers)。

## 性能测试

以下为 2026 年 12 月 3 日进行的本地源站负载测试。

每组数据均来自一次无请求失败的测试，分别展示请求吞吐量与 p50 延迟。各引擎采用不同的运行配置，具体差异见完整测试文档。

| 本地测试场景 | 并发请求数 | NullReader | Firecrawl | Crawl4AI |
| --- | ---: | ---: | ---: | ---: |
| 小型页面（387 B） | 128 | **732 req/s · 165 ms** | 21 req/s · 6,105 ms | 25 req/s · 4,645 ms |
| 源站延迟 500 ms 的小型页面 | 128 | **187 req/s · 612 ms** | 14 req/s · 7,930 ms | 11 req/s · 10,922 ms |
| 大型页面（约 880 KB） | 64 | **205 req/s · 293 ms** | 2.5 req/s · 23,837 ms | 2.3 req/s · 26,101 ms |

有关测试硬件、引擎配置差异及多次测试之间的性能波动，请参考[完整性能测试文档](docs/benchmarks.md)。

## Advanced Stealth（高级反检测）

Advanced Stealth 通过 `nr-engine` 提供。

`nr-engine` 是一个独立分发的闭源扩展，面向要求更高的浏览器抓取场景，并与 NullReader 的分布式任务执行及产物处理流程集成。

## 自托管

默认情况下，只有两个本地回环地址端口对外映射：Gateway 的端口和 Studio 的端口。

二者均不包含内置身份认证机制，且 Studio 的源会转发完整的 `/v1` API，包括管理接口。如需在多人共享的环境中部署，请在二者之前的入口层配置身份认证及 TLS，并限制管理接口的访问权限。

更多信息请参考：

- [部署与配置](deploy/README.md)
- [安全问题报告](SECURITY.md)
- [贡献指南](CONTRIBUTING.md)

## 开源许可证

NullReader 的公开源代码采用 [Apache-2.0](LICENSE) 许可证。

有关第三方组件及版权归属的说明，请参考 [NOTICE](NOTICE) 和 [第三方许可证](THIRD_PARTY_LICENSES.md)。
