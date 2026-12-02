// @ts-nocheck
import assert from 'node:assert/strict';
import test from 'node:test';
import { renderMarkdown } from './markdown.mjs';

test('renders rich Markdown, including nested lists, quotes, and tables', () => {
  const { html } = renderMarkdown([
    '# Overview', '', 'A **bold**, *emphasized* `value`.\nA second line.', '',
    '> A quote', '', '2. Ordered item', '   - Nested item', '',
    '| A | B |', '| - | - |', '| 1 | 2 |',
  ].join('\n'));
  for (const tag of ['h1', 'strong', 'em', 'code', 'br', 'blockquote', 'ol', 'ul', 'table', 'thead', 'th', 'td']) {
    assert.match(html, new RegExp(`<${tag}(?:>| |\\/)`));
  }
  assert.match(html, /<ol start="2">/);
});

test('only parser-created HTML is active; images never load and links are HTTP(S) only', () => {
  const { html } = renderMarkdown([
    '<script>not rendered as markup</script>', '<img src="https://example.com/tracker">', '',
    '![external **description**](https://example.com/image)',
    '[web](https://example.com/path "A title") [http](http://example.org/)',
    '[js](javascript:alert) [encoded](jav&#x61;script:alert) [data](data:text/html,example)',
    '[local](file:///example) [relative](/api) [protocol-relative](//example.com) [credentials](https://a:b@example.com)',
    '', '```lang<&', '<angle> & value', '```',
  ].join('\n'));
  assert.doesNotMatch(html, /<(?:script|img)\b/);
  assert.match(html, /&lt;script&gt;/);
  assert.match(html, /\[Image: external description\]/);
  assert.deepEqual([...html.matchAll(/href="([^"]+)"/g)].map((match) => match[1]), [
    'https://example.com/path', 'http://example.org/',
  ]);
  assert.match(html, /target="_blank" rel="noopener noreferrer"/);
  assert.match(html, /lang&lt;&amp;/);
  assert.match(html, /<code>&lt;angle&gt; &amp; value/);
});

test('keeps raw copy text and supports nested, indented, and unfinished code blocks', () => {
  const source = '> ~~~js\n> \tconst a = "<&";  \n>\n> ~~~\n\n    indented\n\n```txt\n  unfinished  \n';
  const { html, code } = renderMarkdown(source);
  assert.deepEqual(code, ['\tconst a = "<&";  \n\n', 'indented\n', '  unfinished  \n']);
  assert.deepEqual([...html.matchAll(/type="button" data-copy-code="(\d+)"/g)].map((match) => Number(match[1])), [0, 1, 2]);
  assert.match(html, /aria-label="Copy code block 1"/);
  assert.match(html, /<blockquote>\s*<div class="code-block">/);
  assert.deepEqual(renderMarkdown('```\n  no final newline  ').code, ['  no final newline  ']);
  assert.deepEqual(renderMarkdown('```\n```').code, ['']);
});
