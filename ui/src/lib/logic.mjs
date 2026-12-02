/** Append an ascending event batch, preserving identities of unchanged messages.
 * @template {{id:number,kind:string,payload:Record<string,any>}} T
 * @param {T[]} result @param {T[]} events @param {number} [after]
 */
export function appendMessages(result, events, after = 0) {
  let text = '';
  for (const event of events) {
    if (event.id <= after) continue;
    after = event.id;
    if (event.kind === 'text' && result.at(-1)?.kind === 'text') {
      text += String(event.payload.text ?? '');
    } else {
      flush();
      result.push(event);
    }
  }
  flush();
  return after;

  function flush() {
    const tail = result.at(-1);
    if (text && tail) result[result.length - 1] = { ...tail, payload: { ...tail.payload, text: String(tail.payload.text ?? '') + text } };
    text = '';
  }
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
 * @param {import('./types').CliStatus | null} [agy]
 * @param {import('./types').CliStatus | null} [codex]
 * @param {import('./types').Provider | null} [provider]
 */
export function engineReady(engine, cli, health, agy = null, codex = null, provider = null) {
  if (engine === 'demo') return true;
  if (engine === 'codex') return codex?.installed === true && codex.authenticated !== false;
  if (engine === 'provider') return (provider?.runtime === 'claude_cli' ? cli : codex)?.installed === true && provider?.key_configured === true;
  if (engine === 'agy') return agy?.installed === true;
  if (engine === 'claude') return health?.engine_available === true;
  return cli?.installed === true && cli.authenticated !== false;
}

/** @param {import('./types').CliStatus | null} cli */
export function needsCliSetup(cli) {
  return !cli?.installed || cli.authenticated === false;
}

/** Model IDs are opaque: do not trim or rewrite a custom ID.
 * @param {string} model
 */
export function validModel(model) {
  return model.length <= 128 && !/[\s\x00-\x1f\x7f-\x9f]/u.test(model);
}

/** @param {string} prompt @param {import('./types').Engine} engine @param {string} [model] @param {string} [providerId] @param {string} [effort] */
export function sendPayload(prompt, engine, model = '', providerId = '', effort = '') {
  if (engine !== 'demo' && !validModel(model)) throw new Error('Model ID must be at most 128 characters, without whitespace or control characters.');
  if (engine === 'provider' && !providerId) throw new Error('Select a configured provider.');
  return { prompt, engine, ...(effort && engine !== 'demo' ? { effort } : {}), ...(engine !== 'demo' && model !== '' ? { model } : {}), ...(engine === 'provider' ? { provider_id: providerId } : {}) };
}

/** UI guidance only; the backend authoritatively validates endpoints.
 * @param {string} endpoint
 */
export function validProviderEndpoint(endpoint) {
  try {
    const url = new URL(endpoint);
    const loopback = url.hostname === 'localhost' || url.hostname === '[::1]' || /^127\.(?:\d{1,3}\.){2}\d{1,3}$/.test(url.hostname);
    return (url.protocol === 'https:' || (url.protocol === 'http:' && loopback)) && !url.username && !url.password && !endpoint.includes('?') && !endpoint.includes('#');
  } catch { return false; }
}

/** Keep unsent choices isolated by session AND engine.
 * @param {import('./types').Session} session
 * @param {Partial<Record<import('./types').Engine, string>>} drafts
 * @param {import('./types').Engine} engine
 */
export function modelForEngine(session, drafts, engine) {
  return drafts[engine] ?? ((session.engine_mode ?? 'cli') === engine ? session.model ?? '' : '');
}

/** @param {KeyboardEvent} event */
export function isSendShortcut(event) {
  return event.key === 'Enter' && event.ctrlKey && !event.isComposing && event.keyCode !== 229;
}
