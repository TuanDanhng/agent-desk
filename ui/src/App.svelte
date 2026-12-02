<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { api } from './lib/api';
  import type { State, Event, Health, CliStatus, Engine, Models, Settings, Review, Task, Provider, ProviderRuntime, QuotaWindow, ContextUsage } from './lib/types';
  import { appendMessages, draftWriter, isSendShortcut, canManageCredentials, canMigrateCredentials, engineReady, needsCliSetup, validModel, modelForEngine, validProviderEndpoint } from './lib/logic.mjs';
  import Markdown from './Markdown.svelte';
  import Quota from './Quota.svelte';
  import { themes, getSavedTheme, setTheme } from './lib/themes';

  let theme = getSavedTheme();
  $: activeTheme = themes.find((option) => option.id === theme)!;

  let state: State = { projects: [], tasks: [], sessions: [] };
  let health: Health | null = null;
  let selected = '';
  let loading = true;
  let error = '';
  let eventError = '';
  let busy = false;
  let engine: Engine = 'cli';
  let cli: CliStatus | null = null;
  let cliLoading = false;
  let cliError = '';
  let agy: CliStatus | null = null;
  let agyLoading = false;
  let agyError = '';
  let codex: CliStatus | null = null;
  let codexLoading = false;
  let codexError = '';
  let providers: Provider[] = [];
  let providersError = '';
  let providerId = '';
  let providerDrafts: Record<string, string> = {};
  let profileId = '';
  let profileName = '';
  let profileEndpoint = '';
  let profileModel = '';
  let profileRuntime: ProviderRuntime = 'claude_cli';
  let profileSubagent = '';
  let profileContext: number | undefined;
  let profileKey = '';
  let profileConfirmed = false;
  let providerSaving = false;
  let providerNotice = '';
  let removeDialog: HTMLDialogElement;
  let removeProfile: Provider | null = null;
  let model = '';
  let effort = '';
  $: modelInfo = modelLists[engine]?.models.find((entry) => entry.id === model);
  $: effortLevels = modelInfo?.effort_levels ?? [];
  $: if (effort && !modelLoading[engine] && modelLists[engine] && !effortLevels.includes(effort)) effort = '';
  let customModel = false;
  let configOpen = false;
  let configButton: HTMLElement;
  let config: HTMLDetailsElement;
  const engineLabels: Record<Engine, string> = { cli: 'Claude CLI', claude: 'Claude SDK', agy: 'Antigravity', codex: 'Codex', provider: 'Custom provider', demo: 'Demo' };
  $: providerLabel = engine === 'provider' ? selectedProvider?.name ?? 'Custom provider' : engineLabels[engine];
  let contextReports: Record<string, ContextUsage> = {};
  let quotaReports: Record<string, QuotaWindow[]> = {};
  let reportedModels: Record<string, string> = {};
  $: matchesLastRun = session?.engine_mode === engine && (session.model ?? '') === model && (session.effort ?? '') === effort && (engine !== 'provider' || session.provider_id === providerId);
  $: actualModel = matchesLastRun ? reportedModels[selected] : undefined;
  $: modelLabel = (actualModel && actualModel !== model ? actualModel : modelInfo?.name) || model || (engine === 'provider' ? selectedProvider?.model : '') || 'Default model';
  $: effortLabel = effort || modelInfo?.default_effort || 'Default effort';
  function closeConfig(restoreFocus = false) {
    configOpen = false;
    if (restoreFocus) configButton?.focus();
  }
  let modelLists: Partial<Record<Engine, Models>> = {};
  let modelLoading: Partial<Record<Engine, boolean>> = {};
  let modelDrafts: Record<string, Partial<Record<Engine, string>>> = {};
  let loadedSession = '';

  $: if (selected && selected !== loadedSession && state.sessions.some((s) => s.id === selected)) {
    loadedSession = selected;
    closeConfig();
    customModel = false;
    const saved = state.sessions.find((s) => s.id === selected)!;
    engine = saved.engine_mode ?? 'cli';
    providerId = providerDrafts[selected] ?? saved.provider_id ?? '';
    model = modelForEngine(saved, modelDrafts[selected] ?? {}, engine);
    effort = saved.model === model ? saved.effort ?? '' : '';
  }
  $: if (engine !== 'demo' && engine !== 'provider' && !modelLists[engine] && !modelLoading[engine]) void loadModels(engine);
  $: modelError = engine !== 'demo' && !validModel(model) ? 'Model ID must be at most 128 characters, without whitespace or control characters.' : '';

  async function loadModels(mode: Exclude<Engine, 'demo'>) {
    modelLoading = { ...modelLoading, [mode]: true };
    try { modelLists = { ...modelLists, [mode]: await api.models(mode) }; }
    catch { modelLists = { ...modelLists, [mode]: { models: [], source: 'cli', error: 'Could not load models. Recheck the backend connection or use a custom model ID.' } }; }
    finally { modelLoading = { ...modelLoading, [mode]: false }; }
  }
  function changeEngine(mode: Engine) {
    engine = mode;
    customModel = false;
    effort = '';
    const saved = state.sessions.find((s) => s.id === selected);
    model = saved ? modelForEngine(saved, modelDrafts[selected] ?? {}, mode) : '';
  }
  function changeModel(value: string) {
    if (value !== model) effort = '';
    model = value;
    modelDrafts = { ...modelDrafts, [selected]: { ...modelDrafts[selected], [engine]: value } };
  }
  let settingsDialog: HTMLDialogElement;
  let settings: Settings | null = null;
  let apiKey = '';
  let settingsLoading = false;
  let settingsSaving = false;
  let settingsError = '';
  let settingsNotice = '';
  let firstConnection = true;
  let timelines: Record<string, Event[]> = {};
  const cursors = new Map<string, number>();
  let decisions: Record<string, boolean> = {};
  let scrollFrame = 0;
  let drafts: Record<string, string> = {};
  let dirty = new Set<string>();
  let draftTimer: ReturnType<typeof setTimeout>;
  let dialog: HTMLDialogElement;
  type ItemKind = 'project' | 'task' | 'session';
  let formKind: ItemKind = 'project';
  let editingId = '';
  let deleting = false;
  let workspaceName = '';
  $: formTitle = deleting ? `Delete ${formKind}` : editingId ? `Edit ${formKind}` : formKind === 'project' ? 'Add a project' : 'Create a task';
  let projectPath = '';
  let taskTitle = '';
  let projectId = '';
  let formError = '';
  let formBusy = false;
  let reviewOpen = false;
  let review: Review | null = null;
  let reviewLoading = false;
  let reviewError = '';
  let reviewGeneration = 0;
  let scroller: HTMLDivElement;
  let nearBottom = true;
  let newOutput = false;
  let composing = false;
  let resolved: Record<string, boolean> = {};
  let pendingApprovals = new Set<string>();
  let alive = true;
  let refreshing: Promise<void> | undefined;

  $: selectedProvider = providers.find((p) => p.id === providerId) ?? null;
  $: ready = engineReady(engine, cli, health, agy, codex, selectedProvider);
  $: profileValid = !!profileName.trim() && validProviderEndpoint(profileEndpoint) && !!profileModel && validModel(profileModel) && (!!profileId || !!profileKey.trim()) && profileConfirmed;
  $: session = state.sessions.find((s) => s.id === selected);
  $: task = state.tasks.find((t) => t.id === session?.task_id);
  $: project = state.projects.find((p) => p.id === task?.project_id);
  $: timeline = timelines[selected] ?? [];
  $: active = session?.status === 'running' || session?.status === 'waiting_approval';
  $: attention = state.sessions.filter((s) => s.status === 'waiting_approval' || s.status === 'failed');
  $: reviewTasks = state.tasks.filter((t) => t.status === 'review');

  const writer = draftWriter(api.draft);
  async function flush(id: string) {
    if (!id || !dirty.has(id)) return;
    const value = drafts[id] ?? '';
    dirty.delete(id);
    try { await writer(id, value); }
    catch (e) { dirty.add(id); error = 'Draft not saved: ' + message(e); throw e; }
  }
  function editDraft(value: string) {
    drafts = { ...drafts, [selected]: value };
    dirty.add(selected);
    clearTimeout(draftTimer);
    const id = selected;
    draftTimer = setTimeout(() => { void flush(id).catch(() => {}); }, 500);
  }
  function message(e: unknown) { return e instanceof Error ? e.message : String(e); }
  function refresh() {
    if (refreshing) return refreshing;
    refreshing = (async () => {
      const next = await api.state();
      if (!alive) return;
      state = next;
      const missing = next.sessions.filter((s) => !(s.id in drafts));
      if (missing.length) drafts = { ...drafts, ...Object.fromEntries(missing.map((s) => [s.id, s.draft ?? ''])) };
      if (!next.sessions.some((item) => item.id === selected)) {
        const nextId = next.sessions[0]?.id ?? '';
        if (nextId !== selected) choose(nextId);
      }
    })().finally(() => { refreshing = undefined; });
    return refreshing;
  }
  async function connect() {
    loading = true;
    try {
      await Promise.all([refresh(), api.health().then((value) => { health = value; }), checkCli(), checkAgy(), checkCodex(), loadProviders()]);
      error = '';
      if (firstConnection) {
        firstConnection = false;
        if (needsCliSetup(cli)) void openSettings();
      }
    }
    catch (e) { error = message(e); }
    finally { loading = false; }
  }
  async function checkCli() {
    cliLoading = true; cliError = '';
    try { cli = await api.cliStatus(); }
    catch { cli = null; cliError = 'Could not detect the local CLI. Check the backend connection, then recheck.'; }
    finally { cliLoading = false; }
  }
  async function checkAgy() {
    agyLoading = true; agyError = '';
    try { agy = await api.agyStatus(); }
    catch { agy = null; agyError = 'Could not detect AGY. Check the backend connection, then recheck.'; }
    finally { agyLoading = false; }
  }
  async function checkCodex() {
    codexLoading = true; codexError = '';
    try { codex = await api.codexStatus(); }
    catch { codex = null; codexError = 'Could not detect Codex. Check the backend connection and recheck.'; }
    finally { codexLoading = false; }
  }
  async function loadProviders() {
    providersError = '';
    try { providers = (await api.providers()).providers; }
    catch { providers = []; providersError = 'Could not load provider profiles. Check the backend connection and retry.'; }
  }
  function editProvider(profile: Provider | null) {
    profileId = profile?.id ?? ''; profileName = profile?.name ?? '';
    profileEndpoint = profile?.endpoint ?? ''; profileModel = profile?.model ?? '';
    profileRuntime = profile ? profile.runtime ?? 'codex' : 'claude_cli';
    profileSubagent = profile?.subagent_model ?? ''; profileContext = profile?.context_tokens ?? undefined;
    profileKey = ''; profileConfirmed = false; providerNotice = '';
  }
  function changeProvider(id: string) {
    providerId = id; providerDrafts = { ...providerDrafts, [selected]: id };
    changeModel('');
  }
  async function saveProvider() {
    if (providerSaving || !canManageCredentials(settings) || !profileValid) return;
    providerSaving = true; providersError = ''; providerNotice = '';
    const profile = { ...(profileId ? { id: profileId } : {}), name: profileName.trim(), endpoint: profileEndpoint, model: profileModel, runtime: profileRuntime, ...(profileRuntime === 'claude_cli' ? { subagent_model: profileSubagent || null, context_tokens: profileContext ?? null } : {}), ...(profileKey.trim() ? { api_key: profileKey.trim() } : {}) };
    profileKey = '';
    try { await api.saveProvider(profile); editProvider(null); await loadProviders(); providerNotice = 'Profile saved in the system keyring. No provider connection was made.'; }
    catch { providersError = 'Could not save the provider profile. Check the endpoint and desktop keyring; no plaintext fallback is used.'; }
    finally { profileKey = ''; providerSaving = false; }
  }
  async function deleteProvider() {
    if (!removeProfile || providerSaving || !canManageCredentials(settings)) return;
    providerSaving = true; providersError = '';
    try { await api.deleteProvider(removeProfile.id); if (profileId === removeProfile.id) editProvider(null); removeDialog.close(); await loadProviders(); }
    catch { providersError = 'Could not remove the provider profile. Check the desktop keyring and retry.'; }
    finally { providerSaving = false; }
  }
  async function openSettings() {
    apiKey = ''; editProvider(null); settingsError = ''; settingsNotice = ''; settings = null;
    settingsDialog.showModal();
    await Promise.all([loadSettings(), checkCli(), checkAgy(), checkCodex(), loadProviders()]);
  }
  async function loadSettings() {
    settingsLoading = true; settingsError = '';
    try { settings = await api.settings(); }
    catch { settingsError = 'Could not load settings. Check the backend connection and try again.'; }
    finally { settingsLoading = false; }
  }
  async function saveSettings(remove = false) {
    if (settingsSaving || settingsLoading || !canManageCredentials(settings) || (!remove && !apiKey.trim())) return;
    const key = remove ? '' : apiKey.trim();
    apiKey = '';
    settingsSaving = true; settingsError = ''; settingsNotice = '';
    let saved = false;
    try {
      await api.saveSettings(key);
      saved = true;
      apiKey = '';
      const [nextSettings, nextHealth] = await Promise.all([api.settings(), api.health()]);
      settings = nextSettings; health = nextHealth;
      if (!remove && nextHealth.engine_available) changeEngine('claude');
      settingsNotice = remove
        ? 'System keyring key removed. Any detected legacy plaintext file is not migrated by this action.'
        : nextHealth.engine_available ? 'API key saved in the system keyring. Claude is ready to use.' : 'API key saved in the system keyring. Claude is not ready yet; check the engine status below.';
    } catch {
      settingsError = saved
        ? 'Settings were saved, but the status could not be refreshed. Reopen settings to check the connection.'
        : 'Could not update the system keyring. It may need unlocking; check your desktop Secret Service and try again. There is no plaintext fallback. Any legacy key file is preserved.';
    } finally { apiKey = ''; settingsSaving = false; }
  }
  async function migrateSettings() {
    if (settingsSaving || settingsLoading || !canMigrateCredentials(settings)) return;
    settingsSaving = true; settingsError = ''; settingsNotice = ''; apiKey = '';
    let migrated = false;
    try {
      await api.migrateSettings();
      migrated = true;
      const [nextSettings, nextHealth] = await Promise.all([api.settings(), api.health()]);
      settings = nextSettings; health = nextHealth;
      if (nextHealth.engine_available) changeEngine('claude');
      settingsNotice = nextSettings.legacy_key_file
        ? 'The key was copied to the system keyring, but a legacy plaintext file is still detected. It has not been fully removed.'
        : 'Legacy key migrated to the system keyring and the old plaintext file removed.';
    } catch {
      settingsError = migrated
        ? 'Migration completed, but its status could not be refreshed. Reopen settings to verify whether the legacy plaintext file remains.'
        : 'Migration failed. The old plaintext key file is preserved. Unlock your desktop keyring or check Secret Service, then retry; no plaintext fallback is used.';
    } finally { apiKey = ''; settingsSaving = false; }
  }
  function choose(id: string) {
    if (id === selected) return;
    clearTimeout(draftTimer);
    void flush(selected).catch(() => {});
    selected = id;
    eventError = '';
    nearBottom = true;
    newOutput = false;
    review = null;
    reviewGeneration++;
    if (reviewOpen && id) void loadReview();
    void tick().then(scrollBottom);
  }
  function scrollBottom() { if (scroller) scroller.scrollTop = scroller.scrollHeight; newOutput = false; nearBottom = true; }
  async function poll() {
    const id = selected;
    if (!id) return;
    try {
      const batch = await api.events(id, cursors.get(id) ?? 0);
      if (!alive) return;
      const after = cursors.get(id) ?? 0;
      if (batch.length && batch[batch.length - 1].id > after) {
        const current = timelines[id] ?? [];
        for (const event of batch) {
          if (event.id <= after) continue;
          if (event.kind === 'approval_resolved') decisions[id + ':' + event.payload.request_id] = Boolean(event.payload.allow);
          if (event.kind === 'user') {
            delete reportedModels[id];
            if (event.payload.text === '/usage') delete quotaReports[id];
            if (event.payload.text === '/context') delete contextReports[id];
          }
          if (event.kind === 'quota') quotaReports[id] = event.payload.windows;
          if (event.kind === 'context_usage') contextReports[id] = event.payload as unknown as ContextUsage;
          if (event.kind === 'system' && typeof event.payload.model === 'string') reportedModels[id] = event.payload.model;
        }
        cursors.set(id, appendMessages(current, batch, after));
        timelines[id] = current;
        if (selected === id) {
          if (nearBottom) {
            await tick();
            if (!scrollFrame && selected === id) scrollFrame = requestAnimationFrame(() => {
              scrollFrame = 0;
              if (selected === id && nearBottom) scrollBottom();
            });
          } else newOutput = true;
        }
      }
      if (selected === id) eventError = '';
    } catch (e) { if (selected === id) eventError = message(e); }
  }
  onMount(() => {
    alive = true;
    void connect();
    let timer: ReturnType<typeof setTimeout>;
    let cycles = 0;
    async function loop() {
      if (!document.hidden) await poll();
      if (!document.hidden && ++cycles % (active ? 4 : 2) === 0) {
        try { await refresh(); } catch (e) { error = message(e); }
      }
      if (alive) timer = setTimeout(loop, document.hidden ? 1500 : active ? 350 : 1000);
    }
    void loop();
    const leave = () => { clearTimeout(draftTimer); for (const id of dirty) void flush(id).catch(() => {}); };
    const resume = () => { if (!document.hidden) { void poll(); void refresh().catch(() => {}); } };
    document.addEventListener('visibilitychange', resume);
    window.addEventListener('pagehide', leave);
    return () => { alive = false; clearTimeout(timer); cancelAnimationFrame(scrollFrame); leave(); document.removeEventListener('visibilitychange', resume); window.removeEventListener('pagehide', leave); };
  });

  async function send(command?: '/usage' | '/context') {
    const id = selected;
    if (command && (engine !== 'cli' || !matchesLastRun || !session?.engine_session_id)) return;
    const prompt = command ?? (drafts[id] ?? '').trim();
    if (!id || !prompt || busy || active || composing || !ready || modelError) return;
    const requestEngine = engine;
    const requestModel = model;
    const requestProvider = providerId;
    const requestEffort = effortLevels.includes(effort) ? effort : '';
    if (modelInfo?.variant_effort && !requestEffort) { error = 'Choose a thinking level for this Antigravity model, or choose a specific variant.'; return; }
    if (requestEngine === 'provider' && (!selectedProvider || !window.confirm(`Send this conversation to ${selectedProvider.endpoint}? The provider will receive your conversation and tool context using its configured API key.`))) return;
    closeConfig();
    busy = true;
    try {
      clearTimeout(draftTimer);
      await flush(id);
      await api.send(id, prompt, requestEngine, requestModel, requestProvider, requestEffort);
      // Preserve edits made while the request was in flight.
      if (!command && (drafts[id] ?? '').trim() === prompt) {
        drafts = { ...drafts, [id]: '' }; dirty.add(id); await flush(id);
      }
      await refresh();
      await poll();
      error = '';
    } catch (e) { error = message(e); }
    finally { busy = false; }
  }
  async function stop() {
    if (busy || !selected) return;
    const id = selected;
    busy = true;
    try { await api.stop(id); await refresh(); } catch (e) { error = message(e); }
    finally { busy = false; }
  }
  async function approve(requestId: string, allow: boolean) {
    const id = selected;
    const key = id + ':' + requestId;
    if (pendingApprovals.has(key)) return;
    pendingApprovals = new Set([...pendingApprovals, key]);
    try { await api.approval(id, requestId, allow); resolved = { ...resolved, [key]: allow }; await refresh(); }
    catch (e) { error = message(e); }
    finally { pendingApprovals = new Set([...pendingApprovals].filter((v) => v !== key)); }
  }
  function openForm(kind: ItemKind, id = '', name = '', path = '', remove = false) {
    formKind = kind;
    editingId = id;
    deleting = remove;
    workspaceName = name;
    projectPath = path;
    taskTitle = '';
    formError = '';
    projectId = project?.id ?? state.projects[0]?.id ?? '';
    dialog.showModal();
  }
  async function addSession(taskId: string) {
    if (formBusy) return;
    formBusy = true;
    try { const created = await api.newSession(taskId); await refresh(); choose(created.id); }
    catch (e) { error = message(e); }
    finally { formBusy = false; }
  }
  async function submitForm(event: SubmitEvent) {
    event.preventDefault();
    if (formBusy) return;
    formBusy = true;
    try {
      if (deleting) {
        const taskIds = new Set(state.tasks.filter((item) => formKind === 'project' ? item.project_id === editingId : item.id === editingId).map((item) => item.id));
        const removed = state.sessions.filter((item) => formKind === 'session' ? item.id === editingId : taskIds.has(item.task_id));
        await api.removeWorkspaceItem(formKind, editingId);
        for (const item of removed) {
          dirty.delete(item.id);
          cursors.delete(item.id);
          delete drafts[item.id];
          delete timelines[item.id];
          delete quotaReports[item.id];
          delete contextReports[item.id];
          delete reportedModels[item.id];
        }
      } else if (editingId) {
        const name = workspaceName.trim();
        if (formKind === 'project') await api.editProject(editingId, name, projectPath.trim());
        else if (formKind === 'task') await api.editTask(editingId, name);
        else await api.editSession(editingId, name);
      } else if (formKind === 'project') await api.project(projectPath.trim());
      else {
        const created = await api.task(projectId, taskTitle.trim());
        await refresh(); choose(created.session.id);
      }
      if (refreshing) await refreshing;
      await refresh(); dialog.close();
    } catch (e) { formError = deleting ? 'Could not delete this item. Stop any running sessions and try again.' : message(e); }
    finally { formBusy = false; }
  }
  async function loadReview() {
    const id = selected;
    const generation = ++reviewGeneration;
    review = null; reviewError = ''; reviewLoading = true;
    try { const value = await api.review(id); if (generation === reviewGeneration && id === selected) review = value; }
    catch (e) { if (generation === reviewGeneration) reviewError = message(e); }
    finally { if (generation === reviewGeneration) reviewLoading = false; }
  }
  async function changeStatus(value: Task['status']) {
    if (!task || busy) return;
    const id = task.id;
    busy = true;
    try { await api.status(id, value); await refresh(); } catch (e) { error = message(e); }
    finally { busy = false; }
  }
  function taskSession(id: string) { return state.sessions.find((s) => s.task_id === id)?.id; }
  function pretty(value: unknown) { return typeof value === 'string' ? value : JSON.stringify(value, null, 2) ?? ''; }
