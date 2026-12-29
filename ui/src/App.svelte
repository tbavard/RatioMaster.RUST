<script lang="ts">
  import { onMount } from "svelte";
  import DialogHost from "./components/DialogHost.svelte";
  import Icon from "./components/Icon.svelte";
  import { api } from "./lib/api";
  import type { Filter } from "./lib/filters";
  import { type Page, app, initialize, torrents, ui } from "./lib/store.svelte";
  import About from "./pages/About.svelte";
  import Log from "./pages/Log.svelte";
  import Settings from "./pages/Settings.svelte";
  import Torrents from "./pages/Torrents.svelte";

  let width = $state(window.innerWidth);
  let paneOpen = $state(true);
  const compact = $derived(width < 1100 || !paneOpen);

  onMount(() => {
    initialize();
    const resize = () => (width = window.innerWidth);
    window.addEventListener("resize", resize);
    return () => window.removeEventListener("resize", resize);
  });

  const filters: { filter: Filter; label: string; count: () => number }[] = [
    { filter: "active", label: "Active", count: () => torrents.totals?.active ?? 0 },
    { filter: "errors", label: "Errors", count: () => torrents.totals?.errors ?? 0 },
    { filter: "stopped", label: "Stopped", count: () => torrents.totals?.stopped ?? 0 },
  ];

  function show(page: Page, filter?: Filter) {
    ui.page = page;
    if (filter) ui.filter = filter;
  }

  const isFilter = (filter: Filter) => ui.page === "torrents" && ui.filter === filter;
</script>

