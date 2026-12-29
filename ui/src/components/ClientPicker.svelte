<script lang="ts">
  import { app } from "../lib/store.svelte";
  import Select from "./Select.svelte";

  let { clientName, disabled = false, onchange }: { clientName: string; disabled?: boolean; onchange: (name: string) => void } = $props();

  /** The profile really used: an unknown name falls back like the Rust catalog does. */
  const resolved = $derived.by(() => {
    const lower = clientName.toLowerCase();
    for (const family of app.families) {
      const version = family.versions.find((v) => v.name.toLowerCase() === lower);
      if (version) return { family, version };
    }
    const prefix = app.families
      .filter((f) => lower.startsWith(f.name.toLowerCase() + " "))
      .sort((a, b) => b.name.length - a.name.length)[0];
    if (prefix) return { family: prefix, version: prefix.versions[0] };
    const fallback = app.families.find((f) => f.name === "qBittorrent") ?? app.families[0];
    return { family: fallback, version: fallback?.versions[0] };
  });
</script>

{#if resolved.family}
  <div class="picker">
    <Select
      label="Emulated client"
      {disabled}
      value={resolved.family.name}
      options={app.families.map((f) => ({ value: f.name, label: f.name }))}
      onchange={(name) => {
        const family = app.families.find((f) => f.name === name);
        if (family) onchange(family.versions[0].name);
      }}
    />
    <Select
      label="Version"
      {disabled}
      value={resolved.version?.name ?? ""}
      options={resolved.family.versions.map((v) => ({ value: v.name, label: v.version }))}
      onchange={onchange}
    />
  </div>
{/if}

<style>
  .picker {
    display: grid;
    grid-template-columns: 3fr 2fr;
    gap: 8px;
  }
</style>
