// @ts-nocheck
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import ts from 'typescript';
import { markdownBlocks, messages, draftWriter, isSendShortcut, canManageCredentials, canMigrateCredentials, engineReady, needsCliSetup, sendPayload, validModel, modelForEngine } from './logic.mjs';

test('local CLI readiness is independent of optional API credentials', () => {
  assert.equal(engineReady('cli', null, { engine_available: true }), false);
  assert.equal(needsCliSetup(null), true);
  for (const installed of [false, true]) {
    for (const authenticated of [false, true, null]) {
      const cli = { installed, authenticated, path: installed ? '/usr/bin/claude' : null, version: null, auth_error: null };
      const ready = installed && authenticated !== false;
      assert.equal(engineReady('cli', cli, { engine_available: false }), ready);
      assert.equal(needsCliSetup(cli), !ready);
      assert.equal(engineReady('claude', cli, { engine_available: false }), false);
      assert.equal(engineReady('claude', cli, { engine_available: true }), true);
      assert.equal(engineReady('demo', cli, null), true);
    }
  }
});

test('AGY readiness only requires installed CLI; terminal auth remains unknown', () => {
  assert.equal(engineReady('agy', null, { engine_available: true }), false);
  assert.equal(engineReady('agy', null, null, { installed: false, authenticated: null }), false);
  assert.equal(engineReady('agy', null, null, { installed: true, authenticated: null }), true);
});

test('model payload preserves custom opaque IDs and omits engine default', () => {
  for (const engine of ['cli', 'claude', 'agy']) {
    assert.deepEqual(sendPayload('hello', engine, ''), { prompt: 'hello', engine });
    assert.deepEqual(sendPayload('hello', engine, 'custom/id:v2'), { prompt: 'hello', engine, model: 'custom/id:v2' });
    for (const invalid of [' leading', 'trailing ', 'has space', 'a\nb', 'a\u0000b', 'a\u007fb', 'x'.repeat(129)]) {
      assert.equal(validModel(invalid), false);
      assert.throws(() => sendPayload('hello', engine, invalid));
    }
  }
  assert.equal(validModel('x'.repeat(128)), true);
  assert.deepEqual(sendPayload('hello', 'demo', 'ignored'), { prompt: 'hello', engine: 'demo' });
});

test('saved session model and unsent per-engine choices never leak across engines or sessions', () => {
  const session = { engine_mode: 'agy', model: 'live-agy-model' };
  const drafts = { cli: 'sonnet', agy: 'custom-agy' };
  assert.equal(modelForEngine(session, {}, 'agy'), 'live-agy-model');
  assert.equal(modelForEngine(session, {}, 'cli'), '');
  assert.equal(modelForEngine(session, drafts, 'agy'), 'custom-agy');
  assert.equal(modelForEngine(session, drafts, 'cli'), 'sonnet');
  assert.equal(modelForEngine(session, drafts, 'claude'), '');
  assert.equal(modelForEngine({ engine_mode: 'cli', model: 'opus' }, {}, 'cli'), 'opus');
  assert.equal(modelForEngine(session, { agy: '' }, 'agy'), '');
  assert.equal(modelForEngine({}, {}, 'cli'), '');
});

test('credential controls require an available desktop keyring; migration also requires a legacy file', () => {
  assert.equal(canManageCredentials(null), false);
  assert.equal(canMigrateCredentials(null), false);
  for (const credential_store of ['keyring', 'environment']) {
    for (const keyring_available of [false, true]) {
      for (const legacy_key_file of [false, true]) {
        const settings = { credential_store, keyring_available, legacy_key_file };
        const editable = credential_store === 'keyring' && keyring_available;
        assert.equal(canManageCredentials(settings), editable);
        assert.equal(canMigrateCredentials(settings), editable && legacy_key_file);
      }
    }
  }
});