<div class={["shell", { compact: compact }]}>
  <nav class="pane" aria-label="Navigation">
    <button class="nav toggle" aria-label="Toggle the navigation pane" onclick={() => (paneOpen = !paneOpen)}>
      <Icon name="menu" />
    </button>
    {#if !compact}<div class="header">Torrents</div>{/if}
    <button class={["nav", { selected: isFilter("all") }]} title="All" onclick={() => show("torrents", "all")}>
      <Icon name="download" />
      {#if !compact}<span class="label">All</span><span class="count">{torrents.totals?.all ?? 0}</span>{/if}
    </button>
    {#each filters as item (item.filter)}
      <button class={["nav", { selected: isFilter(item.filter) }]} title={item.label} onclick={() => show("torrents", item.filter)}>
        <span class="dot-box"><span class="dot {item.filter}"></span></span>
        {#if !compact}<span class="label">{item.label}</span><span class="count">{item.count()}</span>{/if}
      </button>
    {/each}
    <div class="divider"></div>
    <button class={["nav", { selected: ui.page === "log" }]} title="Log" onclick={() => show("log")}>
      <Icon name="list" />
      {#if !compact}<span class="label">Log</span>{/if}
    </button>
    <div class="spacer"></div>
    <button class={["nav", { selected: ui.page === "about" }]} title="About" onclick={() => show("about")}>
      <Icon name="help" />
      {#if !compact}<span class="label">About</span>{/if}
    </button>
    <button class={["nav", { selected: ui.page === "settings" }]} title="Settings" onclick={() => show("settings")}>
      <Icon name="settings" />
      {#if !compact}<span class="label">Settings</span>{/if}
    </button>
  </nav>

  <main class="content">
    {#if app.update?.open}
      <div class={["infobar", { error: app.update.error }]} role="status">
        <div class="bar-text">
          <strong>{app.update.title}</strong>
          <span>{app.update.message}</span>
        </div>
        {#if app.update.busy}
          <div class="progress"><div style:width="{app.update.progress}%"></div></div>
        {/if}
        <div class="bar-actions">
          {#if app.update.canCancel}
            <button class="btn" aria-label="Cancel the download" onclick={() => api.cancelUpdate()}>Cancel</button>
          {/if}
          {#if app.update.showActions}
            {#if app.update.canInstall}
              <button class="btn accent" onclick={() => api.installUpdate()}>Install and restart</button>
            {/if}
            <button class="btn" onclick={() => api.openReleaseNotes()}>Release notes</button>
            <button class="btn" onclick={() => api.skipUpdate()}>Skip this version</button>
          {/if}
          {#if !app.update.busy}
            <button class="btn subtle icon" aria-label="Close" onclick={() => api.dismissUpdate()}><Icon name="clear" size={12} /></button>
          {/if}
        </div>
      </div>
    {/if}
    {#if app.ready}
      <div class={["page", { hidden: ui.page !== "torrents" }]}><Torrents {width} /></div>
      <div class={["page", { hidden: ui.page !== "log" }]}><Log /></div>
      {#if ui.page === "settings"}<div class="page"><Settings /></div>{/if}
      {#if ui.page === "about"}<div class="page"><About /></div>{/if}
    {/if}
  </main>
</div>

{#if app.dropping}
  <div class="drop">Add torrents</div>
{/if}

{#if app.closing}
  <div class="closing">
    <div class="card closing-panel">
      <div class="ring"></div>
      <div>Stopping the torrents...</div>
      <div class="caption secondary">The trackers are told that RatioMaster.RUST leaves.</div>
    </div>
  </div>
{/if}

<DialogHost />

<style>
  .shell {
    display: grid;
    grid-template-columns: 220px 1fr;
    height: 100%;
    background: var(--bg-pane);
  }
  .shell.compact {
    grid-template-columns: 48px 1fr;
  }
  .pane {
    display: flex;
    flex-direction: column;
    padding: 4px 4px 4px;
    gap: 2px;
    overflow: hidden;
  }
  .nav {
    position: relative;
    display: flex;
    align-items: center;
    gap: 14px;
    height: 36px;
    padding: 0 12px;
    border: none;
    border-radius: var(--radius);
    background: transparent;
    text-align: left;
    flex: none;
  }
  .nav:hover {
    background: var(--subtle-hover);
  }
  .nav.selected {
    background: var(--subtle-hover);
  }
  .nav.selected::before {
    content: "";
    position: absolute;
    left: 0;
    top: 10px;
    bottom: 10px;
    width: 3px;
    border-radius: 2px;
    background: var(--accent-fill);
  }
  .label {
    flex: 1;
  }
  .count {
    color: var(--text-2);
    font-variant-numeric: tabular-nums;
    margin-right: 6px;
  }
  .header {
    padding: 8px 12px 4px;
    font-weight: 600;
  }
  .dot-box {
    width: 16px;
    display: inline-flex;
    justify-content: center;
  }
  .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
  }
  .dot.active {
    background: var(--success);
  }
  .dot.errors {
    background: var(--critical);
  }
  .dot.stopped {
    background: var(--neutral);
  }
  .divider {
    height: 1px;
    margin: 6px -4px;
    background: var(--divider);
  }
  .spacer {
    flex: 1;
  }
  .content {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    background: var(--bg);
    border-top-left-radius: 8px;
    border: 1px solid var(--card-stroke);
    border-right: none;
    border-bottom: none;
    margin-top: 0;
  }
  .page {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .hidden {
    display: none;
  }
  .infobar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 16px;
    margin: 12px 12px 0;
    padding: 10px 12px;
    border-radius: var(--radius);
    border: 1px solid var(--card-stroke);
    background: var(--card);
  }
  .infobar.error {
    background: var(--critical-bg);
  }
  .bar-text {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 12px;
    flex: 1 1 320px;
  }
  .bar-actions {
    display: flex;
    gap: 8px;
  }
  .progress {
    flex-basis: 100%;
    height: 3px;
    border-radius: 2px;
    background: var(--divider);
    overflow: hidden;
  }
  .progress div {
    height: 100%;
    background: var(--accent-fill);
  }
  .drop {
    position: fixed;
    inset: 12px;
    z-index: 30;
    display: flex;
    align-items: center;
    justify-content: center;
    border: 2px dashed var(--accent-fill);
    border-radius: var(--radius-card);
    background: color-mix(in srgb, var(--accent) 12%, transparent);
    font-size: 20px;
    pointer-events: none;
  }
  .closing {
    position: fixed;
    inset: 0;
    z-index: 60;
    display: flex;
    align-items: center;
    justify-content: center;
    background: var(--smoke);
  }
  .closing-panel {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    padding: 24px 32px;
    background: var(--flyout);
  }
  .ring {
    width: 32px;
    height: 32px;
    border: 3px solid var(--divider);
    border-top-color: var(--accent-fill);
    border-radius: 50%;
    animation: spin 0.9s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
