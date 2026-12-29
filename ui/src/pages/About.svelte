<script lang="ts">
  import { api } from "../lib/api";
  import { app } from "../lib/store.svelte";
</script>

<div class="about">
  <h1>About</h1>
  <div class="identity">
    <img src="/logo.png" width="72" height="72" alt="" />
    <div>
      <div class="name">RatioMaster.RUST</div>
      <div class="caption secondary">Version {app.version}</div>
    </div>
  </div>
  <p>
    RatioMaster.RUST emulates the announce requests of popular BitTorrent clients. It never downloads or uploads any file content. Make sure its
    use is allowed by the trackers you announce to.
  </p>
  <div class="check">
    <button class="btn" disabled={app.update?.checking || app.update?.busy} onclick={() => api.checkForUpdates()}>Check for updates</button>
    {#if app.update?.checking}<span class="ring"></span>{/if}
    <span class="caption secondary">{app.update?.aboutStatus ?? ""}</span>
  </div>
  <button class="link" onclick={() => api.openProjectPage()}>Source code and issues on GitHub</button>
  <p class="caption tertiary">
    Based on RatioMaster.NET by Nikolay Kostov. Released under the MIT license.
  </p>
</div>

<style>
  .about {
    display: flex;
    flex-direction: column;
    gap: 16px;
    padding: 16px 32px 32px;
    max-width: 640px;
  }
  .identity {
    display: flex;
    align-items: center;
    gap: 16px;
  }
  .name {
    font-size: 20px;
    font-weight: 600;
    line-height: 28px;
  }
  p {
    margin: 0;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .ring {
    width: 20px;
    height: 20px;
    border: 2px solid var(--divider);
    border-top-color: var(--accent-fill);
    border-radius: 50%;
    animation: spin 0.9s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  .link {
    align-self: flex-start;
    padding: 0;
    border: none;
    background: none;
    color: var(--accent-fill);
  }
  .link:hover {
    text-decoration: underline;
  }
</style>
