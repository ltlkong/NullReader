# syntax=docker/dockerfile:1
# Studio, the web console: its static build, served by nginx, which proxies
# /v1, /docs and /mcp to the gateway, so the browser sees one origin. The
# gateway is NULLREADER_GATEWAY (`http://gateway:8088`: scheme, host and
# port, no path), which nginx's entrypoint writes into its config from
# default.conf.template at start.
#
#   docker build -f deploy/studio/Dockerfile -t nullreader-studio .   # from the root
#
# The context is the repository's root; Dockerfile.dockerignore here lets in
# only Studio's source (never its node_modules nor its build) and this folder.

# ---- build: Studio's static files ------------------------------------------
# The API's types (src/api/generated/) are committed: no gateway is needed.
# The files are the same on every platform: they are built once, on the
# builder's own, and only the image below is made per platform.
FROM --platform=$BUILDPLATFORM oven/bun:1.4.5 AS build
WORKDIR /src
COPY frontend/studio/package.json frontend/studio/bun.lock ./
RUN --mount=type=cache,target=/root/.bun/install/cache \
    bun install --frozen-lockfile
COPY frontend/studio ./
RUN bun run build
# The notices of the npm packages the build may bundle.
COPY deploy/studio/notices.ts /notices.ts
RUN bun /notices.ts /src /src/THIRD_PARTY_NOTICES.txt

# ---- the image -------------------------------------------------------------
FROM nginx:1.30.8-alpine
# The image's entrypoint reads the container's resolvers into
# NGINX_LOCAL_RESOLVERS: the proxy resolves the gateway's name as requests
# come, not once at start.
ENV NGINX_ENTRYPOINT_LOCAL_RESOLVERS=1
COPY deploy/studio/default.conf.template /etc/nginx/templates/default.conf.template
COPY --from=build /src/dist /usr/share/nginx/studio
# Licenses: nginx's are the base image's, under /usr/share/licenses/; the
# npm packages' notices and the Alpine packages installed, with their
# licenses, are here.
COPY --from=build /src/THIRD_PARTY_NOTICES.txt /usr/share/doc/nullreader-studio/
COPY LICENSE NOTICE THIRD_PARTY_LICENSES.md /usr/share/doc/nullreader-studio/
RUN apk list -I > /usr/share/doc/nullreader-studio/SYSTEM-PACKAGES.txt
