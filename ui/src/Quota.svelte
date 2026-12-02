<script lang="ts">
  import { api } from './lib/api';
  import type { Engine, QuotaWindow, ContextUsage } from './lib/types';

  export let engine: Engine;
  export let windows: QuotaWindow[] = [];
  export let context: ContextUsage | undefined = undefined;
  export let onInspect: ((command: "/usage" | "/context") => void) | undefined = undefined;
  let codex: QuotaWindow[] = [];
  let loading = false;
  let failed = false;
  $: current = engine === 'codex' ? codex : engine === 'cli' || engine === 'claude' ? windows : [];
  $: remaining = current.length ? Math.min(...current.map((entry) => entry.remaining)) : null;

  async function refresh() {
    if (loading) return;
    loading = true;
    failed = false;
    try { codex = await api.codexQuota(); }
    catch { codex = []; failed = true; }
    finally { loading = false; }
  }

  function resetLabel(value: QuotaWindow['resets_at']) {
    if (value === null) return '';
    const date = new Date(typeof value === 'number' ? value * 1000 : value);
    return Number.isNaN(date.getTime()) ? '' : `Resets ${date.toLocaleString()}`;
  }
</script>

{#if engine !== 'demo'}
  <details class="quota" ontoggle={(event) => { if (event.currentTarget.open && engine === 'codex') void refresh(); }}>
    <summary aria-label={remaining === null ? 'Quota: no data' : `Quota: ${Math.floor(remaining)}% remaining in the tightest reported window`}>
      <svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true">
        <circle class="quota-track" cx="12" cy="12" r="9" fill="none" stroke-width="2.5" />
        {#if remaining !== null}<circle class="quota-fill" cx="12" cy="12" r="9" fill="none" stroke-width="2.5" pathLength="100" stroke-dasharray={`${remaining} 100`} transform="rotate(-90 12 12)" />{/if}
      </svg>
      <span>{remaining === null ? '—' : `${Math.floor(remaining)}%`}</span>
    </summary>
    <div class="quota-panel">
      <strong>Quota remaining</strong>
      {#if loading}<p role="status">Checking Codex limits…</p>
      {:else if current.length}
        <ul>{#each current as window}<li><span>{window.label}</span><strong>{Math.floor(window.remaining)}%</strong>{#if resetLabel(window.resets_at)}<small>{resetLabel(window.resets_at)}</small>{/if}</li>{/each}</ul>
      {:else if engine === 'cli' || engine === 'claude'}
        <p>No quota reported for this session. Use <code>/usage</code> in Claude Code to check plan usage.</p>
      {:else if engine === 'codex'}<p>{failed ? 'Could not read Codex limits. Check your CLI login and try again.' : 'Codex did not report any percentage-based limits.'}</p>
      {:else}<p>This engine does not report remaining quota to Agent Desk. Check your provider’s usage page.</p>{/if}
      {#if context}
        <p><strong>Session context</strong><br />{context.used.toLocaleString()} / {context.limit.toLocaleString()} tokens</p>
        <small>Last reported by Claude Code. This is not account quota.</small>
      {/if}
      {#if onInspect}<div class="button-row"><button type="button" onclick={() => onInspect?.('/usage')}>Check usage</button><button type="button" onclick={() => onInspect?.('/context')}>Check context</button></div>{/if}
      {#if engine === 'codex'}<button class="quiet" type="button" disabled={loading} onclick={refresh}>Refresh</button>{:else if current.length}<small>Last reported for this session; not a live balance.</small>{/if}
    </div>
  </details>
{/if}
