import { randomUUID } from 'node:crypto';
import { isAbsolute } from 'node:path';
import { statSync } from 'node:fs';

export const MAX_LINE_BYTES = 1024 * 1024;

// query is injected only so tests cannot accidentally start a billed SDK run.
export function runBridge({ query, input, output, diagnostics, env = process.env,
  signals = process, permissionTimeoutMs = 60_000, interruptTimeoutMs = 3_000 }) {
  let started = false;
  let terminal = false;
  let stopping = false;
  let conversation;
  let buffer = Buffer.alloc(0);
  let interruptTimer;
  let releasePrompt;
  const promptFinished = new Promise(resolve => { releasePrompt = resolve; });
  const controller = new AbortController();
  const pending = new Map();
  let writes = Promise.resolve();
  let resolveFinished;
  const finished = new Promise(resolve => { resolveFinished = resolve; });

  function emit(event) {
    writes = writes.then(() => new Promise((resolve, reject) => {
      output.write(JSON.stringify(event) + '\n', error => error ? reject(error) : resolve());
    }));
    // A disconnected parent cannot receive an error event. Stop without retrying stdout.
    void writes.catch(() => finish(null));
    return writes;
  }

  function denyPending() {
    for (const settle of [...pending.values()]) settle(false, 'cancelled');
  }

  function cleanup() {
    stopping = true;
    clearTimeout(interruptTimer);
    denyPending();
    releasePrompt();
    controller.abort();
    try { conversation?.close(); } catch (error) { diagnostics.write(`${error}\n`); }
    input.off('data', onData);
    input.off('end', onEnd);
    input.off('error', onInputError);
    input.pause();
    input.destroy();
    signals.off('SIGINT', onSignal);
    signals.off('SIGTERM', onSignal);
  }

  function finish(event) {
    if (terminal) return;
    terminal = true;
    cleanup();
    const flushed = event ? emit(event) : writes;
    void flushed.catch(() => {}).finally(resolveFinished);
  }

  function fail(message) { finish({ type: 'error', message }); }

  function canUseTool(tool, toolInput, { signal }) {
    if (stopping || signal.aborted) return Promise.resolve({ behavior: 'deny', message: 'Bridge stopped' });
    return new Promise(resolve => {
      const request_id = randomUUID();
      const abort = () => settle(false, 'cancelled');
      const timer = setTimeout(() => settle(false, 'timeout'), permissionTimeoutMs);
      function settle(allow, reason = 'user') {
        if (!pending.delete(request_id)) return;
        clearTimeout(timer);
        signal.removeEventListener('abort', abort);
        const approved = allow === true && !stopping && !signal.aborted;
        void emit({ type: 'approval_resolved', request_id, allow: approved,
          reason: stopping || signal.aborted ? 'cancelled' : reason });
        resolve(approved
          ? { behavior: 'allow', updatedInput: toolInput }
          : { behavior: 'deny', message: 'Permission denied or cancelled' });
      }
      pending.set(request_id, settle);
      signal.addEventListener('abort', abort, { once: true });
      void emit({ type: 'permission', request_id, tool, input: toolInput });
    });
  }

  async function run(command) {
    try {
      async function* prompt() {
        yield { type: 'user', message: { role: 'user', content: command.prompt }, parent_tool_use_id: null };
        // Keep streaming input alive for permissions/interrupt until the result or stop.
        await promptFinished;
      }
      conversation = query({
        prompt: prompt(),
        options: {
          cwd: command.cwd,
          ...(command.resume === undefined ? {} : { resume: command.resume }),
          ...(command.model === undefined ? {} : { model: command.model }),
          ...(command.effort === undefined ? {} : { effort: command.effort }),
          abortController: controller,
          permissionMode: 'default',
          settingSources: [],
          canUseTool,
          includePartialMessages: true,
          env: { ...env, ANTHROPIC_AUTH_TOKEN: undefined, CLAUDE_CODE_OAUTH_TOKEN: undefined },
          stderr: data => diagnostics.write(data),
        },
      });
      for await (const message of conversation) {
        if (terminal) break;
        await emit({ type: 'message', message });
        if (message.type === 'result') {
          // The SDK result carries success/error details; done means the turn ended.
          finish({ type: 'done' });
          return;
        }
      }
      if (!terminal) fail('SDK stream ended without a result');
    } catch (error) {
      if (!terminal) fail(error instanceof Error ? error.message : String(error));
    }
  }

  function handle(line) {
    let command;
    try { command = JSON.parse(line); } catch { return fail('Invalid JSON'); }
    if (!command || typeof command !== 'object' || Array.isArray(command)) return fail('Expected command object');
    if (command.type === 'start') {
      if (started) return fail('Only one start is allowed per process');
      if (typeof command.prompt !== 'string' || !command.prompt.trim()
        || typeof command.cwd !== 'string' || !isAbsolute(command.cwd)
        || (command.resume !== undefined && (typeof command.resume !== 'string' || !command.resume.trim()))) {
        return fail('start requires a nonempty prompt, absolute cwd, and optional nonempty resume');
      }
      if (command.effort !== undefined && !['low', 'medium', 'high', 'xhigh', 'max'].includes(command.effort)) {
        return fail('Unsupported effort');
      }
      if (command.model !== undefined && (typeof command.model !== 'string'
        || !command.model.trim() || Buffer.byteLength(command.model, 'utf8') > 128
        || /\p{Cc}/u.test(command.model))) {
        return fail('model must be a nonempty string of at most 128 bytes without control characters');
      }
      try { if (!statSync(command.cwd).isDirectory()) return fail('cwd must be a directory'); }
      catch { return fail('cwd must be an existing directory'); }
      if (!env.ANTHROPIC_API_KEY?.trim()) return fail('ANTHROPIC_API_KEY is required');
      started = true;
      void run(command);
    } else if (command.type === 'approve') {
      if (typeof command.request_id !== 'string' || typeof command.allow !== 'boolean') return fail('approve requires request_id and boolean allow');
      const settle = pending.get(command.request_id);
      // A late UI click or duplicate delivery must not stop a live turn.
      if (!settle) return;
      settle(command.allow);
    } else if (command.type === 'interrupt') {
      if (!started) return fail('No active turn to interrupt');
      if (stopping) return;
      stopping = true;
      denyPending();
      // Documented graceful interrupt for streaming input, then bounded abort/close fallback.
      interruptTimer = setTimeout(() => fail('Turn interrupted before an SDK result'), interruptTimeoutMs);
      void conversation.interrupt().catch(error => fail(`Interrupt failed: ${error.message}`));
    } else fail('Unknown command type');
  }

  function onData(chunk) {
    // Scan before concatenating so even a huge unterminated line is bounded.
    const bytes = Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk);
    let start = 0;
    for (let i = 0; i <= bytes.length; i++) {
      if (i !== bytes.length && bytes[i] !== 10) continue;
      const part = bytes.subarray(start, i);
      if (buffer.length + part.length > MAX_LINE_BYTES) return fail('Input line exceeds 1048576 bytes');
      buffer = Buffer.concat([buffer, part]);
      if (i < bytes.length) {
        const line = buffer.toString('utf8');
        buffer = Buffer.alloc(0);
        if (!line.trim()) return fail('Empty input line');
        handle(line);
        if (terminal) return;
      }
      start = i + 1;
    }
  }
  function onEnd() { fail(buffer.length ? 'Unterminated JSONL input line' : 'stdin closed'); }
  function onInputError(error) { fail(`stdin error: ${error.message}`); }
  function onSignal() { fail('Bridge stopped by signal'); }
  input.on('data', onData);
  input.on('end', onEnd);
  input.on('error', onInputError);
  signals.on('SIGINT', onSignal);
  signals.on('SIGTERM', onSignal);
  return finished;
}
