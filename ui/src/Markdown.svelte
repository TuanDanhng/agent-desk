<script lang="ts">
  import { markdownBlocks } from './lib/logic.mjs';
  export let text = '';
  let copied = -1;
  let copyError = '';
  async function copy(value: string, index: number) {
    try { await navigator.clipboard.writeText(value); copied = index; copyError = ''; }
    catch { copyError = 'Copy unavailable. Select the code to copy it manually.'; }
  }
</script>
<div class="markdown">
  {#each markdownBlocks(text) as block, index}
    {#if block.code}
      <div class="code-block"><div class="code-heading"><span>{block.language || 'code'}</span><button class="quiet" onclick={() => copy(block.text, index)}>{copied === index ? 'Copied' : 'Copy'}</button></div><pre><code>{block.text}</code></pre></div>
    {:else}<div class="prose">{block.text}</div>{/if}
  {/each}
  {#if copyError}<small role="status">{copyError}</small>{/if}
</div>
