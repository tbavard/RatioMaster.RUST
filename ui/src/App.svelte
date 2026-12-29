<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";

  let version = $state("");

  onMount(async () => {
    version = await invoke<string>("app_version");
    await invoke("ui_ready");
  });
</script>

<main>
  <h1>RatioMaster.RUST</h1>
  <p>Version {version}</p>
</main>
