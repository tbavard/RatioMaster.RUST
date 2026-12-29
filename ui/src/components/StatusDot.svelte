<script lang="ts">
  import type { TorrentStatus } from "../lib/bindings/TorrentStatus";

  let { status, notStarted = false, title = "" }: { status: TorrentStatus; notStarted?: boolean; title?: string } = $props();
</script>

<span class={["dot", status, { hollow: notStarted }]} {title}></span>

<style>
  .dot {
    display: inline-block;
    flex: none;
    width: 9px;
    height: 9px;
    border-radius: 50%;
    background: var(--neutral);
  }
  .active {
    background: var(--success);
  }
  .retrying {
    background: var(--caution);
  }
  .refused {
    background: var(--critical);
  }
  .hollow {
    background: transparent;
    border: 1.5px solid var(--neutral);
  }
</style>
