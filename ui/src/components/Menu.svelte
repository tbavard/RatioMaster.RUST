<script lang="ts" module>
  export interface MenuItem {
    label?: string;
    shortcut?: string;
    disabled?: boolean;
    separator?: boolean;
    action?: () => void;
    items?: MenuItem[];
  }
</script>

<script lang="ts">
  import Icon from "./Icon.svelte";

  let { items, x, y, onclose }: { items: MenuItem[]; x: number; y: number; onclose: () => void } = $props();
  let menu: HTMLDivElement | undefined = $state();
  let openSub: number | null = $state(null);
  let position = $state({ left: 0, top: 0 });

  $effect(() => {
    if (!menu) return;
    const rect = menu.getBoundingClientRect();
    position = {
      left: Math.max(4, Math.min(x, window.innerWidth - rect.width - 4)),
      top: Math.max(4, Math.min(y, window.innerHeight - rect.height - 4)),
    };
    menu.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus();
  });

  function run(item: MenuItem) {
    if (item.disabled || !item.action) return;
    onclose();
    item.action();
  }

  function onkeydown(event: KeyboardEvent) {
    if (event.key === "Escape") onclose();
  }
</script>

<svelte:window {onkeydown} />

<div class="backdrop" role="presentation" onpointerdown={onclose} oncontextmenu={(e) => { e.preventDefault(); onclose(); }}></div>
<div class="menu" role="menu" tabindex="-1" bind:this={menu} style:left="{position.left}px" style:top="{position.top}px">
  {#each items as item, index (index)}
    {#if item.separator}
      <div class="separator" role="separator"></div>
    {:else if item.items}
      <div class="sub" role="none" onpointerenter={() => (openSub = index)} onpointerleave={() => (openSub = null)}>
        <button role="menuitem" aria-haspopup="menu" disabled={item.disabled} onclick={() => (openSub = index)}>
          <span>{item.label}</span>
          <Icon name="chevronRight" size={12} />
        </button>
        {#if openSub === index}
          <div class="menu nested" role="menu">
            {#each item.items as child, childIndex (childIndex)}
              <button role="menuitem" disabled={child.disabled} onclick={() => run(child)}>
                <span>{child.label}</span>
              </button>
            {/each}
          </div>
        {/if}
      </div>
    {:else}
      <button role="menuitem" disabled={item.disabled} onclick={() => run(item)}>
        <span>{item.label}</span>
        {#if item.shortcut}<span class="shortcut">{item.shortcut}</span>{/if}
      </button>
    {/if}
  {/each}
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 40;
  }
  .menu {
    position: fixed;
    z-index: 41;
    min-width: 160px;
    padding: 2px 0;
    background: var(--flyout);
    border: 1px solid var(--card-stroke);
    border-radius: var(--radius-card);
    box-shadow: var(--shadow);
  }
  .nested {
    position: absolute;
    left: calc(100% - 4px);
    top: -3px;
  }
  .sub {
    position: relative;
  }
  button {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 24px;
    width: calc(100% - 8px);
    margin: 2px 4px;
    padding: 5px 12px 6px 10px;
    border: none;
    border-radius: var(--radius);
    background: transparent;
    font-size: 13px;
    text-align: left;
  }
  button:hover:not(:disabled),
  button:focus-visible {
    background: var(--subtle-hover);
    outline: none;
  }
  button:disabled {
    color: var(--text-disabled);
  }
  .shortcut {
    color: var(--text-3);
    font-size: 12px;
  }
  .separator {
    height: 1px;
    margin: 4px 0;
    background: var(--divider);
  }
</style>
