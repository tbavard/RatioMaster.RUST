<script lang="ts">
  import ClientPicker from "../components/ClientPicker.svelte";
  import NumberBox from "../components/NumberBox.svelte";
  import Select from "../components/Select.svelte";
  import Toggle from "../components/Toggle.svelte";
  import { api } from "../lib/api";
  import type { AppSettings } from "../lib/bindings/AppSettings";
  import { app, applyTheme, wording } from "../lib/store.svelte";

  const words = $derived(wording());
  const s = $derived(app.settings as AppSettings);
  let passwordTimer: ReturnType<typeof setTimeout> | undefined;

  async function change(edit: Partial<AppSettings>) {
    if (!app.settings) return;
    const previous = app.settings;
    const next = { ...previous, ...edit } as AppSettings;
    app.settings = next;
    applyTheme(next);
    const saved = await api.updateSettings(next);
    if (saved) app.settings = saved;
    else if (edit.StartAtLogin !== undefined) app.settings = { ...next, StartAtLogin: previous.StartAtLogin };
  }

  function password(value: string) {
    app.proxyPassword = value;
    clearTimeout(passwordTimer);
    passwordTimer = setTimeout(() => api.setProxyPassword(value), 400);
  }

  type Range = {
    title: string;
    enabled: keyof AppSettings;
    min: keyof AppSettings;
    max: keyof AppSettings;
  };
  const ranges: Range[] = [
    { title: "Add a random amount to the upload speed", enabled: "UploadJitterEnabled", min: "UploadJitterMinKiB", max: "UploadJitterMaxKiB" },
    { title: "Add a random amount to the download speed", enabled: "DownloadJitterEnabled", min: "DownloadJitterMinKiB", max: "DownloadJitterMaxKiB" },
    { title: "Redraw the upload speed at every announce", enabled: "AnnounceUploadRandomEnabled", min: "AnnounceUploadMinKiB", max: "AnnounceUploadMaxKiB" },
    {
      title: "Redraw the download speed at every announce",
      enabled: "AnnounceDownloadRandomEnabled",
      min: "AnnounceDownloadMinKiB",
      max: "AnnounceDownloadMaxKiB",
    },
  ];
</script>

