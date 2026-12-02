import test from 'node:test';
import assert from 'node:assert/strict';
import { PassThrough, Writable } from 'node:stream';
import { EventEmitter } from 'node:events';
import { spawn } from 'node:child_process';
import { runBridge, MAX_LINE_BYTES } from './bridge.js';

function harness(scenario, extra = {}) {
  const input = new PassThrough();
  const events = [];
  let options;
  let closed = false;
  let interrupted = false;
  let notify;
  const changed = () => { notify?.(); notify = undefined; };
  const output = new Writable({ write(chunk, encoding, callback) {
    events.push(JSON.parse(chunk.toString())); changed(); callback();
  } });
  const query = args => {
    options = args.options;
    const iterator = scenario(args);
    iterator.close = () => { closed = true; };
    iterator.interrupt = async () => { interrupted = true; extra.onInterrupt?.(); };
    return iterator;
  };
  const finished = runBridge({ query, input, output, diagnostics: new PassThrough(),
    signals: new EventEmitter(), env: { ANTHROPIC_API_KEY: 'test-not-real' }, ...extra });
  return {
    input, events, finished,
    send: command => input.write(JSON.stringify(command) + '\n'),
    async wait(type) {
      while (!events.some(event => event.type === type)) await new Promise(resolve => { notify = resolve; });
      return events.find(event => event.type === type);
    },
    get options() { return options; }, get closed() { return closed; }, get interrupted() { return interrupted; },
  };
}
test('real SDK imports and CLI exits with stdin still open (no inference)', { timeout: 5000 }, async () => {
  const child = spawn(process.execPath, [new URL('./src/index.mjs', import.meta.url).pathname],
    { env: { ...process.env, ANTHROPIC_API_KEY: '' } });
  let stdout = '';
  let stderr = '';
  child.stdout.on('data', chunk => { stdout += chunk; });
  child.stderr.on('data', chunk => { stderr += chunk; });
  const timer = setTimeout(() => child.kill('SIGKILL'), 4000);
  try {
    child.stdin.write(JSON.stringify({ type: 'start', prompt: 'not sent', cwd: process.cwd() }) + '\n');
    const code = await new Promise((resolve, reject) => { child.on('close', resolve); child.on('error', reject); });
    assert.equal(code, 0);
    assert.deepEqual(JSON.parse(stdout), { type: 'error', message: 'ANTHROPIC_API_KEY is required' });
    assert.equal(stderr, '');
  } finally { clearTimeout(timer); child.kill(); }
});

const start = { type: 'start', prompt: 'test', cwd: process.cwd() };
const result = { type: 'result', subtype: 'success', session_id: 'session-test' };

for (const model of [undefined, 'opus', 'sonnet', 'haiku', 'custom-model-id', 'x'.repeat(128)]) test(`model option ${model ?? 'default'}`, async () => {
  const init = { type: 'system', subtype: 'init', model: 'resolved-actual-model' };
  const h = harness(async function* () { yield init; yield result; });
  h.send({ ...start, ...(model === undefined ? {} : { model }) });
  await h.finished;
  if (model === undefined) assert.equal(Object.hasOwn(h.options, 'model'), false);
  else assert.equal(h.options.model, model);
  assert.deepEqual(h.events[0], { type: 'message', message: init });
});

for (const model of [null, false, 42, [], {}, '', '  ', 'bad\nmodel', 'bad\u001bmodel', 'bad\u0085model', 'x'.repeat(129), 'é'.repeat(65)]) test(`reject invalid model ${JSON.stringify(model)}`, async () => {
  let queried = false;
  const h = harness(async function* () { queried = true; });
  h.send({ ...start, model });
  await h.finished;
  assert.equal(queried, false);
  assert.match(h.events.at(-1).message, /^model must be/);
});

for (const allow of [true, false]) test(`permission waits and resolves allow=${allow}`, async () => {
  let decision;
  const h = harness(async function* ({ options, prompt }) {
    const user = await prompt[Symbol.asyncIterator]().next();
    assert.equal(user.value.message.content, 'test');
    decision = await options.canUseTool('Write', { file_path: '/tmp/not-written' }, { signal: new AbortController().signal });
    yield result;
  });
  h.send({ ...start, resume: 'previous' });
  const permission = await h.wait('permission');
  assert.equal(decision, undefined);
  h.send({ type: 'approve', request_id: permission.request_id, allow });
  await h.finished;
  assert.equal(decision.behavior, allow ? 'allow' : 'deny');
  assert.deepEqual(h.events.find(event => event.type === 'approval_resolved'),
    { type: 'approval_resolved', request_id: permission.request_id, allow, reason: 'user' });
  assert.equal(h.options.resume, 'previous');
  assert.equal(h.options.permissionMode, 'default');
  assert.deepEqual(h.options.settingSources, []);
  assert.equal(h.options.includePartialMessages, true);
  assert.deepEqual(h.events.at(-2), { type: 'message', message: result });
  assert.deepEqual(h.events.at(-1), { type: 'done' });
  assert.equal(h.closed, true);
});

test('permission timeout denies', async () => {
  let decision;
  const h = harness(async function* ({ options }) {
    decision = await options.canUseTool('Bash', {}, { signal: new AbortController().signal });
    yield result;
  }, { permissionTimeoutMs: 5 });
  h.send(start);
  await h.finished;
  assert.equal(decision.behavior, 'deny');
  assert.equal(h.events.filter(event => event.type === 'approval_resolved').length, 1);
  assert.equal(h.events.find(event => event.type === 'approval_resolved').allow, false);
});

