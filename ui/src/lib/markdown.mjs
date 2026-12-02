import MarkdownIt from 'markdown-it';

// Raw HTML is escaped; parser-generated markup can only link to web URLs and
// cannot fetch images. In particular, relative URLs cannot target app routes.
/** @type {import('markdown-it').default} */
const parser = new MarkdownIt({ html: false, breaks: true });
/** @param {string} url */
parser.validateLink = (url) => {
  if (!/^https?:\/\//i.test(url)) return false;
  try {
    const target = new URL(url);
    return !target.username && !target.password;
  } catch {
    return false;
  }
};

/** @type {import('markdown-it/lib/renderer.mjs').RenderRule} */
const renderLink = (tokens, index, options, _env, renderer) => {
  const token = tokens[index];
  token.attrSet('target', '_blank');
  token.attrSet('rel', 'noopener noreferrer');
  return renderer.renderToken(tokens, index, options);
};
parser.renderer.rules.link_open = renderLink;
/** @type {import('markdown-it/lib/renderer.mjs').RenderRule} */
const renderImage = (tokens, index, options, env, renderer) => {
  const description = renderer.renderInlineAsText(tokens[index].children ?? [], options, env);
  return parser.utils.escapeHtml(description ? `[Image: ${description}]` : '[Image]');
};
parser.renderer.rules.image = renderImage;
parser.renderer.rules.table_open = () => '<div class="markdown-table" tabindex="0" role="region" aria-label="Markdown table"><table>\n';
parser.renderer.rules.table_close = () => '</table></div>\n';

/** @type {import('markdown-it/lib/renderer.mjs').RenderRule} */
const renderCode = (tokens, index, _options, env) => {
  const token = tokens[index];
  const id = env.code.push(token.content) - 1;
  const language = parser.utils.escapeHtml(token.info.trim().split(/\s+/, 1)[0] || 'code');
  return `<div class="code-block"><div class="code-heading"><span>${language}</span><button class="quiet markdown-copy" type="button" data-copy-code="${id}" aria-label="Copy code block ${id + 1}">Copy</button></div><pre tabindex="0" aria-label="Code block ${id + 1}"><code>${parser.utils.escapeHtml(token.content)}</code></pre><span class="markdown-copy-status" role="status"></span></div>\n`;
};
parser.renderer.rules.code_block = parser.renderer.rules.fence = renderCode;

/** @param {string} text */
export function renderMarkdown(text) {
  /** @type {string[]} */
  const code = [];
  return { html: parser.render(text, { code }), code };
}
