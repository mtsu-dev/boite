# syntax=docker/dockerfile:1
# The `cache` target below builds `deps`, `agents` and `os`, which depend only on
# lockfiles and pinned images, never on the sources: CI caches those layers alone
# (.github/actions/server-image). `build` copies the sources and stays out of it.
FROM oven/bun:1.4.5@sha256:3aa040e5445efa09d75bb428a64ba50db13e2b3ac9b6b0c7f145615f62b2ee18 AS deps
WORKDIR /app
# The C compiler for the Linux group launcher built in the next stage.
RUN apt-get update && apt-get install -y --no-install-recommends gcc libc6-dev \
    && rm -rf /var/lib/apt/lists/*
COPY package.json bun.lock ./
COPY packages/contracts/package.json packages/contracts/package.json
COPY packages/core/package.json packages/core/package.json
COPY packages/ui/package.json packages/ui/package.json
COPY apps/shell/package.json apps/shell/package.json
RUN bun install --frozen-lockfile

FROM deps AS build
COPY tsconfig.base.json ./
COPY packages/contracts packages/contracts
COPY packages/core packages/core
COPY packages/ui packages/ui
COPY apps/shell/src-tauri/tauri.conf.json apps/shell/src-tauri/tauri.conf.json
COPY apps/android-server/termux/minisign.ts apps/android-server/termux/minisign.ts
ARG BOITE_VERSION
RUN if [ -n "$BOITE_VERSION" ]; then bun -e 'const v=process.env.BOITE_VERSION; if (!/^\d+\.\d+\.\d+-nightly\.\d{8}\.[1-9]\d*$/.test(v)) throw Error("invalid nightly version"); const p="packages/core/package.json"; const j=await Bun.file(p).json(); j.version=v; await Bun.write(p,JSON.stringify(j));'; fi
# Set by server.yml for a published image only; empty leaves the core without
# an analytics relay (docs/internals/analytics.md).
ARG BOITE_RELEASE_TELEMETRY=
RUN bun run build:ui && bun run build:core
# The Linux group launcher (packages/core/native/launch.c), static, for the
# image's own architecture. The core looks for it beside the executable that
# runs it first (src/platform/linux-launcher.ts), so the runtime stage puts it
# beside bun. Only the build stages have a C compiler.
RUN bun packages/core/bin/build-launcher.ts --outfile=/app/boite-launch

FROM node:24-trixie-slim@sha256:54f84b4cf8432b21aaffd5d3ce8d41e12cea0d10d33c09d2f3c9879d49d6b446 AS agents
COPY docker/agents/package.json docker/agents/package-lock.json /opt/agents/
# npm installs both x64 OpenCode builds (185 MB each), and its postinstall picks
# one by the build host's CPU, which always has AVX2. Keep the baseline build,
# which runs on every x64 CPU, and drop both packages once it is in place.
RUN cd /opt/agents && npm ci --omit=dev && npm cache clean --force \
    && if [ -d node_modules/opencode-linux-x64-baseline ]; then \
         mv -f node_modules/opencode-linux-x64-baseline/bin/opencode node_modules/opencode-ai/bin/opencode.exe \
         && rm -rf node_modules/opencode-linux-x64 node_modules/opencode-linux-x64-baseline; \
       fi \
    && node_modules/.bin/opencode --version

FROM node:24-trixie-slim@sha256:54f84b4cf8432b21aaffd5d3ce8d41e12cea0d10d33c09d2f3c9879d49d6b446 AS os
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates git ripgrep tini bash \
    && rm -rf /var/lib/apt/lists/* \
    && mkdir -p /data /workspace /home/node/.local/bin \
    && chown -R node:node /data /workspace /home/node

# Builds every dependency stage and nothing else; CI exports its layers as the
# cache. Never the default target: `runtime` stays the last stage.
FROM os AS cache
COPY --from=deps /app/bun.lock /cache/bun.lock
COPY --from=agents /opt/agents/package-lock.json /cache/agents-lock.json

FROM os AS runtime
ARG BOITE_CHANNEL=stable
COPY --from=build /usr/local/bin/bun /usr/local/bin/bun
COPY --from=build --chmod=755 /app/boite-launch /usr/local/bin/boite-launch
COPY --from=agents /opt/agents /opt/agents
COPY --from=build /app/packages/core/dist /app/packages/core/dist
COPY --from=build /app/packages/ui/dist /app/packages/ui/dist
COPY packages/core/src/providers/shipped/echo-login.ts /app/packages/core/dist/shipped/echo-login.ts
COPY docker/boite-server /usr/local/bin/boite-server
COPY docker/boite /opt/boite-cli/boite
COPY docker/healthcheck.ts /app/healthcheck.ts
COPY LICENSE /app/LICENSE
RUN chmod +x /usr/local/bin/boite-server /opt/boite-cli/boite
# /opt/agents is root's and no npm prefix. `npm install -g`, which agent updates
# run (Boite's, `codex update`, `pi update self`), writes to the user's prefix in
# the home volume instead, and its bin comes first so the updated copy wins.
ENV NODE_ENV=production \
    BOITE_CHANNEL=${BOITE_CHANNEL} \
    BOITE_DATA_DIR=/data \
    BOITE_CLI_DIR=/opt/boite-cli \
    HOME=/home/node \
    NPM_CONFIG_PREFIX=/home/node/.local \
    PATH=/home/node/.local/bin:/opt/agents/node_modules/.bin:/usr/local/bin:/usr/bin:/bin
LABEL org.opencontainers.image.title="boite-server" \
      org.opencontainers.image.description="Self-hosted coding agent manager with a web UI" \
      org.opencontainers.image.source="https://github.com/mtsu-dev/boite" \
      org.opencontainers.image.licenses="MIT"
WORKDIR /workspace
USER node
EXPOSE 7337
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 \
    CMD ["bun", "/app/healthcheck.ts"]
ENTRYPOINT ["/usr/bin/tini", "-g", "--", "boite-server"]
CMD ["--host", "0.0.0.0", "--port", "7337"]
