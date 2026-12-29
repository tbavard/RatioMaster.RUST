<script lang="ts">
  import Icon from "../components/Icon.svelte";
  import Menu, { type MenuItem } from "../components/Menu.svelte";
  import SplitButton from "../components/SplitButton.svelte";
  import StatusDot from "../components/StatusDot.svelte";
  import { api } from "../lib/api";
  import type { TorrentView } from "../lib/bindings/TorrentView";
  import { confirmDialog } from "../lib/dialogs.svelte";
  import { matchesTorrent } from "../lib/filters";
  import { afterAdd, torrents, ui } from "../lib/store.svelte";
  import TorrentDetails from "./TorrentDetails.svelte";

  let { width }: { width: number } = $props();
  const narrow = $derived(width < 900);

  let search: HTMLInputElement | undefined = $state();
  let context: { x: number; y: number } | null = $state(null);

  const all = $derived(torrents.order.map((id) => torrents.byId[id]).filter(Boolean) as TorrentView[]);
  const visible = $derived(all.filter((v) => matchesTorrent(v.name, v.status, ui.filter, ui.search)));
  const selected = $derived(visible.find((v) => v.id === ui.selectedId) ?? null);

  $effect(() => {
    if (!visible.some((v) => v.id === ui.selectedId)) ui.selectedId = visible[0]?.id ?? null;
  });

  async function add() {
    await afterAdd(await api.addDialog());
  }

  async function removeSelected() {
    if (!selected) return;
    const message = selected.isRunning
      ? `${selected.name} is running. It will be stopped and removed from the list.`
      : `${selected.name} will be removed from the list.`;
    if (await confirmDialog("Remove this torrent?", message, "Remove")) await api.remove(selected.id);
  }

  async function removeAll() {
    if (all.length === 0) return;
    const message = `The ${all.length} torrents will be stopped and removed from the list.`;
    if (await confirmDialog("Remove all torrents?", message, "Remove all")) await api.removeAll();
  }

  function contextItems(): MenuItem[] {
    const s = selected;
    return [
      { label: "Start", disabled: !s?.canStart, action: () => s && api.start(s.id) },
      { label: "Stop", disabled: !s?.canStop, action: () => s && api.stop(s.id) },
      { label: "Announce now", shortcut: "F5", disabled: !s?.canAnnounce, action: () => s && api.announce(s.id) },
      { separator: true },
      {
        label: "Reorder",
        disabled: all.length === 0,
        items: [
          { label: "↓ Name A-Z", action: () => api.reorder("nameAz") },
          { label: "↑ Name Z-A", action: () => api.reorder("nameZa") },
          { label: "Status", action: () => api.reorder("status") },
        ],
      },
      {
        label: "Copy",
        disabled: !s,
        items: [
          { label: "Name", action: () => s && api.copyText(s.name) },
          { label: "Info hash", action: () => s && api.copyText(s.infoHash) },
          { label: "Tracker address", action: () => s && api.copyText(s.tracker) },
        ],
      },
      { separator: true },
      { label: "Remove", shortcut: "Del", disabled: !s, action: removeSelected },
    ];
  }

  function inTextField(target: EventTarget | null) {
    const element = target as HTMLElement | null;
    return !!element && (element.tagName === "INPUT" || element.tagName === "TEXTAREA" || element.tagName === "SELECT");
  }

  function onkeydown(event: KeyboardEvent) {
    if (ui.page !== "torrents") return;
    const key = event.key.toLowerCase();
    if ((event.ctrlKey || event.metaKey) && key === "f") {
      event.preventDefault();
      search?.focus();
    } else if ((event.ctrlKey || event.metaKey) && key === "o") {
      event.preventDefault();
      add();
    } else if (event.key === "F5") {
      event.preventDefault();
      if (!inTextField(event.target) && selected?.canAnnounce) api.announce(selected.id);
    } else if (event.key === "Delete" && !inTextField(event.target)) {
      removeSelected();
    } else if ((event.key === "ArrowDown" || event.key === "ArrowUp") && !inTextField(event.target) && visible.length > 0) {
      event.preventDefault();
      const index = visible.findIndex((v) => v.id === ui.selectedId);
      const next = event.key === "ArrowDown" ? Math.min(visible.length - 1, index + 1) : Math.max(0, index - 1);
      ui.selectedId = visible[next].id;
      document.getElementById(`row-${visible[next].id}`)?.scrollIntoView({ block: "nearest" });
    }
  }
</script>

<svelte:window {onkeydown} />

