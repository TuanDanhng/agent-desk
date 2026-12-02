# Docker browser distribution

Ubuntu is the primary Docker host. Install Docker Engine and the Docker Compose plugin using the [official Ubuntu instructions](https://docs.docker.com/engine/install/ubuntu/), and make sure `docker info` and `docker compose version` work. Docker access itself grants powerful host privileges; use an account you trust.

You do **not** need Rust, Node.js, or npm on the host. The multi-stage Dockerfile builds the UI and a Rust release binary, installs the bridge's locked production dependencies (including the official SDK's platform-specific CLI), and packages Node.js 22 in the runtime image. Internet access is needed for the initial build. Linux amd64 and arm64 are the intended image architectures; each must be built/tested on its target architecture.

## Local CLI versus container engine

For the **installed host Claude CLI** workflow in Agent Desk 0.2.0, use the Ubuntu desktop package. A container does not automatically connect to the host CLI, login, session files, or keyring. Do not mount host credential directories, the keyring, or DBus socket to simulate this. The 0.1.1 prebuilt Docker image remains an API/environment-credential distribution; the commands below refer to that version explicitly.

## Load a prebuilt image

For a release that provides `agent-desk_0.1.1_linux_amd64.docker.tar.gz`, download that archive and its accompanying SHA-256 checksum file from the release. This archive is for Linux amd64; do not assume it supports arm64. Verify the checksum, then load the image:

```bash
sha256sum --check agent-desk_0.1.1_linux_amd64.docker.tar.gz.sha256
gzip -dc agent-desk_0.1.1_linux_amd64.docker.tar.gz | docker load
mkdir -p projects
docker run -d --name agent-desk --init \
  --cap-drop ALL --security-opt no-new-privileges:true \
  --stop-timeout 15 \
  -p 127.0.0.1:4317:4317 \
  --mount type=volume,source=agent-desk-data,target=/data \
  --mount type=bind,source="$(pwd)/projects",target=/projects \
  agent-desk:0.1.1
docker logs agent-desk
```

Open the complete token URL printed in the logs. Configure the live engine through a runtime environment variable or a mounted secret file as described below; Docker mode does not persist API keys through the UI. No source checkout or build tools are needed for this path. For an environment-based key, export it first and add `--env ANTHROPIC_API_KEY` to `docker run`; never put its value into an image or command example. Container recreation is needed to import changed host environment values. Use `docker stop agent-desk` to stop; `docker start agent-desk` restarts it with the same mounts and original environment. To change the image or environment, stop and remove that container and run it again with the same named volume and project bind. Removing a container does not delete this named volume. Stop the prebuilt container before starting Compose on the same port. Compose uses a separately prefixed volume by default; switching launch methods does not automatically migrate data.

## Build from source with Compose

Run these commands from the repository root:

```bash
mkdir -p projects
# Put or clone a trusted repository into projects/my-project.
docker compose up --build -d
docker compose logs agent-desk
```

Open the complete `AGENT_DESK_URL=http://127.0.0.1:4317/#token=...` line printed by the server. The fragment is the per-launch access token; keep both the URL and container logs private. A restart generates a new token, so reopen the newly printed URL. Do not open `0.0.0.0` in the browser.

In the app, add `/projects/my-project`, not the host's absolute path. Create a task, keep **Demo · no AI** selected, send a message, and allow or deny the simulated request. Demo mode does not require credentials or make model calls.

Compose binds the published port to **host loopback only** (`127.0.0.1:4317:4317`). The server explicitly binds `0.0.0.0` **inside the container** so Docker port forwarding can reach it, but advertises the loopback browser URL. Do not change the published address to `0.0.0.0`, use host networking, or expose this alpha as a remote/multi-user service.

## Enable the Claude engine

The image sets `AGENT_DESK_CREDENTIAL_STORE=environment`. It never writes an API key to the app data volume. UI saving/removal is disabled because a headless container has no desktop Secret Service.

Export `ANTHROPIC_API_KEY` in the host shell using your normal secret-management workflow, then recreate the service:

```bash
# ANTHROPIC_API_KEY must already be exported; do not put its value in this file.
: "${ANTHROPIC_API_KEY:?Export ANTHROPIC_API_KEY first}"
docker compose up -d --force-recreate
docker compose logs agent-desk
```

