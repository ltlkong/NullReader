# moli (github.com/lexmount/moli, Apache-2.0), the wreqmoli scraper's
# renderer, from its official release binary: moli publishes no container
# image. A small image of its own, so nullreader's holds none of it.
#
#   docker build -t nullreader-moli deploy/moli      # compose.yml does it
#
# It serves DevTools on 9222 and reaches pages only through the scraper's
# relay proxy, whose CA it is given (--ca-cert, in compose.yml).
FROM debian:trixie-slim
ARG MOLI_VERSION=1.1.31
ARG TARGETARCH
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl libfontconfig1 tini \
    && case "$TARGETARCH" in \
         arm64) arch=aarch64 ;; \
         amd64) arch=x86_64 ;; \
         *) echo "unsupported architecture $TARGETARCH" >&2; exit 1 ;; \
       esac \
    && curl -fsSL "https://github.com/lexmount/moli/releases/download/v${MOLI_VERSION}/moli-${arch}-unknown-linux-gnu.tar.gz" \
       | tar xz -C /opt \
    && mv "/opt/moli-v${MOLI_VERSION}-${arch}-unknown-linux-gnu/moli" /usr/local/bin/moli \
    && mkdir -p /usr/share/doc/moli \
    && cp -r /opt/moli-v${MOLI_VERSION}-${arch}-unknown-linux-gnu/LICENSE* \
             /opt/moli-v${MOLI_VERSION}-${arch}-unknown-linux-gnu/licenses /usr/share/doc/moli/ \
    && rm -rf /opt/moli-v* \
    && apt-get purge -y curl && apt-get autoremove -y && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 moli
USER moli
EXPOSE 9222
ENTRYPOINT ["tini", "--", "moli"]
CMD ["serve", "--host", "0.0.0.0", "--port", "9222"]
