# Application logs

Agent Desk writes structured JSON Lines under the workspace data directory:

```text
~/.local/share/agent-desk/logs/
```

`AGENT_DESK_DATA` overrides the parent directory. The Settings screen displays the active log directory. Docker uses `/data/app/logs` in its named volume.

## Recorded events

- Service startup and shutdown, with product version.
- Authenticated API request method, route, status, and duration.
- Session state transitions and event types, associated with a local session ID.
- Credential configuration changes, without their values.

Logs rotate daily and retain at most seven files. The data/log directories are restricted to the current OS user on Unix. Application logs intentionally exclude authorization headers, API keys, access-token URLs, message text, tool inputs, and tool output. Engine stderr is not copied into diagnostic logs because it can contain sensitive content.

Conversation content and tool output are stored separately in SQLite to support session history. That conversation database is **not encrypted**. Desktop API keys are saved separately through the OS Secret Service/keyring, with no app plaintext fallback. The keyring's at-rest protection and unlocking follow the operating system's configuration. Docker keys are supplied at runtime through environment or a protected secret file; they are not persisted in the app database. Version 0.1.0 plaintext key files are detected but not loaded; explicit successful migration removes the old file. Protect the data volume and do not share it as a diagnostic bundle.

## Troubleshooting

1. Open Settings and locate the log directory.
2. Inspect the newest JSONL file for request failures or session transitions.
3. Inspect the relevant session in the app for provider/tool error details.
4. Before sharing logs, review them: project/session IDs and timing can still be sensitive.

Logs are diagnostic records, not a tamper-proof security audit. Forced termination can lose buffered entries. Polling requests appear in logs and are bounded by daily retention, not a per-file size quota.
