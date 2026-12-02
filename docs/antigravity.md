# Antigravity CLI

Agent Desk 0.3.0 can launch an installed, unchanged official Antigravity `agy` harness through its ACP external interface. It manages only sessions it creates; it does not attach to an arbitrary terminal or replace the harness's authentication, tools, or account controls.

## Setup and models

1. Install the official Antigravity CLI and complete its normal sign-in outside Agent Desk. The Ubuntu package does not install or authenticate `agy` for you.
2. Confirm `agy --version` and `agy models` work in your own terminal. Agent Desk checks `~/.local/bin/agy` and `PATH`; an absolute executable override is available with `AGENT_DESK_AGY_BIN=/absolute/path/to/agy agent-desk`.
3. Select the Antigravity engine in the task composer, then choose a model returned by the installed `agy models` command, or leave the engine default selected.

Model IDs and access depend on the installed CLI and signed-in account; no universal model list or availability guarantee is provided. Discovery does not send a model prompt and does not prove a later request will succeed. The local CLI inherits its normal environment and authentication. Do not enter an API key into Agent Desk for this engine. Claude API / SDK credentials in Settings belong only to that optional engine.

Agent Desk starts `agy acp` in the selected project directory and uses the official ACP session and prompt protocol. ACP permission requests are shown as allow/deny cards. These controls do not create an OS sandbox. Local Claude CLI permissions remain different: noninteractive unresolved prompts are denied, not converted to ACP permission requests or bypassed. Switching engines does not attach to another engine's terminal or session.

## Terms and security boundary

[Antigravity Terms §6](https://antigravity.google/terms) permits use of an unchanged harness through an external interface such as ACP/headless. This is a limited integration basis, not a claim that every use, account, model, or workflow is approved under all Google policies. Applicable account, service, acceptable-use, and model terms still apply; users must verify their own eligibility and obligations.

Agent Desk does not extract or copy credentials, proxy private authentication endpoints, patch the harness, bypass access controls, turn the harness into a bare-model gateway for an external agent loop, or distribute, pool, or resell personal accounts/quotas. The installed official CLI remains responsible for authentication, model access, usage limits, and billing. Keep its login data outside the repository and do not mount host login directories into a container.

## Verification limits

Offline fake-CLI tests can verify ACP messages, model selection, session lifecycle, and permission routing without a paid model request. They do not verify a real account login, subscription entitlement, or live model execution. Ubuntu package installation, window lifecycle, and disposable-keyring checks are separate from model authentication and do not require billed model calls.
