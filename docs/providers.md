# Codex and custom provider profiles

Agent Desk supports provider profiles through the installed Claude CLI or Codex. It does not install or log in to those CLIs for you.

## Local Codex

1. Install the official Codex CLI and authenticate using its documented CLI login outside Agent Desk.
2. Select **Local Codex CLI** in the composer.
3. Choose **Default**, a model from Codex’s reported catalog, or an exact custom model ID. The reasoning selector offers the levels reported for the selected catalog model.

Discovery checks `~/.local/bin/codex` and `PATH`. If needed, launch with `AGENT_DESK_CODEX_BIN=/absolute/path/to/codex agent-desk`. Executable detection is not proof of authentication or model access.

Local mode inherits Codex's own normal configuration/authentication. Agent Desk does not read/copy OAuth credentials, proxy private login APIs, or pool accounts. The CLI/provider determines access and billing. An existing subscription is not a blanket entitlement or policy authorization for every third-party integration; check your account and provider's applicable terms.

## Custom endpoint, API key, and model

1. Open Settings and add a provider profile with a runtime, descriptive name, documented base URL, API key or bearer token, and default model ID.
2. Save it, then select that profile in the composer.
3. Review its displayed destination and explicitly send a message. This sends prompts and relevant project/tool context to that destination.

- **Claude CLI:** use an Anthropic-compatible gateway endpoint and its own bearer token. The app supplies `ANTHROPIC_BASE_URL`, `ANTHROPIC_AUTH_TOKEN`, and `ANTHROPIC_MODEL` to the child process. Optional fields set `CLAUDE_CODE_SUBAGENT_MODEL` and `CLAUDE_CODE_MAX_CONTEXT_TOKENS`. The context override changes the CLI’s assumption, not the gateway’s actual limit. Gateway mode disables project customizations, tools and slash commands; the subagent model override is passed through but does not enable subagent tools. No `pi` runtime is available yet.
- **Codex:** use an OpenAI Responses-compatible endpoint. Chat Completions-only endpoints do not work. The separate Claude API / SDK engine still uses its existing API-key flow.

Create a new profile to change endpoint or runtime. This prevents a saved credential or resumed conversation from moving to a different destination when a profile is edited.

Use a base URL documented by your provider, not an invented URL or an individual completion request URL. Remote destinations require HTTPS. Plain HTTP is allowed only for loopback destinations; LAN/private remote HTTP is rejected. Embedded URL credentials, query strings, and fragments are rejected. Endpoint validation is syntactic, not a guarantee of service trust or connectivity.

Saving, editing, selecting, or checking CLI availability makes no automatic provider inference/test request. No model catalog is fetched for these profiles. **Default** uses the profile's default model; a custom per-run ID overrides it. Model IDs are exact user-supplied values, not a claimed list of available models.

## Credentials and metadata

Profile names, IDs, endpoints, and optional model IDs are stored in `${AGENT_DESK_DATA}/providers.json` (the normal data directory is `~/.local/share/agent-desk`). **API keys are not stored in that JSON.** Each profile's key is a separate Secret Service item with attributes `service=agent-desk-provider` and `account=<profile-id>`, distinct from the Claude SDK key.

On Ubuntu, install/unlock the normal desktop Secret Service keyring; the package includes `libsecret-tools` and GNOME Keyring dependencies. Saving fails closed if the keyring is unavailable: there is no plaintext credential fallback. Editing an existing profile with a blank key preserves its current key; replacing the key updates its keyring item. Deleting the profile removes its keyring item. Keys are not returned by the profile API. Custom provider runs receive the selected key only in their child-process environment, not command arguments or persistent Codex configuration; trusted local child processes can access their environment.

`AGENT_DESK_CREDENTIAL_STORE=environment` disables provider persistence, so the Docker environment-credential mode does not support these saved profiles. Local Codex authentication does not require an Agent Desk provider key.

Uninstalling the package preserves application data and keyring items. Delete profiles in Settings before uninstalling, or remove the matching items through your desktop's Passwords and Keys application. Deleting `providers.json` alone does not remove keyring credentials. Protect local data and do not include it in bug reports.

## Execution and permissions

Local Codex and Codex provider runs use the installed CLI's `workspace-write` sandbox with `approval_policy="never"`. Operations requiring approval are denied rather than auto-approved; Agent Desk has no Codex GUI approval round trip yet. The app does not enable unrestricted sandbox modes or unsafe permission-bypass flags. If your CLI/environment cannot support this execution contract, resolve it outside the app rather than weakening security controls.

Only app-managed sessions are resumed; arbitrary terminal sessions are not attached. The CLI sandbox is not a reason to trust an unknown project or provider. Provider configuration is process-only and does not rewrite your normal Codex configuration.

## Verification limits

Automated integration tests use deterministic fake CLI streams and synthetic credentials. Package checks exercise local APIs, Secret Service storage, and desktop lifecycle without sending prompts to a real provider. They do not establish live endpoint compatibility, model availability, real-user authentication, subscription entitlement, or paid execution success. Test those only deliberately with your own account and an explicit usage budget.
