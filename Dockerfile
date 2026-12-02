# syntax=docker/dockerfile:1
FROM node:22-bookworm-slim AS ui-build
WORKDIR /build/ui
COPY ui/package.json ui/package-lock.json ./
RUN npm ci
COPY ui/ ./
RUN npm run build

FROM rust:1.93-bookworm AS rust-build
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY src/ ./src/
RUN cargo build --locked --release

FROM node:22-bookworm-slim AS bridge-build
WORKDIR /build/bridge
COPY bridge/package.json bridge/package-lock.json ./
# Keep lifecycle scripts and optional packages enabled: the SDK ships its CLI
# in an architecture-specific optional dependency, not a global npm install.
RUN npm ci --omit=dev --include=optional \
    && node --input-type=module -e 'import {accessSync, constants} from "node:fs"; import {createRequire} from "node:module"; const require = createRequire(import.meta.url); accessSync(require.resolve(`@anthropic-ai/claude-agent-sdk-linux-${process.arch}/claude`), constants.X_OK);'
COPY bridge/src/ ./src/
COPY bridge/bridge.js ./bridge.js

FROM node:22-bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates git libstdc++6 \
    && rm -rf /var/lib/apt/lists/* \
    && mkdir -p /data/app /data/home /projects \
    && chown -R node:node /data /projects
COPY --from=rust-build /build/target/release/agent-desk /usr/local/bin/agent-desk
COPY --from=ui-build /build/ui/dist/ /opt/agent-desk/ui/
COPY --from=bridge-build /build/bridge/ /opt/agent-desk/bridge/
ENV NODE_ENV=production \
    HOME=/data/home \
    AGENT_DESK_DATA=/data/app \
    AGENT_DESK_CREDENTIAL_STORE=environment \
    AGENT_DESK_UI=/opt/agent-desk/ui \
    AGENT_DESK_BRIDGE=/opt/agent-desk/bridge/src/index.mjs \
    AGENT_DESK_BIND=0.0.0.0 \
    AGENT_DESK_PORT=4317
WORKDIR /projects
USER node
EXPOSE 4317
STOPSIGNAL SIGINT
ENTRYPOINT ["agent-desk"]