test('settings API sends explicit migration only and never exposes credential error bodies', async () => {
  const source = readFileSync(new URL('./api.ts', import.meta.url), 'utf8');
  const logicUrl = new URL('./logic.mjs', import.meta.url).href;
  const js = ts.transpile(source.replace('import.meta.env.VITE_API_BASE', 'undefined').replace("'./logic.mjs'", JSON.stringify(logicUrl)), { module: ts.ModuleKind.ESNext, target: ts.ScriptTarget.ES2022 });
  const original = Object.fromEntries(['window', 'location', 'sessionStorage', 'fetch'].map((name) => [name, Object.getOwnPropertyDescriptor(globalThis, name)]));
  const calls = [];
  let fail = false;
  try {
    globalThis.window = {};
    globalThis.location = { origin: 'http://localhost', hash: '' };
    globalThis.sessionStorage = { getItem: () => null, setItem: () => assert.fail('must not store API keys') };
    globalThis.fetch = async (url, options) => {
      calls.push({ url, ...options });
      if (url.endsWith('/cli/status')) return Response.json({ installed: true, path: '/usr/bin/claude', version: 'test-version', authenticated: null, auth_error: 'Status unsupported' });
      return new Response(fail ? 'secret-must-not-be-shown' : null, { status: fail ? 500 : 204 });
    };
    const { api } = await import('data:text/javascript;base64,' + Buffer.from(js).toString('base64'));
    await api.settings();
    assert.equal(calls.length, 1);
    assert.equal(calls[0].method, 'GET');
    await api.migrateSettings();
    assert.equal(calls[1].url, 'http://localhost/api/settings/migrate');
    assert.equal(calls[1].method, 'POST');
    assert.equal(calls[1].body, '{}');
    await api.saveSettings('test-key');
    assert.equal(calls[2].method, 'PUT');
    assert.deepEqual(JSON.parse(calls[2].body), { api_key: 'test-key' });
    await api.saveSettings('');
    assert.deepEqual(JSON.parse(calls[3].body), { api_key: '' });
    assert.deepEqual(await api.cliStatus(), { installed: true, path: '/usr/bin/claude', version: 'test-version', authenticated: null, auth_error: 'Status unsupported' });
    assert.equal(calls[4].url, 'http://localhost/api/cli/status');
    assert.equal(calls[4].method, 'GET');
    for (const engine of ['cli', 'claude', 'agy', 'demo']) {
      await api.send('session/1', 'hello', engine);
      const call = calls.at(-1);
      assert.equal(call.url, 'http://localhost/api/sessions/session%2F1/send');
      assert.equal(call.method, 'POST');
      assert.deepEqual(JSON.parse(call.body), { prompt: 'hello', engine });
    }
    for (const engine of ['cli', 'claude', 'agy']) {
      await api.models(engine);
      assert.equal(calls.at(-1).url, 'http://localhost/api/models?engine=' + engine);
      await api.send('s', 'hello', engine, 'custom/provider:model-v1');
      assert.deepEqual(JSON.parse(calls.at(-1).body), { prompt: 'hello', engine, model: 'custom/provider:model-v1' });
    }
    await api.agyStatus();
    assert.equal(calls.at(-1).url, 'http://localhost/api/agy/status');
    fail = true;
    await assert.rejects(() => api.models('agy'), (error) => !error.message.includes('secret-must-not-be-shown'));
    for (const operation of [() => api.settings(), () => api.saveSettings('test-key'), () => api.migrateSettings()]) {
      await assert.rejects(operation(), (error) => !error.message.includes('secret-must-not-be-shown'));
    }
  } finally {
    for (const [name, descriptor] of Object.entries(original)) {
      if (descriptor) Object.defineProperty(globalThis, name, descriptor);
      else delete globalThis[name];
    }
  }
});

test('markdown keeps HTML as text and supports incomplete streaming fences', () => {
  const blocks = markdownBlocks('<script>alert(1)</script>\n```ts\nconst x = 1;');
  assert.equal(blocks[0].code, false);
  assert.equal(blocks[0].text, '<script>alert(1)</script>');
  assert.deepEqual(blocks[1], { code: true, language: 'ts', text: 'const x = 1;' });
});
test('text deltas join without mutating events or crossing tool boundaries', () => {
  const events = [
    { id: 1, kind: 'text', payload: { text: 'hel' } },
    { id: 2, kind: 'text', payload: { text: 'lo' } },
    { id: 3, kind: 'tool', payload: { name: 'read' } },
    { id: 4, kind: 'text', payload: { text: 'again' } },
  ];
  assert.equal(messages(events)[0].payload.text, 'hello');
  assert.equal(messages(events).length, 3);
  assert.equal(events[0].payload.text, 'hel');
});
test('draft writes serialize per session, independently of session switching', async () => {
  const calls = [];
  let release;
  const gate = new Promise((resolve) => { release = resolve; });
  const write = draftWriter(async (id, draft) => {
    calls.push([id, draft]);
    if (draft === 'old') await gate;
  });
  const old = write('a', 'old');
  const newest = write('a', 'new');
  await write('b', 'other session');
  assert.deepEqual(calls, [['a', 'old'], ['b', 'other session']]);
  release();
  await Promise.all([old, newest]);
  assert.deepEqual(calls.at(-1), ['a', 'new']);
});
test('failed draft does not block newer saves', async () => {
  const write = draftWriter(async (_id, value) => { if (value === 'fail') throw new Error('offline'); });
  await assert.rejects(write('a', 'fail'));
  await write('a', 'retry');
});
test('Ctrl+Enter does not send during IME composition', () => {
  assert.equal(isSendShortcut({ key: 'Enter', ctrlKey: true, isComposing: true }), false);
  assert.equal(isSendShortcut({ key: 'Enter', ctrlKey: true, keyCode: 229 }), false);
  assert.equal(isSendShortcut({ key: 'Enter', ctrlKey: false }), false);
  assert.equal(isSendShortcut({ key: 'Enter', ctrlKey: true, isComposing: false }), true);
});
