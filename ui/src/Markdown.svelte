<script lang="ts">
  import { renderMarkdown } from './lib/markdown.mjs';
  import './markdown.css';

  export let text = '';
  $: rendered = renderMarkdown(text);

  // Only renderer-owned buttons can request a copy. The value comes from the
  // parser, not HTML attributes or selection (which can alter whitespace).
  function codeButtons(container: HTMLElement) {
    const onClick = async (event: MouseEvent) => {
      if (!(event.target instanceof Element)) return;
      const button = event.target.closest<HTMLButtonElement>('button[data-copy-code]');
      if (!button || !container.contains(button)) return;
      const value = rendered.code[Number(button.dataset.copyCode)];
      const status = button.closest('.code-block')?.querySelector('.markdown-copy-status');
      if (value === undefined || !status) return;
      status.textContent = '';
      let message: string;
      try {
        await navigator.clipboard.writeText(value);
        message = 'Code copied to the clipboard.';
      } catch {
        message = 'Clipboard unavailable. Select the code to copy it manually.';
      }
      if (container.contains(button)) status.textContent = message;
    };
    container.addEventListener('click', onClick);
    return { destroy: () => container.removeEventListener('click', onClick) };
  }
</script>

<div class="markdown" use:codeButtons>{@html rendered.html}</div>