</script>

<svelte:head><title>{task ? task.title + ' · ' : ''}Agent Desk</title></svelte:head>

<svelte:window onpointerdown={(event) => { if (configOpen && event.target instanceof Node && !config?.contains(event.target)) closeConfig(); }} onkeydown={(event) => { if (configOpen && event.key === 'Escape') { event.preventDefault(); closeConfig(true); } }} />

<div class="workspace">
  <aside class="sidebar" aria-label="Workspace navigation">
    <div class="brand"><img class="brand-mark" src="/logo.svg" alt="" /><div>agent desk<small>LOCAL WORKSPACE</small></div></div>
    <div class="section-heading"><span>Projects</span><button class="icon-button" aria-label="Add project" onclick={() => openForm('project')}>+</button></div>
    {#if loading && !state.projects.length}<p class="muted sidebar-note">Connecting to workspace…</p>{/if}
    {#each state.projects as p}
      <section class="project-group">
        <div class="workspace-row"><div class="project-name" title={p.path}><span class="folder">▱</span>{p.name}</div>{@render itemActions('project', p.id, p.name, p.path)}</div>
        {#each state.tasks.filter((t) => t.project_id === p.id) as t (t.id)}
          <div class="task-group">
            <div class="workspace-row"><div class="task-label">{t.title}<span class="tiny-status">{t.status.replace('_', ' ')}</span></div>{@render itemActions('task', t.id, t.title)}</div>
            {#each state.sessions.filter((s) => s.task_id === t.id) as s, index (s.id)}
              {@const label = s.name || `Session ${index + 1}`}
              <div class="workspace-row"><button type="button" class:chosen={selected === s.id} class="session-link" onclick={() => choose(s.id)}><span class="status-dot {s.status}"></span><span>{label}<small>{s.status.replace('_', ' ')}</small></span></button>{@render itemActions('session', s.id, label)}</div>
            {/each}
          </div>
        {/each}
      </section>
    {/each}
    {#if !loading && !state.projects.length}<div class="sidebar-note muted">Connect a local project to create your first task.</div>{/if}
    <button class="new-task" disabled={!state.projects.length} onclick={() => openForm('task')}>+ New task</button>
    <div class="sidebar-footer"><span class="status-dot" class:running={health !== null}></span>{health ? 'Backend connected' : 'Backend unavailable'}<small>{health ? 'v' + health.version : 'Open the backend token URL'}</small></div>
  </aside>

  <main>
    <header class="topbar"><div class="breadcrumbs">{project?.name ?? 'Your workspace'}<span>/</span><strong>{task?.title ?? 'Overview'}</strong></div><div class="topbar-actions"><span class="local-label">LOCAL ONLY</span><button onclick={() => { void openSettings(); }}>Settings</button></div></header>
    {#if health && engine === 'cli' && needsCliSetup(cli)}<div class="setup-banner"><span>Set up the local Claude Code CLI. No API key is required for local CLI mode.</span><button onclick={() => { void openSettings(); }}>Set up local CLI</button></div>{/if}
    {#if error}<div class="error-banner" role="alert"><span>{error}</span><button onclick={() => { void connect(); }}>Reconnect</button><button class="quiet" aria-label="Dismiss error" onclick={() => error = ''}>×</button></div>{/if}
    {#if session && task}
      <div class="session-header"><div><div class="eyebrow">WORK SESSION</div><h1>{task.title}</h1><div class="session-meta"><span class="status-dot {session.status}"></span>{session.status.replace('_', ' ')}<span>·</span><span>{session.engine_session_id ? 'CLI session linked' : 'Not linked yet'}</span><span>·</span><span>{new Date(session.created_at).toLocaleString()}</span></div></div><div class="header-actions"><label class="sr-only" for="task-status">Task status</label><select id="task-status" value={task.status} disabled={busy} onchange={(e) => changeStatus(e.currentTarget.value as Task['status'])}><option value="todo">To do</option><option value="in_progress">In progress</option><option value="review">Review</option><option value="done">Done</option></select><button class:chosen={reviewOpen} onclick={() => { reviewOpen = !reviewOpen; if (reviewOpen) void loadReview(); }}>Review changes</button></div></div>
      <div class="session-body" class:with-review={reviewOpen}>
        <section class="conversation" aria-label="Session conversation">

          {#if eventError}<div class="error-banner" role="alert">{eventError} Retrying…</div>{/if}
          <div class="timeline" bind:this={scroller} onscroll={() => { nearBottom = scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 100; if (nearBottom) newOutput = false; }}>
            {#if !timeline.length}<div class="conversation-empty"><div class="empty-symbol">↗</div><h2>A clear space to build.</h2><p>Describe the next step. Review tool requests<br />and changes before moving forward.</p></div>{/if}
            {#each timeline as item (item.id)}
              {#if item.kind === 'text' || item.kind === 'user'}
                <article class="message" class:user={item.kind === 'user'}><div class="message-label">{#if item.kind === 'text'}<img class="avatar agent-avatar" src="/logo.svg" alt="" />{/if}{item.kind === 'user' ? 'You' : 'Agent'}</div>{#if item.kind === 'user'}<div class="user-text">{String(item.payload.text ?? '')}</div>{:else}<Markdown text={String(item.payload.text ?? '')} />{/if}</article>
              {:else if item.kind === 'permission'}
                {@const requestId = String(item.payload.request_id)}
                {@const decision = decisions[selected + ':' + requestId] ?? resolved[selected + ':' + requestId]}
                <article class="permission-card"><div class="eyebrow">PERMISSION REQUEST</div><h3>{String(item.payload.tool ?? 'Tool')}</h3><pre>{pretty(item.payload.input)}</pre>{#if decision !== undefined}<p class="muted">{decision ? 'Allowed' : 'Denied'}</p>{:else}<p>This tool is waiting for your approval.</p><div class="button-row"><button class="primary" disabled={pendingApprovals.has(selected + ':' + requestId)} onclick={() => approve(requestId, true)}>Allow tool</button><button disabled={pendingApprovals.has(selected + ':' + requestId)} onclick={() => approve(requestId, false)}>Deny</button></div>{/if}</article>
              {:else if item.kind === 'tool' || item.kind === 'tool_result'}
                <details class="tool-event"><summary>{item.kind === 'tool' ? 'Tool · ' + String(item.payload.name ?? '') : 'Tool result' + (item.payload.exit_code !== undefined ? ' · exit ' + item.payload.exit_code : '')}</summary><pre>{pretty(item.kind === 'tool' ? item.payload.input : item.payload.content)}</pre></details>
              {:else if item.kind === 'error'}<div class="event-error" role="alert">{String(item.payload.message ?? 'Engine error')}</div>
              {:else if item.kind === 'system'}<div class="system-event">{String(item.payload.text ?? '')}</div>
              {:else if item.kind === 'done'}<div class="system-event">Turn complete</div>{/if}
            {/each}
            {#if active}<div class="activity" role="status"><span class="status-dot running"></span>{session.status === 'waiting_approval' ? 'Waiting for your approval' : 'Engine is working…'}</div>{/if}
          </div>
          {#if newOutput}<button class="new-output" onclick={scrollBottom}>New output ↓</button>{/if}
          <form class="composer" onsubmit={(e) => { e.preventDefault(); void send(); }}>
            <label class="sr-only" for="prompt">Message for this session</label><textarea id="prompt" placeholder="Describe what you want to work on…" value={drafts[selected] ?? ''} oninput={(e) => editDraft(e.currentTarget.value)} oncompositionstart={() => composing = true} oncompositionend={() => composing = false} onkeydown={(e) => { if (isSendShortcut(e) && !composing) { e.preventDefault(); void send(); } }} rows="3"></textarea>
            <div class="composer-toolbar">
              <details class="run-config" bind:this={config} bind:open={configOpen}>
                <summary bind:this={configButton} aria-label="Configure agent, model and reasoning" title={`${providerLabel} · ${modelLabel} · ${effortLabel}`}>
                  <span class="run-provider">{providerLabel}</span>
                  {#if engine !== 'demo'}<span class="run-model">{modelLabel}</span><span class="run-effort">{effortLabel}</span>{/if}
                  <span class="run-chevron" aria-hidden="true">⌃</span>
                </summary>
                {#if configOpen}
                  <section class="run-panel" aria-label="Run configuration">
                    <header><strong>Run configuration</strong><button type="button" class="quiet" onclick={() => closeConfig(true)}>Done</button></header>
                    <div class="run-fields">
                      <div class="run-field">
                        <label for="engine">Engine</label>
                        <select id="engine" value={engine} onchange={(e) => changeEngine(e.currentTarget.value as Engine)} disabled={active || busy}>
                          <option value="cli">Claude CLI</option>
                          <option value="claude">Claude SDK</option>
                          <option value="agy">Antigravity</option>
                          <option value="codex">Codex CLI</option>
                          <option value="provider">Custom provider</option>
                          <option value="demo">Demo</option>
                        </select>
                      </div>
                      {#if engine === 'provider'}
                        <div class="run-field">
                          <label for="provider">Provider profile</label>
                          <select id="provider" value={providerId} disabled={active || busy} onchange={(e) => changeProvider(e.currentTarget.value)} aria-describedby={selectedProvider ? 'provider-destination' : undefined}>
                            <option value="">Select a profile</option>
                            {#each providers as profile (profile.id)}<option value={profile.id}>{profile.name}{!profile.key_configured ? ' · key missing' : ''}</option>{/each}
                          </select>
                          {#if selectedProvider}<p id="provider-destination" class="run-destination"><strong>Destination</strong><span>{selectedProvider.endpoint}</span><small>You’ll confirm before sending conversation data and tool context to this provider.</small></p>{/if}
                          {#if providersError}<small class="event-error" role="alert">{providersError}</small>{/if}
                        </div>
                      {/if}
                      {#if engine !== 'demo'}
                        <div class="run-field">
                          <div class="run-field-heading"><label for="model">Model</label>{#if engine !== 'provider'}<button class="quiet" type="button" disabled={modelLoading[engine]} onclick={() => { if (engine !== 'demo') void loadModels(engine); }}>{modelLoading[engine] ? 'Loading…' : 'Refresh models'}</button>{/if}</div>
                          <select id="model" value={customModel || (model !== '' && !modelLists[engine]?.models.some((m) => m.id === model)) ? '__custom__' : model} disabled={active || busy} onchange={(e) => { customModel = e.currentTarget.value === '__custom__'; if (!customModel) changeModel(e.currentTarget.value); }}>
                            <option value="">{engine === 'provider' ? 'Default · profile model' : 'Default · engine chooses'}</option>
                            {#each modelLists[engine]?.models.filter((m) => m.id !== '') ?? [] as option (option.id)}<option value={option.id}>{option.name}</option>{/each}
                            <option value="__custom__">Custom model ID</option>
                          </select>
                          {#if customModel || (model && !modelLists[engine]?.models.some((m) => m.id === model))}
                            <label for="custom-model">Custom model ID</label><input id="custom-model" placeholder="Enter a model ID" value={model} oninput={(e) => changeModel(e.currentTarget.value)} disabled={active || busy} maxlength="128" spellcheck={false} autocapitalize="none" aria-invalid={!!modelError} />
                          {/if}
                          {#if modelLists[engine]?.error}<small class="run-help" role="status">Could not load models. Refresh or enter a custom ID.</small>{:else if engine === 'provider' && selectedProvider}<small class="run-help">Profile model: {selectedProvider.model}</small>{/if}
                          {#if modelError}<small class="event-error" role="alert">{modelError}</small>{/if}
                        </div>
                        {#if effortLevels.length}
                          <div class="run-field"><label for="effort">Reasoning</label><select id="effort" value={effort} disabled={active || busy} onchange={(e) => effort = e.currentTarget.value}><option value="">{modelInfo?.variant_effort ? 'Choose a level' : `Default${modelInfo?.default_effort ? ` · ${modelInfo.default_effort}` : ''}`}</option>{#each effortLevels as level (level)}<option value={level}>{level.charAt(0).toUpperCase() + level.slice(1)}</option>{/each}</select></div>
                        {/if}
                      {/if}
                    </div>
                  </section>
                {/if}
              </details>
              <div class="send-actions"><Quota {engine} windows={matchesLastRun ? quotaReports[selected] ?? [] : []} context={matchesLastRun ? contextReports[selected] : undefined} onInspect={engine === 'cli' && matchesLastRun && session.engine_session_id && !active && !busy && ready ? send : undefined} /><small>Ctrl + Enter</small>{#if active}<button type="button" class="stop" disabled={busy} onclick={stop}>Stop</button>{:else}<button class="primary" type="submit" disabled={busy || !(drafts[selected] ?? '').trim() || !ready || !!modelError}>{busy ? 'Sending…' : 'Send ↑'}</button>{/if}</div>
            </div>
            {#if configOpen && engine === 'agy' && agy?.installed}<small class="engine-hint">AGY is installed; authentication is unknown. Sending is enabled. If login is needed, run <code>agy</code> in your own terminal and complete its official login flow, then recheck Settings.</small>{/if}
            {#if !ready}<small class="engine-hint">{engine === 'cli' ? 'Local CLI needs installation or terminal login.' : engine === 'agy' ? 'AGY needs installation on the backend machine.' : engine === 'codex' ? 'Codex needs installation or terminal login: codex login.' : engine === 'provider' ? 'Select a configured profile and install its corresponding CLI.' : 'Optional API / SDK mode needs configuration.'} <button type="button" class="quiet" onclick={() => { void openSettings(); }}>Open settings</button> Or select Demo for a simulation.</small>{:else if configOpen && engine === 'cli' && cli?.authenticated === null}<small class="engine-hint">CLI authentication could not be verified. Sending is enabled; the CLI will decide whether login is required. Recheck in Settings.</small>{/if}
          </form>
        </section>
        {#if reviewOpen}<aside class="review-panel" aria-label="Git review"><div class="review-heading"><h2>Working tree</h2><button class="quiet" disabled={reviewLoading} onclick={loadReview}>Refresh</button><button class="quiet" aria-label="Close review" onclick={() => reviewOpen = false}>×</button></div><p class="review-warning">Raw repository diff. The baseline may include existing changes; this view does not attribute changes to this session.</p>{#if reviewLoading}<p class="muted">Reading git changes…</p>{:else if reviewError}<p class="event-error" role="alert">{reviewError}</p>{:else if review}<dl><dt>Baseline</dt><dd>{review.baseline}</dd><dt>Current</dt><dd>{review.current}</dd></dl><h3>Raw diff</h3><pre class="diff">{review.diff || 'No tracked changes reported.'}</pre><h3>Untracked files</h3>{#if review.untracked.length}<ul>{#each review.untracked as file}<li><code>{file}</code></li>{/each}</ul>{:else}<p class="muted">No untracked files reported.</p>{/if}{/if}</aside>{/if}
      </div>
    {:else}<section class="welcome"><div class="eyebrow">YOUR LOCAL COMMAND CENTER</div><h1>Good work starts<br />with a little focus.</h1><p>Projects, conversations, approvals, and changes.<br />One calm workspace. Your machine.</p><button class="primary" onclick={() => openForm(state.projects.length ? 'task' : 'project')}>{state.projects.length ? 'Create a task' : 'Add your first project'} <span>↗</span></button></section>{/if}
  </main>

  <aside class="attention" aria-label="Needs attention"><div class="section-heading"><span>Needs attention</span><span class="count">{attention.length + reviewTasks.length}</span></div><p class="muted attention-intro">The things that need a human.</p>{#each attention as s}{@const t = state.tasks.find((t) => t.id === s.task_id)}<button class="attention-card" onclick={() => choose(s.id)}><span class="attention-tag" class:failed={s.status === 'failed'}>{s.status === 'waiting_approval' ? 'Approval needed' : 'Session failed'}</span><strong>{t?.title ?? 'Session'}</strong><small>{s.status === 'failed' ? 'Open session to inspect the error' : 'Review the requested tool'}</small><span class="card-arrow">↗</span></button>{/each}{#each reviewTasks as t}<button class="attention-card" disabled={!taskSession(t.id)} onclick={() => { const id = taskSession(t.id); if (id) { choose(id); reviewOpen = true; void loadReview(); } }}><span class="attention-tag review-tag">Ready for review</span><strong>{t.title}</strong><small>Inspect the working tree</small><span class="card-arrow">↗</span></button>{/each}{#if !attention.length && !reviewTasks.length}<div class="all-clear"><span>✓</span><strong>All clear</strong><p>Approvals, failed sessions, and<br />tasks in review will appear here.</p></div>{/if}<div class="attention-footer">You stay in control.<br /><span>Review, approve, then move forward.</span></div></aside>
</div>

<dialog class="settings-dialog" bind:this={settingsDialog} aria-labelledby="settings-title" aria-describedby="settings-description" oncancel={(e) => { if (settingsSaving || providerSaving) e.preventDefault(); }} onclose={() => { apiKey = ''; profileKey = ''; }}>
  <form onsubmit={(e) => { e.preventDefault(); void saveSettings(); }}>
    <div class="dialog-heading"><h2 id="settings-title">Workspace settings</h2><button type="button" class="quiet" disabled={settingsSaving || providerSaving} aria-label="Close settings" onclick={() => settingsDialog.close()}>×</button></div>
    <p id="settings-description" class="muted">Start with your local Claude Code CLI. API / SDK mode is optional and configured separately below.</p>
    <section class="appearance-settings" aria-labelledby="appearance-title">
      <h3 id="appearance-title">Appearance</h3>
      <label for="theme">Workspace theme</label>
      <select id="theme" value={theme} onchange={(e) => theme = setTheme(e.currentTarget.value)} aria-describedby="theme-description theme-storage">
        {#each themes as option}<option value={option.id}>{option.name}</option>{/each}
      </select>
      <div class="theme-preview" aria-hidden="true">{#each activeTheme.swatches as color}<span class="theme-swatch" style:background={color}></span>{/each}<strong>{activeTheme.name}</strong></div>
      <p id="theme-description" class="muted">{activeTheme.description}</p>
      <p id="theme-storage" class="muted">Applies immediately. Remembered in this browser when storage is available.</p>
    </section>
    <section class="cli-settings" aria-labelledby="cli-title">
      <h3 id="cli-title">Local CLI · default</h3>
      <p>No API key is required by Agent Desk for this mode. The CLI manages its own authentication; this page never reads CLI credentials.</p>
      <div class="settings-status" role="status"><span class="status-dot" class:running={engineReady('cli', cli, health)}></span><strong>{cliLoading ? 'Checking local CLI…' : !cli ? 'CLI status unavailable' : !cli.installed ? 'Claude Code CLI not found' : cli.authenticated === true ? 'Local CLI ready' : cli.authenticated === false ? 'Terminal login required' : 'Installed · authentication unverified'}</strong></div>
      {#if cli?.installed}<div class="settings-logs"><span>Executable</span><code>{cli.path ?? 'Path unavailable'}</code><span>Version</span><code>{cli.version ?? 'Unknown'}</code></div>{/if}
      {#if cli?.auth_error}<p class="storage-warning">{cli.auth_error}</p>{/if}
      {#if cli?.installed && cli.authenticated === null}<p class="storage-warning">Sending is allowed, but authentication could not be verified. The CLI decides whether it can run; log in from your terminal if needed.</p>{/if}
      {#if cliError}<p class="event-error" role="alert">{cliError}</p>{/if}
      <button type="button" disabled={cliLoading} onclick={() => { void checkCli(); }}>{cliLoading ? 'Detecting…' : 'Detect / recheck CLI'}</button>
      <ol class="cli-instructions">
        <li>Install Claude Code on the backend machine using the <a href="https://code.claude.com/docs/en/setup" target="_blank" rel="noreferrer">official installation instructions</a>.</li>
        <li>Complete first login in your own terminal: <code>claude auth login</code>. Agent Desk does not provide in-app CLI authentication. Then recheck above.</li>
        <li>If the backend cannot find it, set <code>AGENT_DESK_CLAUDE_BIN=/absolute/path/to/claude</code> in the backend environment and restart Agent Desk. This must point to the executable, not a credentials file.</li>
      </ol>
      <p class="storage-warning"><strong>CLI sessions and permissions</strong>This app creates CLI sessions and resumes only sessions it manages. It cannot attach to an arbitrary currently-running terminal session. Print mode uses <code>--permission-prompts none</code>: tool actions that require approval are currently denied, not bypassed. The app's permission cards apply to AGY / ACP and API / SDK modes, not this CLI print mode. For interactive approvals, use Claude Code directly in your terminal.</p>
    </section>
    <section class="cli-settings" aria-labelledby="agy-title">
      <h3 id="agy-title">AGY / ACP · installed CLI</h3>
      <p>Uses your existing AGY installation untouched. AGY manages its own credentials and official login flow outside this app. No credential files are read or copied, and there is no in-app OAuth integration.</p>
      <div class="settings-status" role="status"><span class="status-dot" class:running={agy?.installed}></span><strong>{agyLoading ? 'Checking AGY…' : !agy ? 'AGY status unavailable' : agy.installed ? 'Installed · authentication unknown' : 'AGY not found'}</strong></div>
      {#if agy?.installed}<div class="settings-logs"><span>Executable</span><code>{agy.path ?? 'Path unavailable'}</code><span>Version</span><code>{agy.version ?? 'Unknown'}</code></div><p class="storage-warning">Sending is enabled when installed. AGY will report whether login is needed; Agent Desk does not claim that authentication was verified.</p>{/if}
      {#if agyError}<p class="event-error" role="alert">{agyError}</p>{/if}
      {#if agy?.auth_error}<p class="storage-warning">AGY authentication could not be checked. Run AGY in your terminal for its official status and login flow.</p>{/if}
      <button type="button" disabled={agyLoading} onclick={() => { void checkAgy(); }}>{agyLoading ? 'Detecting…' : 'Detect / recheck AGY'}</button>
      <ol class="cli-instructions"><li>Install AGY on the backend machine if it is not already installed.</li><li>Run <code>agy</code> in your own terminal and complete its official login flow. Then recheck above.</li></ol>
      <p class="storage-warning">AGY uses ACP for real tool permission requests. Review its Allow / Deny cards in the session; this is separate from Claude CLI print mode, where approval-requiring actions are denied.</p>
    </section>
    <section class="cli-settings" aria-labelledby="codex-title">
      <h3 id="codex-title">Local Codex CLI</h3>
      <p>Uses your installed Codex CLI untouched. Install it on the backend machine, then run <code>codex login</code> in your own terminal. Codex manages its own login; Agent Desk never reads or copies login tokens.</p>
      <div class="settings-status" role="status"><span class="status-dot" class:running={engineReady('codex', null, null, null, codex)}></span><strong>{codexLoading ? 'Checking Codex…' : !codex ? 'Codex status unavailable' : !codex.installed ? 'Codex not found' : codex.authenticated === false ? 'Terminal login required' : codex.authenticated === true ? 'Codex ready' : 'Installed · authentication unknown'}</strong></div>
      {#if codex?.installed}<div class="settings-logs"><span>Executable</span><code>{codex.path ?? 'Path unavailable'}</code><span>Version</span><code>{codex.version ?? 'Unknown'}</code></div>{/if}
      {#if codex?.installed && codex.authenticated === null}<p class="storage-warning">Sending is allowed when authentication is unknown. Codex decides whether login is needed; run <code>codex login</code> if requested.</p>{/if}
      {#if codexError}<p class="event-error" role="alert">{codexError}</p>{/if}
      <button type="button" disabled={codexLoading} onclick={() => { void checkCodex(); }}>Detect / recheck Codex</button>
    </section>
    <section class="api-settings" aria-labelledby="api-title">
    <h3 id="api-title">API / SDK · optional</h3>
    <p class="muted">Use an Anthropic API key only if you choose API / SDK mode. Desktop keys are saved by your system keyring using Secret Service. Docker credentials are configured on the backend, not in the browser.</p>
    {#if settingsLoading}<p class="muted" role="status">Loading engine settings…</p>{/if}
    {#if settings}
      <div class="settings-status"><span class="status-dot" class:running={health?.engine_available}></span><strong>{health?.engine_available ? 'API / SDK is ready' : 'API / SDK needs setup'}</strong><span>{settings.api_key_configured ? 'API key configured' : 'No API key configured'}</span></div>
      {#if !settings.bridge_installed}<p class="event-error">The Claude engine bridge is missing from this installation. An API key alone will not enable Claude. Repair or reinstall Agent Desk.</p>{/if}
    {/if}
    {#if settings?.credential_store === 'environment'}
      <div id="key-storage-help" class="storage-warning"><strong>Environment / Docker mode</strong>Configure <code>ANTHROPIC_API_KEY</code> or <code>ANTHROPIC_API_KEY_FILE=/run/secrets/anthropic_api_key</code> on the backend. To remove a key, update that environment variable or secret file and restart the backend. Keys cannot be saved or removed here; do not enter them in the browser.</div>
    {:else}
      <label for="api-key">Anthropic API key</label>
      <input id="api-key" name="api-key" type="password" bind:value={apiKey} autocomplete="off" autocapitalize="none" spellcheck={false} aria-describedby="key-storage-help key-help" placeholder="Enter your API key" disabled={settingsSaving || settingsLoading || !canManageCredentials(settings)} />
      <p id="key-storage-help" class="muted settings-help">Saved by your desktop system keyring through Secret Service. Your keyring may prompt you to unlock it. There is no plaintext-file fallback.</p>
      {#if settings && !settings.keyring_available}<p class="storage-warning" role="status"><strong>System keyring unavailable</strong>Unlock or enable your desktop Secret Service and reopen settings. Saving, removing and migrating keys are disabled until the keyring is available.</p>{/if}
    {/if}
    <p id="key-help" class="muted settings-help">Saved credentials are never returned to this page or stored in browser storage. API usage is billed to your Anthropic account.</p>
    {#if settings?.legacy_key_file}
      <div class="storage-warning" role="status"><strong>Legacy plaintext key file detected</strong>An old plaintext key file is still present. It is not migrated automatically. Migration copies the key to your system keyring and removes the old file only after success. If migration fails, the old file is preserved.
        {#if canMigrateCredentials(settings)}<button type="button" disabled={settingsSaving || settingsLoading} onclick={() => { void migrateSettings(); }}>Migrate legacy key to keyring</button>{:else}<p>Migration requires desktop keyring mode with an available system keyring.</p>{/if}
      </div>
    {/if}
    {#if settings}<div class="settings-logs"><span>Diagnostic logs</span><code>{settings.log_directory}</code></div>{/if}
    {#if settingsError}<p class="event-error" role="alert">{settingsError}</p>{#if !settings}<button type="button" disabled={settingsLoading || settingsSaving} onclick={() => { void loadSettings(); }}>Retry connection</button>{/if}{/if}
    {#if settingsNotice}<p class="settings-success" role="status">{settingsNotice}</p>{/if}
    </section>
    <div class="dialog-actions settings-actions">{#if settings?.credential_store !== 'environment'}<button type="button" disabled={settingsSaving || settingsLoading || !canManageCredentials(settings)} onclick={() => { void saveSettings(true); }}>Remove keyring key</button>{/if}<button type="button" disabled={settingsSaving} onclick={() => settingsDialog.close()}>Done</button>{#if settings?.credential_store !== 'environment'}<button class="primary" type="submit" disabled={settingsSaving || settingsLoading || !canManageCredentials(settings) || !apiKey.trim()}>{settingsSaving ? 'Updating…' : 'Save key'}</button>{/if}</div>
  </form>
  <section class="api-settings" aria-labelledby="providers-title">
    <h3 id="providers-title">Custom providers</h3>
    <p>Choose the CLI and matching protocol: Claude CLI for an Anthropic-compatible gateway, or Codex for OpenAI Responses (not Chat Completions). Keys are stored in the system keyring; profile metadata contains no keys. Saving a profile does not connect, fetch models, or send its key to the provider.</p>
    {#if !canManageCredentials(settings)}<p class="storage-warning" role="status">{settings?.credential_store === 'environment' ? 'Desktop-only profile persistence: provider changes are unavailable in environment / Docker mode.' : 'System keyring unavailable or settings not loaded. Provider changes are disabled; unlock or enable Secret Service and reopen settings. There is no plaintext fallback.'}</p>{/if}
    {#each providers as profile}<div class="storage-warning"><strong>{profile.name}</strong><span>{profile.endpoint}</span><br />Model: <code>{profile.model}</code> · {profile.key_configured ? 'Key configured' : 'Key missing'}<div class="button-row"><button type="button" disabled={providerSaving} onclick={() => editProvider(profile)}>Edit</button><button type="button" disabled={providerSaving || !canManageCredentials(settings)} onclick={() => { removeProfile = profile; removeDialog.showModal(); }}>Remove</button></div></div>{/each}
    <button type="button" disabled={providerSaving} onclick={() => { void loadProviders(); }}>Refresh profiles</button>
    <form onsubmit={(e) => { e.preventDefault(); void saveProvider(); }}>
      <h4>{profileId ? 'Edit provider' : 'New provider'}</h4>
      <fieldset disabled={providerSaving || !canManageCredentials(settings)}>
        <label for="provider-name">Name</label><input id="provider-name" bind:value={profileName} required autocomplete="off" />
        <label for="provider-runtime">CLI runtime</label><select id="provider-runtime" bind:value={profileRuntime} disabled={!!profileId}><option value="claude_cli">Claude CLI · Anthropic gateway</option><option value="codex">Codex · OpenAI Responses</option></select>
        <label for="provider-endpoint">Endpoint URL</label><input id="provider-endpoint" readonly={!!profileId} type="url" bind:value={profileEndpoint} oninput={() => profileConfirmed = false} required spellcheck={false} autocomplete="off" placeholder="https://provider.example/v1" />
        <p class="muted settings-help">HTTPS for remote servers, or HTTP only on loopback. No query string, fragment, or embedded credentials. The backend validates the URL.</p>
        {#if profileEndpoint && !validProviderEndpoint(profileEndpoint)}<p class="event-error">Enter a valid HTTPS or loopback HTTP endpoint without credentials, query, or fragment.</p>{/if}
        <label for="provider-model">Default model ID</label><input id="provider-model" bind:value={profileModel} required maxlength="128" spellcheck={false} autocomplete="off" />
        {#if profileRuntime === 'claude_cli'}
          <label for="provider-subagent">Subagent model override (optional)</label><input id="provider-subagent" bind:value={profileSubagent} maxlength="128" spellcheck={false} autocomplete="off" />
          <label for="provider-context">Context assumption in tokens (optional)</label><input id="provider-context" type="number" min="1" max="2000000" step="1" bind:value={profileContext} placeholder="1000000" />
          <p class="muted settings-help">The context setting does not increase the gateway's actual limit. This gateway mode disables project tools, hooks and slash commands; use the regular CLI mode for tool-enabled sessions.</p>
        {/if}
        <label for="provider-key">API key{profileId ? ' · leave blank to preserve the saved key' : ' · required for a new profile'}</label><input id="provider-key" type="password" bind:value={profileKey} required={!profileId} autocomplete="off" autocapitalize="none" spellcheck={false} />
        <p class="storage-warning">Conversation destination: <strong>{profileEndpoint || '(enter an endpoint)'}</strong>. When you explicitly send, your conversation, tool context, and configured key will be sent to this provider. Nothing is sent to it while editing or saving.</p>
        <label><input type="checkbox" bind:checked={profileConfirmed} /> I confirm this destination and understand conversation data will be sent to this URL when I send.</label>
      </fieldset>
      <div class="dialog-actions">{#if profileId}<button type="button" disabled={providerSaving} onclick={() => editProvider(null)}>Cancel edit / new profile</button>{/if}<button class="primary" disabled={providerSaving || !canManageCredentials(settings) || !profileValid}>{providerSaving ? 'Updating…' : 'Save provider'}</button></div>
    </form>
    {#if providersError}<p class="event-error" role="alert">{providersError}</p>{/if}
    {#if providerNotice}<p class="settings-success" role="status">{providerNotice}</p>{/if}
  </section>
</dialog>

<dialog bind:this={removeDialog} aria-labelledby="remove-provider-title" oncancel={(e) => { if (providerSaving) e.preventDefault(); }}><h2 id="remove-provider-title">Remove provider?</h2><p>Remove {removeProfile?.name} and its saved key from the system keyring?</p><p>{removeProfile?.endpoint}</p><div class="dialog-actions"><button disabled={providerSaving} onclick={() => removeDialog.close()}>Cancel</button><button class="primary" disabled={providerSaving} onclick={() => { void deleteProvider(); }}>Remove provider</button></div></dialog>

{#snippet itemActions(kind: ItemKind, id: string, name: string, path = '')}
  <details class="workspace-actions">
    <summary aria-label={`Manage ${kind} ${name}`} title={`Manage ${kind}`}>⋯</summary>
    <div class="workspace-action-buttons">
      {#if kind === 'task'}<button type="button" class="quiet" disabled={formBusy} onclick={(event) => { event.currentTarget.closest('details')?.removeAttribute('open'); void addSession(id); }}>New session</button>{/if}
      <button type="button" class="quiet" onclick={(event) => { event.currentTarget.closest('details')?.removeAttribute('open'); openForm(kind, id, name, path); }}>Edit</button>
      <button type="button" class="quiet workspace-delete" onclick={(event) => { event.currentTarget.closest('details')?.removeAttribute('open'); openForm(kind, id, name, path, true); }}>Delete</button>
    </div>
  </details>
{/snippet}

<dialog bind:this={dialog} aria-labelledby="workspace-dialog-title" oncancel={(e) => { if (formBusy) e.preventDefault(); }}>
  <form onsubmit={submitForm}>
    <div class="dialog-heading"><h2 id="workspace-dialog-title">{formTitle}</h2><button type="button" class="quiet" disabled={formBusy} aria-label="Close dialog" onclick={() => dialog.close()}>×</button></div>
    {#if deleting}
      <p>Delete <strong>{workspaceName}</strong>{formKind !== 'session' ? ' and its sessions' : ''}? This removes the conversation history and drafts from Agent Desk. Project files and native CLI sessions are not deleted.</p>
    {:else if editingId}
      <label for="workspace-name">{formKind === 'task' ? 'Task title' : 'Name'}</label><input id="workspace-name" bind:value={workspaceName} required maxlength="200" disabled={formBusy} />
      {#if formKind === 'project'}
        <label for="project-path">Project path</label><input id="project-path" bind:value={projectPath} required disabled={formBusy} />
        <p class="muted">Projects with conversation history keep their original directory. Add a new project to work in a different directory.</p>
      {/if}
    {:else if formKind === 'project'}
      <label for="project-path">Project path</label><input id="project-path" bind:value={projectPath} required placeholder="/path/to/your/project" disabled={formBusy} />
    {:else}
      <label for="task-project">Project</label><select id="task-project" bind:value={projectId} required disabled={formBusy}>{#each state.projects as p}<option value={p.id}>{p.name}</option>{/each}</select>
      <label for="task-title">Task title</label><input id="task-title" bind:value={taskTitle} required maxlength="200" disabled={formBusy} />
    {/if}
    {#if formError}<p class="event-error" role="alert">{formError}</p>{/if}
    <div class="dialog-actions"><button type="button" disabled={formBusy} onclick={() => dialog.close()}>Cancel</button><button class:primary={!deleting} class:workspace-delete={deleting} disabled={formBusy || (!deleting && (editingId ? !workspaceName.trim() || (formKind === 'project' && !projectPath.trim()) : formKind === 'project' ? !projectPath.trim() : !taskTitle.trim() || !projectId))}>{formBusy ? 'Please wait…' : deleting ? `Delete ${formKind}` : editingId ? 'Save changes' : formKind === 'project' ? 'Add project' : 'Create task'}</button></div>
  </form>
</dialog>
