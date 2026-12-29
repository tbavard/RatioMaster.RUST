<script lang="ts">
  let { checked, label, disabled = false, onchange }: { checked: boolean; label: string; disabled?: boolean; onchange: (v: boolean) => void } =
    $props();
</script>

<button class="toggle" role="switch" aria-checked={checked} aria-label={label} {disabled} onclick={() => onchange(!checked)}>
  <span class={["track", { on: checked }]}><span class="thumb"></span></span>
  <span class="state">{checked ? "On" : "Off"}</span>
</button>

<style>
  .toggle {
    display: inline-flex;
    align-items: center;
    gap: 12px;
    border: none;
    background: transparent;
    padding: 4px 0;
    min-width: 72px;
  }
  .track {
    position: relative;
    width: 40px;
    height: 20px;
    border-radius: 10px;
    border: 1px solid var(--control-stroke-strong);
    background: var(--control);
    transition: background 0.1s;
  }
  .thumb {
    position: absolute;
    left: 3px;
    top: 3px;
    width: 12px;
    height: 12px;
    border-radius: 50%;
    background: var(--text-2);
    transition: left 0.12s;
  }
  .on {
    background: var(--accent-fill);
    border-color: var(--accent-fill);
  }
  .on .thumb {
    left: 23px;
    background: var(--on-accent);
  }
  .toggle:hover:not(:disabled) .thumb {
    transform: scale(1.15);
  }
  .toggle:disabled {
    color: var(--text-disabled);
  }
  .state {
    font-size: 14px;
  }
</style>