{#if app.settings}
  <div class="settings">
    <h1>Settings</h1>

    <h2 class="section first">Appearance</h2>
    <div class="card row">
      <span>Theme</span>
      <Select
        label="Theme"
        width="200px"
        value={s.Theme}
        options={[
          { value: "System", label: "Use system setting" },
          { value: "Light", label: "Light" },
          { value: "Dark", label: "Dark" },
        ]}
        onchange={(v) => change({ Theme: v as AppSettings["Theme"] })}
      />
    </div>
    <div class="card group">
      <div class="row">
        <span>Minimize to the {words.tray}</span>
        <Toggle label="Minimize to the {words.tray}" checked={s.MinimizeToTray} disabled={!app.trayAvailable} onchange={(v) => change({ MinimizeToTray: v })} />
      </div>
      <div class="row">
        <span>Keep running in the {words.tray} when the window is closed</span>
        <Toggle label="Keep running when the window is closed" checked={s.CloseToTray} disabled={!app.trayAvailable} onchange={(v) => change({ CloseToTray: v })} />
      </div>
      <div class="row">
        <span>{words.login}</span>
        <Toggle label={words.login} checked={s.StartAtLogin} onchange={(v) => change({ StartAtLogin: v })} />
      </div>
      <div class="row">
        <span>Start again the torrents that were running when RatioMaster.RUST closed</span>
        <Toggle label="Resume torrents" checked={s.ResumeTorrentsOnStart} onchange={(v) => change({ ResumeTorrentsOnStart: v })} />
      </div>
      <div class="row">
        <span>Notify me when a torrent is refused or reaches its stop condition, and when an update is available</span>
        <Toggle label="Notifications" checked={s.ShowNotifications} onchange={(v) => change({ ShowNotifications: v })} />
      </div>
    </div>

    <h2 class="section">Defaults for new torrents</h2>
    <div class="card row">
      <span class="stack"><span>Emulated client</span><span class="caption secondary">Identity the tracker sees</span></span>
      <div class="wide"><ClientPicker clientName={s.ClientName} onchange={(name) => change({ ClientName: name })} /></div>
    </div>
    <div class="card row">
      <span>Upload speed (KiB/s)</span>
      <NumberBox label="Upload speed" width="160px" value={s.UploadRateKiB} onchange={(v) => change({ UploadRateKiB: v })} />
    </div>
    <div class="card row">
      <span>Download speed (KiB/s)</span>
      <NumberBox label="Download speed" width="160px" value={s.DownloadRateKiB} onchange={(v) => change({ DownloadRateKiB: v })} />
    </div>
    <div class="card row">
      <span class="stack"><span>Announce interval (seconds)</span><span class="caption secondary">Between 60 and 3600; the tracker may override it</span></span>
      <NumberBox label="Announce interval" width="160px" min={60} max={3600} step={60} value={s.IntervalSeconds} onchange={(v) => change({ IntervalSeconds: v })} />
    </div>

    <h2 class="section">Random variation</h2>
    <p class="caption secondary explain">
      Every second, a random amount between Min and Max is added to the speed of the torrent. At every announce, the speed itself can instead be
      redrawn between Min and Max. Applied when a torrent is started.
    </p>
    {#each ranges as range (range.title)}
      <div class="card row">
        <span class="stack">
          <span>{range.title}</span>
          <Toggle label={range.title} checked={s[range.enabled] as boolean} onchange={(v) => change({ [range.enabled]: v })} />
        </span>
        <div class="minmax">
          <label><span class="caption">Min (KiB/s)</span>
            <NumberBox label="Min" width="110px" disabled={!s[range.enabled]} value={s[range.min] as number} onchange={(v) => change({ [range.min]: v })} />
          </label>
          <label><span class="caption">Max (KiB/s)</span>
            <NumberBox label="Max" width="110px" disabled={!s[range.enabled]} value={s[range.max] as number} onchange={(v) => change({ [range.max]: v })} />
          </label>
        </div>
      </div>
    {/each}

    <h2 class="section">Tracker behavior</h2>
    <div class="card group">
      <div class="row">
        <span>Ask the tracker for seeder and leecher counts (scrape)</span>
        <Toggle label="Scrape" checked={s.RequestScrape} onchange={(v) => change({ RequestScrape: v })} />
      </div>
      <div class="row">
        <span>Pause uploading while nobody is downloading</span>
        <Toggle label="Pause without leechers" checked={s.PauseUploadWithoutLeechers} onchange={(v) => change({ PauseUploadWithoutLeechers: v })} />
      </div>
      <div class="row">
        <span>Keep going when the tracker reports an error</span>
        <Toggle label="Ignore tracker errors" checked={s.IgnoreTrackerFailure} onchange={(v) => change({ IgnoreTrackerFailure: v })} />
      </div>
      <div class="row">
        <span>Accept invalid HTTPS certificates</span>
        <Toggle label="Accept invalid certificates" checked={s.AcceptInvalidCertificates} onchange={(v) => change({ AcceptInvalidCertificates: v })} />
      </div>
      <div class="row">
        <span>Answer peers on the announced port{words.firewall}</span>
        <Toggle label="Answer peers" checked={s.ListenForPeers} onchange={(v) => change({ ListenForPeers: v })} />
      </div>
    </div>

    <h2 class="section">Proxy</h2>
    <div class="card group">
      <div class="row">
        <span>Type</span>
        <Select
          label="Proxy type"
          width="200px"
          value={s.ProxyType}
          options={[
            { value: "None", label: "None" },
            { value: "Http", label: "HTTP" },
            { value: "Socks4", label: "SOCKS4" },
            { value: "Socks4a", label: "SOCKS4a" },
            { value: "Socks5", label: "SOCKS5" },
          ]}
          onchange={(v) => change({ ProxyType: v as AppSettings["ProxyType"] })}
        />
      </div>
      {#if s.ProxyType !== "None"}
        <div class="row">
          <span>Host</span>
          <input class="field host" aria-label="Proxy host" value={s.ProxyHost} onchange={(e) => change({ ProxyHost: e.currentTarget.value })} />
        </div>
        <div class="row">
          <span>Port</span>
          <NumberBox label="Proxy port" width="140px" max={65535} value={s.ProxyPort} onchange={(v) => change({ ProxyPort: v })} />
        </div>
        <div class="row">
          <span>User name</span>
          <input class="field host" aria-label="Proxy user name" value={s.ProxyUser} onchange={(e) => change({ ProxyUser: e.currentTarget.value })} />
        </div>
        <div class="row">
          <span class="stack">
            <span>Password</span>
            {#if app.passwordInFile}
              <span class="caption secondary">No keyring was found: the password is kept in a file only you can read.</span>
            {/if}
          </span>
          <input class="field host" type="password" aria-label="Proxy password" value={app.proxyPassword} oninput={(e) => password(e.currentTarget.value)} />
        </div>
      {/if}
    </div>

    <h2 class="section">Updates</h2>
    <div class="card group">
      <div class="row">
        <span>Check for a new version when RatioMaster.RUST starts</span>
        <Toggle label="Check for updates" checked={s.CheckForUpdates} onchange={(v) => change({ CheckForUpdates: v })} />
      </div>
      <div class="row">
        <span>Include pre-release versions</span>
        <Toggle label="Include pre-releases" checked={s.IncludePreReleases} onchange={(v) => change({ IncludePreReleases: v })} />
      </div>
    </div>

    <h2 class="section">Advanced</h2>
    <div class="card row">
      <span class="stack">
        <span>Client definitions</span>
        <span class="caption secondary">Edit the emulated clients (peer id, headers, query format). Restart RatioMaster.RUST to apply changes.</span>
        <span class="caption tertiary path">{app.clientsFile}</span>
      </span>
      <button class="btn" onclick={() => api.editClientsFile()}>Edit clients.json</button>
    </div>
  </div>
{/if}

<style>
  .settings {
    padding: 16px 32px 32px;
    max-width: 860px;
    overflow-y: auto;
    height: 100%;
  }
  h1 {
    margin-bottom: 16px;
  }
  .section {
    margin: 24px 1px 8px;
  }
  .section.first {
    margin-top: 0;
  }
  .explain {
    margin: -4px 1px 8px;
  }
  .row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 24px;
    padding: 12px 16px;
    min-height: 56px;
  }
  .card.row {
    margin-bottom: 4px;
  }
  .group {
    margin-bottom: 4px;
  }
  .group .row + .row {
    border-top: 1px solid var(--divider);
  }
  .stack {
    display: flex;
    flex-direction: column;
    gap: 2px;
    align-items: flex-start;
  }
  .wide {
    width: 300px;
  }
  .minmax {
    display: flex;
    gap: 12px;
  }
  .minmax label {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .host {
    width: 240px;
  }
  .path {
    user-select: text;
    word-break: break-all;
  }
</style>
