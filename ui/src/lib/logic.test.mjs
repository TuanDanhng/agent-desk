// @ts-nocheck
import test from 'node:test';
import assert from 'node:assert/strict';
import { markdownBlocks, messages, draftWriter, isSendShortcut } from './logic.mjs';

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
