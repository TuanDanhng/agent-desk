/** Safe block-only markdown: content always stays text, never HTML.
 * @param {string} text
 */
export function markdownBlocks(text) {
  /** @type {{code:boolean, language:string, text:string}[]} */
  const blocks = [];
  let code = false;
  let language = '';
  // A line scanner also handles an unfinished streaming fence.
  let buffer = '';
  for (const line of text.split('\n')) {
    if (line.startsWith('```')) {
      if (buffer) blocks.push({ code, language, text: buffer.replace(/\n$/, '') });
      buffer = '';
      code = !code;
      language = code ? line.slice(3).trim() : '';
    } else buffer += line + '\n';
  }
  if (buffer) blocks.push({ code, language, text: buffer.replace(/\n$/, '') });
  return blocks;
}

/** @param {{id:number,kind:string,payload:any}[]} events */
export function messages(events) {
  /** @type {{id:number,kind:string,payload:any}[]} */
  const result = [];
  for (const event of events) {
    const previous = result.at(-1);
    if (event.kind === 'text' && previous?.kind === 'text') {
      previous.payload.text += String(event.payload.text ?? '');
    } else result.push({ ...event, payload: { ...event.payload } });
  }
  return result;
}

/** Serializes writes per session so a slow old save cannot overwrite a newer draft.
 * @param {(id:string,draft:string)=>Promise<unknown>} save
 */
export function draftWriter(save) {
  /** @type {Map<string, Promise<unknown>>} */
  const queues = new Map();
  return /** @param {string} id @param {string} draft */ (id, draft) => {
    const next = (queues.get(id) ?? Promise.resolve()).catch(() => {}).then(() => save(id, draft));
    queues.set(id, next);
    void next.finally(() => { if (queues.get(id) === next) queues.delete(id); }).catch(() => {});
    return next;
  };
}

/** @param {import('./types').Settings | null} settings */
export function canManageCredentials(settings) {
  return settings?.credential_store === 'keyring' && settings.keyring_available;
}

/** @param {import('./types').Settings | null} settings */
export function canMigrateCredentials(settings) {
  return !!(canManageCredentials(settings) && settings?.legacy_key_file);
}

/** CLI auth can be unknown on older versions; let the installed CLI decide.
 * @param {import('./types').Engine} engine
 * @param {import('./types').CliStatus | null} cli
 * @param {import('./types').Health | null} health
 */
export function engineReady(engine, cli, health) {
  if (engine === 'demo') return true;
  if (engine === 'claude') return health?.engine_available === true;
  return cli?.installed === true && cli.authenticated !== false;
}

/** @param {import('./types').CliStatus | null} cli */
export function needsCliSetup(cli) {
  return !cli?.installed || cli.authenticated === false;
}

/** @param {KeyboardEvent} event */
export function isSendShortcut(event) {
  return event.key === 'Enter' && event.ctrlKey && !event.isComposing && event.keyCode !== 229;
}
