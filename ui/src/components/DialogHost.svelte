<script lang="ts">
  import { closeDialog, dialogs } from "../lib/dialogs.svelte";

  const current = $derived(dialogs.queue[0]);
  let cancel: HTMLButtonElement | undefined = $state();

  $effect(() => {
    if (current) cancel?.focus();
  });

  function onkeydown(event: KeyboardEvent) {
    if (!current) return;
    if (event.key === "Escape") closeDialog(false);
  }
</script>

<svelte:window {onkeydown} />

{#if current}
  <div class="smoke">
    <div class="dialog" role="dialog" aria-modal="true" aria-labelledby="dialog-title">
      <div class="content">
        <h2 id="dialog-title">{current.title}</h2>
        <p>{current.message}</p>
      </div>
      <div class="buttons">
        {#if current.confirmText}
          <button class="btn accent" onclick={() => closeDialog(true)}>{current.confirmText}</button>
          <button class="btn" bind:this={cancel} onclick={() => closeDialog(false)}>Cancel</button>
        {:else}
          <button class="btn" bind:this={cancel} onclick={() => closeDialog(false)}>Close</button>
        {/if}
      </div>
    </div>
  </div>
{/if}

<style>
  .smoke {
    position: fixed;
    inset: 0;
    z-index: 50;
    display: flex;
    align-items: center;
    justify-content: center;
    background: var(--smoke);
  }
  .dialog {
    width: min(480px, calc(100% - 48px));
    background: var(--flyout);
    border: 1px solid var(--card-stroke);
    border-radius: var(--radius-card);
    box-shadow: var(--shadow);
    overflow: hidden;
  }
  .content {
    padding: 24px;
  }
  h2 {
    font-size: 20px;
    line-height: 28px;
    margin-bottom: 12px;
  }
  p {
    margin: 0;
    white-space: pre-wrap;
    user-select: text;
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    padding: 24px;
    background: var(--bg);
    border-top: 1px solid var(--divider);
  }
  .buttons .btn {
    min-width: 120px;
  }
</style>
