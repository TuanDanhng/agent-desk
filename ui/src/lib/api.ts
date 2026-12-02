import type { State, Health, CliStatus, Engine, Models, Settings, Event, Review, Project, Task, Session, Provider, ProviderInput, Providers, QuotaWindow } from './types';
import { sendPayload } from './logic.mjs';

declare global { interface Window { __AGENT_DESK_API__?: string } }
// Optional runtime override must be same-origin or loopback; never send the token elsewhere.
const configured = window.__AGENT_DESK_API__ ?? import.meta.env.VITE_API_BASE ?? '/api';
const target = new URL(configured, location.origin);
const local = ['localhost', '127.0.0.1', '[::1]'].includes(target.hostname);
if (target.origin !== location.origin && (!local || !['http:', 'https:'].includes(target.protocol))) {
  throw new Error('API must be same-origin or localhost.');
}
const base = target.href.replace(/\/$/, '');
const fragment = new URLSearchParams(location.hash.slice(1));
let token = fragment.get('token') ?? '';
try {
  if (fragment.has('token')) sessionStorage.setItem('agent-desk-token', token);
  else token = sessionStorage.getItem('agent-desk-token') ?? '';
} catch { /* In-memory token still works when storage is blocked. */ }
if (fragment.has('token')) {
  fragment.delete('token');
  history.replaceState(null, '', location.pathname + location.search + (fragment.size ? '#' + fragment : ''));
}

async function request<T>(path: string, method = 'GET', body?: unknown): Promise<T> {
  const response = await fetch(base + path, {
    method,
    headers: { ...(token ? { Authorization: `Bearer ${token}` } : {}), ...(body !== undefined ? { 'Content-Type': 'application/json' } : {}) },
    body: body === undefined ? undefined : JSON.stringify(body),
    signal: AbortSignal.timeout(15000),
  });
  if (!response.ok) {
    if (response.status === 401 || response.status === 403) throw new Error('Access denied. Open the token URL printed by the backend to reconnect.');
    // A settings error must never echo a submitted credential back into the UI.
    if (path === '/settings' || path === '/settings/migrate') throw new Error(`Could not update settings (${response.status}). Check the credential store and try again.`);
    // Never reflect raw backend or subprocess output (which can contain credentials).
    throw new Error(`Request failed (${response.status}). Check the backend connection and engine setup, then retry.`);
  }
  if (response.status === 204) return undefined as T;
  const text = await response.text();
  return (text ? JSON.parse(text) : undefined) as T;
}
const sessionPath = (id: string) => '/sessions/' + encodeURIComponent(id);
export const api = {
  state: () => request<State>('/state'),
  health: () => request<Health>('/health'),
  cliStatus: () => request<CliStatus>('/cli/status'),
  agyStatus: () => request<CliStatus>('/agy/status'),
  codexStatus: () => request<CliStatus>('/codex/status'),
  codexQuota: () => request<QuotaWindow[]>('/codex/quota'),
  providers: () => request<Providers>('/providers'),
  saveProvider: (profile: ProviderInput) => request<Provider>('/providers', 'POST', profile),
  deleteProvider: (id: string) => request<{ ok: true }>('/providers/' + encodeURIComponent(id), 'DELETE'),
  models: (engine: Exclude<Engine, 'demo'>) => request<Models>('/models?engine=' + engine),
  settings: () => request<Settings>('/settings'),
  saveSettings: (api_key: string) => request<void>('/settings', 'PUT', { api_key }),
  migrateSettings: () => request<void>('/settings/migrate', 'POST', {}),
  project: (path: string) => request<Project>('/projects', 'POST', { path }),
  task: (project_id: string, title: string) => request<{ task: Task; session: Session }>('/tasks', 'POST', { project_id, title }),
  editProject: (id: string, name: string, path: string) => request<Project>('/projects/' + encodeURIComponent(id), 'PATCH', { name, path }),
  editTask: (id: string, title: string) => request<Task>('/tasks/' + encodeURIComponent(id), 'PATCH', { title }),
  newSession: (id: string) => request<Session>('/tasks/' + encodeURIComponent(id) + '/sessions', 'POST', {}),
  editSession: (id: string, name: string) => request<Session>(sessionPath(id), 'PATCH', { name }),
  removeWorkspaceItem: (kind: 'project' | 'task' | 'session', id: string) => request<void>('/' + kind + 's/' + encodeURIComponent(id), 'DELETE'),
  events: (id: string, after: number) => request<Event[]>(sessionPath(id) + '/events?after=' + after),
  send: (id: string, prompt: string, engine: Engine, model = '', providerId = '', effort = '') => request(sessionPath(id) + '/send', 'POST', sendPayload(prompt, engine, model, providerId, effort)),
  stop: (id: string) => request(sessionPath(id) + '/stop', 'POST'),
  approval: (id: string, request_id: string, allow: boolean) => request(sessionPath(id) + '/approval', 'POST', { request_id, allow }),
  draft: (id: string, draft: string) => request(sessionPath(id) + '/draft', 'PUT', { draft }),
  review: (id: string) => request<Review>(sessionPath(id) + '/review'),
  status: (id: string, status: Task['status']) => request('/tasks/' + encodeURIComponent(id) + '/status', 'POST', { status }),
};
