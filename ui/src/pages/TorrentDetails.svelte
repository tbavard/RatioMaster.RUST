<script lang="ts">
  import ClientPicker from "../components/ClientPicker.svelte";
  import Icon from "../components/Icon.svelte";
  import NumberBox from "../components/NumberBox.svelte";
  import Select from "../components/Select.svelte";
  import StatusDot from "../components/StatusDot.svelte";
  import { api } from "../lib/api";
  import type { TorrentOptions } from "../lib/bindings/TorrentOptions";
  import type { TorrentView } from "../lib/bindings/TorrentView";
  import { untrack } from "svelte";
  import { app } from "../lib/store.svelte";

  let { view }: { view: TorrentView } = $props();

  const stopOptions = [
    "Never",
    "After (seconds)",
    "Seeders below",
    "Leechers below",
    "Uploaded above (MiB)",
    "Downloaded above (MiB)",
    "Leechers per seeder below",
    "Ratio reached (all runs)",
  ];

  let draft: TorrentOptions = $state(untrack(() => ({ ...view.options })));
  let draftId = $state(untrack(() => view.id));
  let sent = $state(untrack(() => JSON.stringify(view.options)));
  let identityOpen = $state(false);
  let textTimer: ReturnType<typeof setTimeout> | undefined;

  // A new selection, or a change made elsewhere (identity read from a client), replaces the draft.
  $effect(() => {
    const incoming = JSON.stringify(view.options);
    if (view.id !== draftId || incoming !== sent) {
      draft = { ...view.options };
      draftId = view.id;
      sent = incoming;
    }
  });

  function send(change: Partial<TorrentOptions>) {
    draft = { ...draft, ...change };
    sent = JSON.stringify(draft);
    api.setOptions(view.id, { ...draft });
  }

  function sendText(change: Partial<TorrentOptions>) {
    draft = { ...draft, ...change };
    clearTimeout(textTimer);
    textTimer = setTimeout(() => send({}), 300);
  }

  const locked = $derived(view.isRunning);
</script>