test('unknown, duplicate and expired approvals do not terminate a live turn', async () => {
  let release;
  const keepRunning = new Promise(resolve => { release = resolve; });
  const h = harness(async function* ({ options }) {
    await options.canUseTool('Write', {}, { signal: new AbortController().signal });
    await keepRunning;
    yield result;
  }, { permissionTimeoutMs: 5 });
  h.send(start);
  const permission = await h.wait('permission');
  const resolved = await h.wait('approval_resolved');
  assert.equal(resolved.reason, 'timeout');
  h.send({ type: 'approve', request_id: 'unknown', allow: true });
  h.send({ type: 'approve', request_id: permission.request_id, allow: true });
  h.send({ type: 'approve', request_id: permission.request_id, allow: false });
  assert.equal(h.closed, false);
  assert.equal(h.options.abortController.signal.aborted, false);
  release();
  await h.finished;
  assert.equal(h.events.filter(event => event.type === 'approval_resolved').length, 1);
  assert.equal(h.events.some(event => event.type === 'error'), false);
  assert.equal(h.events.at(-1).type, 'done');
});

test('duplicate user approval does not settle twice or stop the query', async () => {
  const h = harness(async function* ({ options }) {
    await options.canUseTool('Write', {}, { signal: new AbortController().signal });
    yield result;
  });
  h.send(start);
  const permission = await h.wait('permission');
  h.send({ type: 'approve', request_id: permission.request_id, allow: true });
  h.send({ type: 'approve', request_id: permission.request_id, allow: true });
  await h.finished;
  assert.equal(h.events.filter(event => event.type === 'approval_resolved').length, 1);
  assert.equal(h.events.some(event => event.type === 'error'), false);
});

test('SDK permission cancellation denies', async () => {
  let decision;
  const signal = new AbortController();
  const h = harness(async function* ({ options }) {
    const pending = options.canUseTool('Write', {}, { signal: signal.signal });
    signal.abort();
    decision = await pending;
    yield result;
  });
  h.send(start); await h.finished;
  assert.equal(decision.behavior, 'deny');
  assert.equal(h.events.filter(event => event.type === 'approval_resolved').length, 1);
  assert.equal(h.events.find(event => event.type === 'approval_resolved').allow, false);
});

for (const stop of ['eof', 'interrupt', 'duplicate', 'malformed']) test(`${stop} denies unresolved permission and closes`, async () => {
  let decision;
  const h = harness(async function* ({ options }) {
    decision = await options.canUseTool('Write', {}, { signal: new AbortController().signal });
    if (stop === 'interrupt') yield { ...result, subtype: 'error_during_execution' };
    else yield result;
  });
  h.send(start); await h.wait('permission');
  if (stop === 'eof') h.input.end();
  if (stop === 'interrupt') h.send({ type: 'interrupt' });
  if (stop === 'duplicate') h.send(start);
  if (stop === 'malformed') h.input.write('{broken}\n');
  await h.finished;
  assert.equal(decision.behavior, 'deny');
  assert.equal(h.events.filter(event => event.type === 'approval_resolved').length, 1);
  assert.equal(h.events.find(event => event.type === 'approval_resolved').allow, false);
  assert.equal(h.options.abortController.signal.aborted, true);
  assert.equal(h.closed, true);
  assert.equal(h.events.at(-1).type, stop === 'interrupt' ? 'done' : 'error');
  if (stop === 'interrupt') assert.equal(h.interrupted, true);
});

test('interrupt falls back to abort/close without result', async () => {
  const h = harness(async function* () { await new Promise(() => {}); }, { interruptTimeoutMs: 5 });
  h.send(start); h.send({ type: 'interrupt' }); await h.finished;
  assert.equal(h.interrupted, true);
  assert.equal(h.closed, true);
  assert.equal(h.events.at(-1).type, 'error');
});

test('SDK failure is structured', async () => {
  const h = harness(async function* () { throw new Error('mock failure'); });
  h.send(start); await h.finished;
  assert.deepEqual(h.events, [{ type: 'error', message: 'mock failure' }]);
});

for (const value of ['invalid', 'oversized', 'missing-key', 'bad-approval']) test(`reject ${value} without querying`, async () => {
  let queried = false;
  const h = harness(async function* () { queried = true; }, value === 'missing-key' ? { env: {} } : {});
  if (value === 'invalid') h.input.write('null\n');
  if (value === 'oversized') h.input.write('x'.repeat(MAX_LINE_BYTES + 1));
  if (value === 'missing-key') h.send(start);
  if (value === 'bad-approval') h.send({ type: 'approve', request_id: 'unknown', allow: 'true' });
  await h.finished;
  assert.equal(queried, false);
  assert.equal(h.events.at(-1).type, 'error');
});

test('byte chunks and multiple lines are parsed', async () => {
  const h = harness(async function* ({ options }) {
    await options.canUseTool('Write', {}, { signal: new AbortController().signal });
  });
  const text = JSON.stringify({ ...start, prompt: 'unicode é' }) + '\n';
  for (const byte of Buffer.from(text)) h.input.write(Buffer.from([byte]));
  await h.wait('permission');
  h.input.write('  \n{}\n'); await h.finished;
  assert.equal(h.events.at(-1).type, 'error');
});
