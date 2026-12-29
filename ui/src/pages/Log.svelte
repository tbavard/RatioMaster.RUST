<script lang="ts">
  import Icon from "../components/Icon.svelte";
  import Select from "../components/Select.svelte";
  import { api } from "../lib/api";
  import { ALL_SOURCES, matchesLog } from "../lib/filters";
  import { logStore } from "../lib/store.svelte";

  const ROW = 24;
  const COLORS = ["#3B82F6", "#14B8A6", "#A855F7", "#EC4899", "#84CC16", "#06B6D4", "#6366F1", "#F472B6"];

  let source = $state(ALL_SOURCES);
  let problemsOnly = $state(false);
  let search = $state("");
  let follow = $state(true);
  let selection = $state(new Set<string>());
  let anchor: string | null = null;
  let viewport: HTMLDivElement | undefined = $state();
  let scrollTop = $state(0);
  let height = $state(400);

  const visible = $derived(logStore.entries.filter((e) => matchesLog(e, source, problemsOnly, search)));
  const first = $derived(Math.max(0, Math.floor(scrollTop / ROW) - 10));
  const last = $derived(Math.min(visible.length, Math.ceil((scrollTop + height) / ROW) + 10));

  $effect(() => {
    if (follow && viewport && visible.length) {
      viewport.scrollTop = visible.length * ROW;
    }
  });

  function select(id: string, event: MouseEvent) {
    const next = new Set(event.ctrlKey || event.metaKey ? selection : []);
    if (event.shiftKey && anchor) {
      const ids = visible.map((e) => e.id);
      const [a, b] = [ids.indexOf(anchor), ids.indexOf(id)].sort((x, y) => x - y);
      for (const between of ids.slice(a, b + 1)) next.add(between);
    } else if (next.has(id)) {
      next.delete(id);
      anchor = id;
    } else {
      next.add(id);
      anchor = id;
    }
    selection = next;
  }

  function chosen() {
    const picked = visible.filter((e) => selection.has(e.id));
    return (picked.length ? picked : visible).map((e) => e.id);
  }

  const footer = $derived(
    visible.length === logStore.entries.length ? `${visible.length} lines` : `${visible.length} of ${logStore.entries.length} lines`,
  );
</script>

<div class="log">
  <h1>Log</h1>
  <div class="toolbar">
    <Select
      label="Source"
      width="230px"
      value={source}
      options={logStore.sources.map((s) => ({ value: s, label: s }))}
      onchange={(v) => (source = v)}
    />
    <Select
      label="Level"
      width="190px"
      value={problemsOnly ? "1" : "0"}
      options={[
        { value: "0", label: "All levels" },
        { value: "1", label: "Warnings and errors" },
      ]}
      onchange={(v) => (problemsOnly = v === "1")}
    />
    <input class="field search" placeholder="Search in the log" aria-label="Search in the log" bind:value={search} />
    <button class={["btn", { accent: follow }]} aria-pressed={follow} title="Keep the newest line in view" onclick={() => (follow = !follow)}>Follow</button>
    <button class="btn" title="Copy the selected lines, or all visible lines" onclick={() => api.logCopy(chosen())}><Icon name="copy" />Copy</button>
    <button class="btn" title="Save the visible lines to a text file" onclick={() => api.logSave(visible.map((e) => e.id))}><Icon name="save" />Save</button>
    <button class="btn" onclick={() => api.logClear()}><Icon name="clear" />Clear</button>
  </div>
  <div
    class="card lines"
    role="listbox"
    aria-label="Log lines"
    aria-multiselectable="true"
    tabindex="0"
    bind:this={viewport}
    bind:clientHeight={height}
    onscroll={(e) => {
      scrollTop = e.currentTarget.scrollTop;
      const bottom = e.currentTarget.scrollHeight - e.currentTarget.clientHeight - e.currentTarget.scrollTop;
      if (bottom > ROW * 2 && follow) follow = false;
    }}
  >
    {#if visible.length === 0}
      <div class="empty secondary">{logStore.entries.length === 0 ? "Nothing logged yet." : "No log line matches."}</div>
    {/if}
    <div style:height="{visible.length * ROW}px" style:position="relative">
      {#each visible.slice(first, last) as entry, index (entry.id)}
        <div
          class={["line", { warning: entry.warning, error: entry.error, selected: selection.has(entry.id) }]}
          style:top="{(first + index) * ROW}px"
          role="option"
          tabindex="-1"
          aria-selected={selection.has(entry.id)}
          onclick={(e) => select(entry.id, e)}
          onkeydown={() => {}}
        >
          <span class="dim">{entry.time}</span>
          <span class="dim">{entry.level}</span>
          <span class="source">
            {#if entry.isTorrent}
              <span class="color" style:background={COLORS[entry.colorIndex % COLORS.length]}></span>
              <span class="ellipsis">{entry.source}</span>
            {:else}
              <span class="dim">{entry.source}</span>
            {/if}
          </span>
          <span class="ellipsis" title={entry.message}>{entry.message}</span>
        </div>
      {/each}
    </div>
  </div>
  <div class="caption secondary">{footer}</div>
</div>

<style>
  .log {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 16px 32px 16px;
    height: 100%;
    min-height: 0;
  }
  .toolbar {
    display: flex;
    gap: 8px;
  }
  .search {
    flex: 1;
    min-width: 120px;
  }
  .lines {
    position: relative;
    flex: 1;
    min-height: 0;
    overflow: auto;
    outline: none;
    font-family: var(--mono);
    font-size: 12px;
  }
  .line {
    position: absolute;
    left: 0;
    right: 0;
    height: 24px;
    display: grid;
    grid-template-columns: 62px 44px 230px 1fr;
    gap: 10px;
    align-items: center;
    padding: 0 12px;
    white-space: nowrap;
  }
  .line:hover {
    background: var(--subtle-hover);
  }
  .warning {
    background: var(--caution-bg);
  }
  .error {
    background: var(--critical-bg);
  }
  .selected {
    background: color-mix(in srgb, var(--accent) 24%, transparent);
  }
  .dim {
    color: var(--text-3);
  }
  .source {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    max-width: 230px;
  }
  .color {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: 50%;
  }
  .empty {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    font-family: var(--font);
    font-size: 14px;
  }
</style>
