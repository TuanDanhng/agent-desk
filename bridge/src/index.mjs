import { query } from '@anthropic-ai/claude-agent-sdk';
import { runBridge } from '../bridge.js';

// stdout belongs exclusively to the protocol. EPIPE means the parent disconnected.
process.stdout.on('error', () => {});
await runBridge({ query, input: process.stdin, output: process.stdout, diagnostics: process.stderr });