<div class="details">
  <section class="card section">
    <div class="title ellipsis" title={view.name}>{view.name}</div>
    <div class="caption tertiary ellipsis" title={view.detailsTooltip}>{view.details}</div>
    <div class="status"><StatusDot status={view.status} notStarted={view.notStarted} /><span>{view.statusLine}</span></div>
    {#if view.hasError}
      <div class={["infobar", { error: view.errorIsRefusal }]} role="alert">
        <strong>{view.errorTitle}</strong>
        <span>{view.errorText}</span>
      </div>
    {/if}
  </section>

  <section class="card section">
    <div class="figures">
      <div class="figure">
        <span class="caption secondary">Uploaded</span>
        <span class="value tabular">{view.uploadedText}</span>
        <span class="caption secondary tabular">{view.uploadRateLine}</span>
      </div>
      <div class="figure">
        <span class="caption secondary">Downloaded</span>
        <span class="value tabular">{view.downloadedText}</span>
        <span class="caption secondary tabular">{view.downloadRateLine}</span>
      </div>
      <div class="figure">
        <span class="caption secondary">Ratio</span>
        <span class="value tabular">{view.ratioText}</span>
        <span class="caption secondary tabular">{view.progressLine}</span>
      </div>
    </div>
    <div class="stats">
      <div><span class="caption tertiary">Seeders / Leechers</span><span class="tabular">{view.swarmText}</span></div>
      <div><span class="caption tertiary">Running time</span><span class="tabular">{view.elapsedText}</span></div>
      <div><span class="caption tertiary">Next announce</span><span class="tabular">{view.nextAnnounceText}</span></div>
    </div>
    <div class="all-time caption tertiary tabular" title="What every run of this torrent sent and received, and the ratio over all of them">
      {view.allTimeText}
    </div>
  </section>

  <section class="card section">
    <h2>Speed</h2>
    <div class="caption secondary">Applied right away, even while the torrent runs.</div>
    <div class="pair">
      <label>
        <span>Upload (KiB/s)</span>
        <NumberBox label="Upload (KiB/s)" value={draft.uploadRateKib} onchange={(v) => send({ uploadRateKib: v })} />
      </label>
      <label>
        <span>Download (KiB/s)</span>
        <NumberBox label="Download (KiB/s)" value={draft.downloadRateKib} onchange={(v) => send({ downloadRateKib: v })} />
      </label>
    </div>
  </section>

  <section class="card section">
    <div class="heading">
      <h2>Torrent options</h2>
      {#if locked}
        <span class="lock caption" title="Stop the torrent to modify these options"><Icon name="lock" size={12} />Locked while running</span>
      {/if}
    </div>
    <div class="labels caption secondary"><span>Emulated client</span><span>Version</span></div>
    <ClientPicker clientName={draft.clientName} disabled={locked} onchange={(name) => send({ clientName: name })} />
    <div class="pair">
      <label title="Share of the torrent considered already downloaded when the session starts">
        <span>Already done (%)</span>
        <NumberBox
          label="Already done (%)"
          value={draft.initialPercent}
          max={100}
          decimals
          disabled={locked}
          onchange={(v) => send({ initialPercent: v })}
        />
      </label>
    </div>
    <div class="pair">
      <label>
        <span>Stop automatically</span>
        <Select
          label="Stop automatically"
          disabled={locked}
          value={String(draft.stopKindIndex)}
          options={stopOptions.map((label, index) => ({ value: String(index), label }))}
          onchange={(v) => send({ stopKindIndex: Number(v) })}
        />
      </label>
      <label>
        <span>Value</span>
        <NumberBox
          label="Value"
          value={draft.stopValue}
          decimals
          disabled={locked || draft.stopKindIndex === 0}
          onchange={(v) => send({ stopValue: v })}
        />
      </label>
    </div>
  </section>

  <section class={["card expander", { disabled: locked }]}>
    <button class="expander-header" aria-expanded={identityOpen} disabled={locked} onclick={() => (identityOpen = !identityOpen)}>
      <span>Identity (advanced)</span>
      <span class={["chevron", { open: identityOpen }]}><Icon name="chevron" size={12} /></span>
    </button>
    {#if identityOpen && !locked}
      <div class="section identity">
        <div class="caption secondary">Leave a field empty to generate it at every start.</div>
        <label>
          <span>Peer ID</span>
          <input class="field" placeholder="Generated" value={draft.customPeerId} oninput={(e) => sendText({ customPeerId: e.currentTarget.value })} />
        </label>
        {#if view.peerIdProblem}<div class="caption problem">{view.peerIdProblem}</div>{/if}
        <label>
          <span>Key</span>
          <input class="field" placeholder="Generated" value={draft.customKey} oninput={(e) => sendText({ customKey: e.currentTarget.value })} />
        </label>
        <div class="pair">
          <label>
            <span>Port (0 = client's port)</span>
            <NumberBox label="Port" value={draft.customPort} max={65535} onchange={(v) => send({ customPort: v })} />
          </label>
          <label>
            <span>Peers wanted (0 = default)</span>
            <NumberBox label="Peers wanted" value={draft.customNumWant} max={1000} onchange={(v) => send({ customNumWant: v })} />
          </label>
        </div>
        <div class="buttons">
          <button
            class="btn"
            disabled={!app.memoryReadAvailable}
            title={app.memoryReadAvailable ? "" : "Reading a running client is not available on macOS."}
            onclick={() => api.readIdentity(view.id)}>Read from running client</button
          >
          <button class="btn" onclick={() => api.clearIdentity(view.id)}>Generate new</button>
        </div>
        {#if view.identityStatus}<div class="caption secondary">{view.identityStatus}</div>{/if}
      </div>
    {/if}
  </section>
</div>

<style>
  .details {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding-bottom: 8px;
  }
  .section {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 12px 14px;
  }
  .title {
    font-size: 16px;
    font-weight: 600;
    line-height: 22px;
  }
  .status {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .infobar {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 8px 12px;
    border-radius: var(--radius);
    background: var(--caution-bg);
    user-select: text;
  }
  .infobar.error {
    background: var(--critical-bg);
  }
  .figures {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 8px;
  }
  .figure {
    display: flex;
    flex-direction: column;
    align-items: center;
    padding: 8px 10px;
    border-radius: 6px;
    background: var(--layer);
    border: 1px solid var(--card-stroke);
  }
  .value {
    font-size: 18px;
    line-height: 26px;
    font-weight: 600;
  }
  .stats {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 8px;
    text-align: center;
  }
  .stats div {
    display: flex;
    flex-direction: column;
  }
  .all-time {
    padding-top: 8px;
    border-top: 1px solid var(--divider);
    text-align: center;
    opacity: 0.85;
  }
  .pair {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 12px;
  }
  label {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .heading {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .lock {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 2px 6px;
    border-radius: var(--radius);
    color: var(--caution);
    background: var(--caution-bg);
  }
  .labels {
    display: grid;
    grid-template-columns: 3fr 2fr;
    gap: 8px;
    margin-bottom: -4px;
  }
  .expander-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    width: 100%;
    padding: 12px 14px;
    border: none;
    background: transparent;
    text-align: left;
  }
  .expander.disabled .expander-header {
    color: var(--text-disabled);
  }
  .chevron {
    transition: transform 0.15s;
  }
  .chevron.open {
    transform: rotate(180deg);
  }
  .identity {
    padding-top: 0;
  }
  .problem {
    color: var(--critical);
  }
  .buttons {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
  }
</style>