For file-based secrets, mount a regular non-symlink file readable only by the container user (mode `0400` or `0600`) at `/run/secrets/anthropic_api_key` and set `ANTHROPIC_API_KEY_FILE=/run/secrets/anthropic_api_key`. A default world-readable Compose secret may not satisfy this policy; prepare its ownership and permissions for UID 1000 explicitly. Do not mount your desktop keyring or DBus socket into the container.

Select **Claude** in the composer. Provider usage is billed to your API account. Credentials are supplied at runtime, never as build arguments or image layers. Docker administrators and permitted processes may read runtime credentials; a secret mount is not end-to-end encryption. Subscription login reuse is not supported.

For environment-based configuration, after setting, changing, or unsetting the key, use `docker compose up -d --force-recreate`; `docker compose restart` alone does **not** import a changed host environment. Reopen the new token URL. To return to demo-only mode, remove the runtime key/secret configuration and recreate the service. Legacy `api-key` files from 0.1.0 are detected but are no longer loaded. Remove a legacy file manually only after securing its key elsewhere; newer Docker versions do not migrate it into another plaintext file.

## Workspace and persistence

- `./projects` is a read/write bind mount at `/projects`. Create it before starting; Compose deliberately refuses to silently create a root-owned directory. Only mount projects you trust and are willing to let an agent modify. Back up important work and inspect Git diffs.
- The process runs as the image's nonroot `node` user, UID/GID **1000:1000**. On Ubuntu, the mounted repositories must be readable and writable by that identity. Check `id` and `ls -ld projects projects/my-project` if writes fail. If ownership differs, prepare a dedicated copy with appropriate ownership/permissions; do not solve this with privileged mode or a root service. Git also rejects repositories owned by another UID. The image does not globally disable Git's ownership checks.
- The named `agent-desk-data` volume is mounted at `/data`. `/data/app` stores SQLite state and `/data/home` is the persistent home for SDK session history and user configuration. This keeps both app and SDK resume data across container recreation. Compose prefixes the actual volume name with its project name.
- `docker compose down` preserves the named volume and the host project files. **`docker compose down -v` deletes app state and SDK history**, but not the bind-mounted projects. Back up the volume with the service stopped for a consistent SQLite copy; protect backups because prompts, tool output, and session history are plaintext.

Tools run **inside the container**, in the selected `/projects/...` workspace. Host paths outside the mounts are not available. The image includes Git, a shell, Node.js 22/npm, and the SDK CLI, but not Rust, Python, Docker, or every project-specific toolchain. Build a derivative image if your repository needs more tools. Container-local dependencies and writes outside `/data` and `/projects` disappear on recreation.

This is not an arbitrary host-command runner. The distribution does not mount the Docker socket, host home, SSH credentials, or host root, and uses neither privileged mode nor host networking. Tools can still alter the mounted workspaces, read container-accessible files and environment (including the API key), and make outbound network requests. UI approvals and the SDK permission callback are not a complete OS sandbox or an every-tool confirmation gate. Use trusted projects and keep the default mount boundary.

## Operations and troubleshooting

```bash
docker compose ps
docker compose logs --tail=100 agent-desk
docker compose stop
docker compose up -d
# Rebuild after updating application sources:
docker compose up --build -d
```

Compose's init process reaps orphaned children; shutdown sends SIGINT to let the backend interrupt active runs, with a 15-second grace period. Interrupted work is not automatically replayed. Check unexpected tool descendants and the project diff before retrying.

The installed resource paths are explicit: `AGENT_DESK_UI=/opt/agent-desk/ui`, `AGENT_DESK_BRIDGE=/opt/agent-desk/bridge/src/index.mjs`, `AGENT_DESK_DATA=/data/app`, and `HOME=/data/home`. The Dockerfile opts into `AGENT_DESK_BIND=0.0.0.0` and fixes `AGENT_DESK_PORT=4317`; ordinary non-container launches remain loopback-only by default. If you change an internal port, update both the published port and the URL you open.

The SDK installs an architecture-specific optional executable. Do not replace the bridge installation with `npm ci --omit=optional` or copy host `node_modules` into the image. The build checks that the target CLI is present and executable; lifecycle scripts remain enabled. No separate global CLI installation is required.

Docker packaging does not establish authenticated live-engine correctness. Offline checks and demo smoke tests do not verify paid inference, real permission callbacks, or persisted live-session resume; those require a separately authorized API integration run. The Tauri desktop shell is not included.
