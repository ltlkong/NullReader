# syntax=docker/dockerfile:1
# The nullreader image: its eight binaries and nothing else.
# No browser, no Valkey, Postgres or S3 server is in it; compose.yml runs
# those from their own images (Lightpanda's official one, a small moli image
# built from deploy/moli/Dockerfile, Chromium's headless-shell, ...). One
# image, one service a container: the role is the first argument
# (entrypoint.sh).
#
#   docker build -f deploy/Dockerfile -t nullreader .     # from the root
#
# The context is the repository's root; Dockerfile.dockerignore here lets in
# only what the build needs (never the secrets nor the build output), and
# each COPY below names what it takes.

# ---- build: the public workspace's release binaries ------------------------
# The Rust version is rust-toolchain.toml's.
FROM rust:1.100.1-trixie AS build
RUN apt-get update && apt-get install -y --no-install-recommends \
      cmake clang libclang-dev pkg-config perl make git ca-certificates \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /src
# Copy the public workspace.
COPY Cargo.toml Cargo.lock config.example.yaml ./
COPY crates crates
COPY packages packages
COPY seed/scraper seed/scraper
COPY seed/planner seed/planner
COPY seed/url-clean seed/url-clean
COPY seed/parser seed/parser
RUN --mount=type=cache,sharing=locked,target=/usr/local/cargo/registry \
    --mount=type=cache,sharing=locked,target=/usr/local/cargo/git \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked \
      -p nr-gateway -p nr-planner -p nr-worker -p nr-parser \
      -p nr-scraper-wreq -p nr-scraper-wreqlightpanda -p nr-scraper-wreqmoli -p nr-scraper-chrome \
    && mkdir -p /out \
    && cp target/release/nr-gateway target/release/nr-planner target/release/nr-worker \
          target/release/nr-parser target/release/nr-scraper-wreq \
          target/release/nr-scraper-wreqlightpanda target/release/nr-scraper-wreqmoli \
          target/release/nr-scraper-chrome /out/

# ---- the image -------------------------------------------------------------
FROM debian:trixie-slim
# What entrypoint.sh uses: curl (the worker's bucket and health checks),
# openssl (the relay CA), tini.
RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates tini curl openssl \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /out/ /opt/nullreader/bin/
COPY seed/scraper /opt/nullreader/seed/scraper
COPY seed/planner /opt/nullreader/seed/planner
COPY seed/url-clean /opt/nullreader/seed/url-clean
COPY seed/parser /opt/nullreader/seed/parser
COPY deploy/nullreader.yaml /opt/nullreader/nullreader.yaml
COPY deploy/entrypoint.sh /usr/local/bin/nullreader-entrypoint

# One unprivileged user. The two relay CA folders are made here, owned by it,
# so the volumes compose.yml mounts on them start owned by it too.
RUN useradd --system --uid 10001 --create-home --shell /usr/sbin/nologin nullreader \
    && mkdir -p /var/lib/nullreader/relay-ca /var/lib/nullreader/relay-ca-public \
    && chown -R nullreader:nullreader /var/lib/nullreader
COPY deploy/run-all.sh /opt/nullreader/run-all.sh
COPY LICENSE NOTICE THIRD_PARTY_LICENSES.md /usr/share/doc/nullreader/
COPY licenses/RUST-NOTICES.txt /usr/share/doc/nullreader/licenses/
COPY crates/nr-gateway/assets/docs/LICENSE-* /usr/share/doc/nullreader/crates/nr-gateway/assets/docs/
COPY packages/chromey-patches/UPSTREAM.md /usr/share/doc/nullreader/packages/chromey-patches/
COPY packages/chromey-patches/chromey/LICENSE-* /usr/share/doc/nullreader/packages/chromey-patches/chromey/
COPY packages/pdf-inspector-patches/UPSTREAM.md /usr/share/doc/nullreader/packages/pdf-inspector-patches/
COPY packages/pdf-inspector-patches/pdf-inspector/LICENSE /usr/share/doc/nullreader/packages/pdf-inspector-patches/pdf-inspector/
COPY packages/wreq-patches/UPSTREAM.md /usr/share/doc/nullreader/packages/wreq-patches/
COPY packages/wreq-patches/wreq/LICENSE /usr/share/doc/nullreader/packages/wreq-patches/wreq/
RUN dpkg-query -W -f='${binary:Package}\t${Version}\t${source:Package}\t${source:Version}\n' > /usr/share/doc/nullreader/licenses/SYSTEM-PACKAGES.tsv
USER nullreader
WORKDIR /opt/nullreader
EXPOSE 8088
ENTRYPOINT ["tini", "--", "/usr/local/bin/nullreader-entrypoint"]
# The role: gateway, planner, worker, parser, scraper-wreq,
# scraper-wreqlightpanda, scraper-wreqmoli, scraper-chrome, or relay-ca.
CMD ["gateway"]
