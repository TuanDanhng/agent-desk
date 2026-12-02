# Agent Desk bridge

Node.js 22+ ESM, using official `@anthropic-ai/claude-agent-sdk` pinned to **0.3.334** (npm registry lookup). Install with `npm ci` inside this directory. Launch directly with `node bridge/src/index.mjs` from the project root, or `npm start` here (npm itself prints script banners; use direct Node invocation for protocol consumers).

Set `ANTHROPIC_API_KEY` in the bridge environment. API-key authentication only; model usage is billed to the API account. This bridge does not implement claude.ai subscription authentication. It refuses to start a query without the key and clears inherited `ANTHROPIC_AUTH_TOKEN` and `CLAUDE_CODE_OAUTH_TOKEN` from the SDK child environment. Never send secrets as protocol fields.

## JSONL protocol

UTF-8, exactly one JSON object per newline. Maximum input line: 1,048,576 bytes excluding newline (CR counts). Keep stdin open until the terminal event. One process accepts **one** `start`; it closes its SDK child and exits after the first SDK result. Spawn a new bridge for the next user turn, passing the previous `session_id` as `resume` and preferably the same `cwd`. SDK session history is stored on the local machine; this bridge provides no storage adapter.

Commands:

```json
{"type":"start","prompt":"Describe this directory","cwd":"/absolute/existing/directory","resume":"optional-session-id"}
{"type":"approve","request_id":"id-from-permission-event","allow":true}
{"type":"interrupt"}
```

Omit `resume` for a new session. `start` also accepts optional `model` (for example, `"model":"sonnet"`), forwarded unchanged to the official SDK's `options.model`. Omit `model` to preserve the SDK/CLI default; do not send `null` or an empty string. Explicit models must be nonempty strings of at most 128 UTF-8 bytes without control characters. This is per-run selection and does not write global configuration. Aliases such as `opus`, `sonnet`, and `haiku`, or a custom full model ID, are selection choices, not a guarantee of account/provider availability. The installed official CLI's `--help` documents `--model` aliases/full names but provides no guaranteed machine-readable model-list command. `allow` must be boolean; it approves only that request with its original input, never remembers a permission rule. Approval expires after 60 seconds and defaults to deny. Unknown, expired or duplicate approval IDs are silently ignored so a late UI click cannot stop a live query. Malformed commands, duplicate starts, oversized lines, and stdin EOF are terminal errors. Interrupt denies pending approvals, calls SDK `Query.interrupt()` in streaming-input mode, waits up to three seconds for a result, then aborts/closes. SIGINT/SIGTERM, disconnect, errors and normal completion also deny pending approvals and abort/close the SDK query.

Events (stdout contains only JSONL; SDK diagnostics go to stderr):

```json
{"type":"message","message":{"type":"assistant","message":{"content":[]}}}
{"type":"permission","request_id":"unique-id","tool":"Write","input":{"file_path":"...","content":"..."}}
{"type":"approval_resolved","request_id":"unique-id","allow":false,"reason":"timeout"}
{"type":"done"}
{"type":"error","message":"description"}
```

Every emitted permission request produces exactly one `approval_resolved` on settlement, before any terminal event: `allow` is the effective decision and `reason` is `user`, `timeout`, or `cancelled`. Remove or disable that approval card on this event; timeout and cancellation never approve. Delivery is best effort if stdout is disconnected.

`message` is the unmodified SDK object, not a normalized adapter. Partial output is enabled: SDK `stream_event` messages contain Anthropic events in `.event` (text deltas at `.event.delta.text` when delta type is `text_delta`); `assistant` messages contain complete content blocks in `.message.content`; `result` includes `.session_id`, `.subtype`, `.is_error`, and success `.result` when present. The raw `system` / `init` message's `model` is the actual model reported by the running SDK, rather than a claim that the requested alias was resolved in advance. Hosts can display it after bounded string validation. Avoid rendering both text deltas and complete assistant text twice. `done` means an SDK result was received, **not necessarily success**: inspect the preceding result. Bridge/protocol/transport failures use terminal `error` instead; use events rather than exit status to classify the outcome.

Permissions use the documented `canUseTool` callback in `default` mode, with filesystem setting sources disabled and no bypass/auto-approval options. **This is not an every-tool approval gate or sandbox**: SDK-native reads/read-only operations may run without a prompt, and managed policy can still apply. Requests that reach the callback wait for explicit approval; no unanswered request is allowed. The boolean-only protocol cannot answer `AskUserQuestion` or modify tool inputs; deny such requests and give any clarification in the next resumed turn. Run only against trusted workspaces with appropriate OS isolation.

## Offline checks

`npm run check` checks syntax. `npm test` runs mocked SDK lifecycle/protocol tests; no model is called. Actual authenticated inference, SDK child-process permission delivery, persisted-session resume and model streaming require integration testing with an API account and were deliberately not exercised here.

Implementation follows the official [TypeScript reference](https://code.claude.com/docs/en/agent-sdk/typescript.md), [permissions](https://code.claude.com/docs/en/agent-sdk/permissions.md), [user input](https://code.claude.com/docs/en/agent-sdk/user-input.md), [sessions](https://code.claude.com/docs/en/agent-sdk/sessions.md), and [streaming input](https://code.claude.com/docs/en/agent-sdk/streaming-input.md) documentation fetched before implementation.