<div class={["torrents", { narrow: narrow }]}>
  <h1>Torrents</h1>
  <div class="toolbar">
    <div class="actions">
      <button class="btn accent icon" title="Add torrents (Ctrl+O)" aria-label="Add torrents" onclick={add}>
        <Icon name="add" />
      </button>
      <SplitButton
        icon="play"
        label="Start"
        disabled={!selected?.canStart}
        onclick={() => selected && api.start(selected.id)}
        items={[{ label: "Start all", disabled: !all.some((v) => v.canStart), action: () => api.startAll() }]}
      />
      <SplitButton
        icon="stop"
        label="Stop"
        disabled={!selected?.canStop}
        onclick={() => selected && api.stop(selected.id)}
        items={[{ label: "Stop all", disabled: !all.some((v) => v.canStop), action: () => api.stopAll() }]}
      />
      <SplitButton
        icon="refresh"
        label={selected?.announceLabel ?? "Announce now"}
        disabled={!selected?.canAnnounce}
        onclick={() => selected && api.announce(selected.id)}
        items={[{ label: "Announce all", disabled: !all.some((v) => v.canAnnounce), action: () => api.announceAll() }]}
      >
        {#if selected?.announceCountdown}<span>{selected.announceCountdown}</span>{/if}
      </SplitButton>
      <SplitButton
        icon="delete"
        label="Remove (Del)"
        disabled={!selected}
        onclick={removeSelected}
        items={[{ label: "Remove all", disabled: all.length === 0, action: removeAll }]}
      />
    </div>
    <label class="search">
      <input class="field" placeholder="Search torrents (Ctrl+F)" aria-label="Search torrents" bind:this={search} bind:value={ui.search} />
      <Icon name="search" />
    </label>
  </div>

  {#if all.length === 0}
    <div class="empty">
      <Icon name="download" size={48} />
      <div class="subtitle">No torrents yet</div>
      <div class="caption secondary">Add a .torrent file, or drop it onto this window.</div>
    </div>
  {:else}
    <div class="body">
      <div class="list" role="listbox" aria-label="Torrents">
        {#if visible.length === 0}
          <div class="none caption secondary">{ui.search.trim() ? "No torrents match this search." : "No torrents in this view."}</div>
        {/if}
        {#each visible as view (view.id)}
          <div
            id="row-{view.id}"
            class={["row card", { selected: view.id === ui.selectedId }]}
            role="option"
            tabindex="0"
            aria-selected={view.id === ui.selectedId}
            aria-label={view.accessibleName}
            onclick={() => (ui.selectedId = view.id)}
            onkeydown={(e) => e.key === "Enter" && (ui.selectedId = view.id)}
            oncontextmenu={(e) => {
              e.preventDefault();
              ui.selectedId = view.id;
              context = { x: e.clientX, y: e.clientY };
            }}
          >
            <StatusDot status={view.status} notStarted={view.notStarted} title={view.statusTooltip} />
            <div class="lines">
              <div class="name ellipsis">{view.name}</div>
              <div class="sub">
                <span class="caption tertiary ellipsis">{view.subLine}</span>
                {#if view.status === "active"}
                  <span class="rates caption secondary tabular">
                    <span>{view.uploadRateText}</span>
                    {#if view.downloadRateText}<span>{view.downloadRateText}</span>{/if}
                  </span>
                {:else if view.statusLabel}
                  <span class="badge caption {view.status}" title={view.statusTooltip}>{view.statusLabel}</span>
                {/if}
              </div>
              {#if view.isIncomplete}
                <div class="progress"><div style:width="{view.progressPercent}%"></div></div>
              {/if}
            </div>
          </div>
        {/each}
      </div>
      <div class="details">
        {#if selected}
          <TorrentDetails view={selected} />
        {:else}
          <div class="card placeholder">
            <Icon name="info" size={24} />
            <span class="secondary">Select a torrent to see its details.</span>
          </div>
        {/if}
      </div>
    </div>
    {#if torrents.totals}
      <div class="totals caption tabular">
        <span>{torrents.totals.uploadText}</span>
        <span class="secondary">{torrents.totals.downloadText}</span>
        <span class="tertiary">{torrents.totals.sentText}</span>
      </div>
    {/if}
  {/if}
</div>

{#if context}
  <Menu items={contextItems()} x={context.x} y={context.y} onclose={() => (context = null)} />
{/if}

<style>
  .torrents {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 16px 32px 8px;
    height: 100%;
    min-height: 0;
  }
  .toolbar {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 16px;
  }
  .actions {
    display: flex;
    gap: 6px;
  }
  .search {
    position: relative;
    width: 260px;
    color: var(--text-2);
  }
  .narrow .search {
    width: 180px;
  }
  .search input {
    padding-right: 32px;
  }
  .search :global(svg) {
    position: absolute;
    right: 10px;
    top: 8px;
  }
  .body {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: 1fr 400px;
    gap: 16px;
  }
  .narrow .body {
    grid-template-columns: 1fr;
    grid-template-rows: 1.3fr 1fr;
  }
  .list,
  .details {
    min-height: 0;
    overflow-y: auto;
  }
  .list {
    padding-right: 4px;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 8px 12px;
    margin-bottom: 6px;
    outline: none;
  }
  .row:hover {
    background: var(--row-hover);
  }
  .row.selected {
    background: color-mix(in srgb, var(--accent) 24%, transparent);
  }
  .row.selected:hover {
    background: color-mix(in srgb, var(--accent) 30%, transparent);
  }
  .row:focus-visible {
    outline: 2px solid var(--text);
  }
  .lines {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .name {
    font-weight: 600;
  }
  .sub {
    display: flex;
    justify-content: space-between;
    gap: 12px;
  }
  .rates {
    display: flex;
    gap: 12px;
    flex: none;
  }
  .rates span {
    min-width: 68px;
    text-align: right;
  }
  .badge {
    flex: none;
  }
  .badge.retrying {
    color: var(--caution);
  }
  .badge.refused {
    color: var(--critical);
  }
  .badge.stopped {
    color: var(--text-2);
  }
  .progress {
    height: 3px;
    margin-top: 4px;
    border-radius: 2px;
    background: var(--divider);
    overflow: hidden;
  }
  .progress div {
    height: 100%;
    background: var(--accent-fill);
  }
  .none {
    padding: 24px;
    text-align: center;
  }
  .empty {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 8px;
    color: var(--text-3);
  }
  .subtitle {
    font-size: 20px;
    line-height: 28px;
    font-weight: 600;
    color: var(--text);
  }
  .placeholder {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    padding: 32px 16px;
  }
  .totals {
    display: flex;
    justify-content: flex-end;
    gap: 20px;
    padding: 6px 2px 0;
    border-top: 1px solid var(--divider);
  }
</style>
