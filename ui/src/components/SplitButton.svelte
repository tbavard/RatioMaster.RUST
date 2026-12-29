<script lang="ts">
  import type { Snippet } from "svelte";
  import type { IconName } from "../lib/icons";
  import Icon from "./Icon.svelte";
  import Menu, { type MenuItem } from "./Menu.svelte";

  let {
    icon,
    label,
    disabled = false,
    onclick,
    items,
    children,
  }: { icon: IconName; label: string; disabled?: boolean; onclick: () => void; items: MenuItem[]; children?: Snippet } = $props();

  let menu: { x: number; y: number } | null = $state(null);
  let root: HTMLDivElement | undefined = $state();

  function openMenu() {
    if (!root) return;
    const rect = root.getBoundingClientRect();
    menu = { x: rect.left, y: rect.bottom + 4 };
  }
</script>

<div class="split" bind:this={root}>
  <button class="main" {disabled} title={label} aria-label={label} {onclick}>
    <Icon name={icon} />
    {@render children?.()}
  </button>
  <button class="arrow" aria-label="More options for {label}" onclick={openMenu}>
    <Icon name="chevron" size={12} />
  </button>
</div>
{#if menu}
  <Menu {items} x={menu.x} y={menu.y} onclose={() => (menu = null)} />
{/if}

<style>
  .split {
    display: inline-flex;
    border: 1px solid var(--control-stroke);
    border-radius: var(--radius);
    background: var(--control);
  }
  button {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-height: 30px;
    border: none;
    background: transparent;
    padding: 5px 10px;
  }
  button:hover:not(:disabled) {
    background: var(--control-hover);
  }
  button:disabled {
    color: var(--text-disabled);
  }
  .main {
    border-radius: var(--radius) 0 0 var(--radius);
    font-size: 13px;
    font-variant-numeric: tabular-nums;
  }
  .arrow {
    border-left: 1px solid var(--control-stroke);
    border-radius: 0 var(--radius) var(--radius) 0;
    padding: 5px 7px;
  }
</style>
