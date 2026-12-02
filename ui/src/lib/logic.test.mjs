// @ts-nocheck
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import ts from 'typescript';
import { markdownBlocks, messages, draftWriter, isSendShortcut, canManageCredentials, canMigrateCredentials, engineReady, needsCliSetup, sendPayload, validModel, modelForEngine, validProviderEndpoint } from './logic.mjs';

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

test('Codex readiness allows unknown auth; providers require installed Codex and configured profile only', () => {
  for (const installed of [false, true]) for (const authenticated of [false, true, null]) {
    const codex = { installed, authenticated };
    assert.equal(engineReady('codex', null, null, null, codex), installed && authenticated !== false);
    assert.equal(engineReady('provider', null, null, null, codex, { key_configured: true }), installed);
    assert.equal(engineReady('provider', null, null, null, codex, { key_configured: false }), false);
    assert.equal(engineReady('provider', null, null, null, codex), false);
  }
});

test('provider payload uses profile default unless overridden, never leaks provider IDs to other engines', () => {
  assert.deepEqual(sendPayload('hello', 'provider', '', 'p1'), { prompt: 'hello', engine: 'provider', provider_id: 'p1' });
  assert.deepEqual(sendPayload('hello', 'provider', 'custom/id', 'p1'), { prompt: 'hello', engine: 'provider', model: 'custom/id', provider_id: 'p1' });
  assert.throws(() => sendPayload('hello', 'provider'));
  assert.throws(() => sendPayload('hello', 'provider', 'bad model', 'p1'));
  assert.deepEqual(sendPayload('hello', 'codex', '', 'p1'), { prompt: 'hello', engine: 'codex' });
  assert.equal(modelForEngine({ engine_mode: 'provider', model: 'override', provider_id: 'p1' }, {}, 'provider'), 'override');
});

test('endpoint UI guidance disallows unsafe schemes, remote HTTP, and URL credentials or suffixes', () => {
  for (const endpoint of ['https://provider.example/v1', 'http://localhost:1234/v1', 'http://127.0.0.2/v1', 'http://[::1]:8080/v1']) assert.equal(validProviderEndpoint(endpoint), true, endpoint);
  for (const endpoint of ['not a url', 'http://provider.example/v1', 'ftp://localhost/v1', 'https://user:pass@example.com', 'https://example.com?key=x', 'https://example.com#x', 'https://example.com?', 'https://example.com#']) assert.equal(validProviderEndpoint(endpoint), false, endpoint);
});

test('provider settings disclose destination, preserve blank edit keys, and do not use browser storage', () => {
  const app = readFileSync(new URL('../App.svelte', import.meta.url), 'utf8');
  assert.match(app, /type="password" bind:value={profileKey} required={!profileId}/);
  assert.match(app, /profileKey\.trim\(\) \? { api_key:/);
  assert.match(app, /bind:checked={profileConfirmed}/);
  assert.match(app, /Conversation destination:/);
  assert.match(app, /removeDialog\.showModal\(\)/);
  assert.match(app, /window\.confirm\(`Send this conversation to/);
  assert.doesNotMatch(app, /(?:localStorage|sessionStorage)/);
});

test('model payload preserves custom opaque IDs and omits engine default', () => {
  for (const engine of ['cli', 'claude', 'agy', 'codex']) {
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
    for (const engine of ['cli', 'claude', 'agy', 'codex']) {
      await api.models(engine);
      assert.equal(calls.at(-1).url, 'http://localhost/api/models?engine=' + engine);
      await api.send('s', 'hello', engine, 'custom/provider:model-v1');
      assert.deepEqual(JSON.parse(calls.at(-1).body), { prompt: 'hello', engine, model: 'custom/provider:model-v1' });
    }
    await api.agyStatus();
    assert.equal(calls.at(-1).url, 'http://localhost/api/agy/status');
    await api.codexStatus();
    assert.equal(calls.at(-1).url, 'http://localhost/api/codex/status');
    await api.providers();
    assert.equal(calls.at(-1).url, 'http://localhost/api/providers');
    assert.equal(calls.at(-1).method, 'GET');
    const profile = { name: 'Test', endpoint: 'https://provider.example/v1', model: 'opaque-model', api_key: 'test-secret' };
    await api.saveProvider(profile);
    assert.equal(calls.at(-1).method, 'POST');
    assert.deepEqual(JSON.parse(calls.at(-1).body), profile);
    const edit = { id: 'p1', name: 'Test', endpoint: profile.endpoint, model: profile.model };
    await api.saveProvider(edit);
    assert.deepEqual(JSON.parse(calls.at(-1).body), edit);
    await api.deleteProvider('p/1');
    assert.equal(calls.at(-1).url, 'http://localhost/api/providers/p%2F1');
    assert.equal(calls.at(-1).method, 'DELETE');
    await api.send('s', 'hello', 'provider', '', 'p1');
    assert.deepEqual(JSON.parse(calls.at(-1).body), { prompt: 'hello', engine: 'provider', provider_id: 'p1' });
    fail = true;
    for (const operation of [() => api.providers(), () => api.saveProvider(profile), () => api.deleteProvider('p1')]) {
      await assert.rejects(operation(), (error) => !error.message.includes('secret-must-not-be-shown'));
    }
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
