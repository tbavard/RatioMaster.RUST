<script lang="ts">
  let {
    value,
    min = 0,
    max = Number.POSITIVE_INFINITY,
    step = 10,
    largeStep = 50,
    decimals = false,
    disabled = false,
    label = "",
    width = "",
    onchange,
  }: {
    value: number;
    min?: number;
    max?: number;
    step?: number;
    largeStep?: number;
    decimals?: boolean;
    disabled?: boolean;
    label?: string;
    width?: string;
    onchange: (value: number) => void;
  } = $props();

  let text = $state("");
  let editing = $state(false);

  $effect(() => {
    if (!editing) text = format(value);
  });

  function format(v: number) {
    return Number.isFinite(v) ? String(Math.round(v * 100) / 100) : "0";
  }

  function clamp(v: number) {
    return Math.min(max, Math.max(min, v));
  }

  /** An emptied field goes back to the minimum when it is positive, otherwise to 0. */
  function parse(raw: string) {
    const trimmed = raw.trim().replace(",", ".");
    if (trimmed === "") return min > 0 ? min : 0;
    const number = Number(trimmed);
    if (!Number.isFinite(number)) return value;
    return clamp(decimals ? number : Math.round(number));
  }

  function commit() {
    editing = false;
    const next = parse(text);
    text = format(next);
    if (next !== value) onchange(next);
  }

  function bump(delta: number) {
    const base = parse(text);
    const next = clamp(base + delta);
    editing = false;
    text = format(next);
    if (next !== value) onchange(next);
  }

  function onkeydown(event: KeyboardEvent) {
    const deltas: Record<string, number> = { ArrowUp: step, ArrowDown: -step, PageUp: largeStep, PageDown: -largeStep };
    if (event.key in deltas) {
      event.preventDefault();
      bump(deltas[event.key]);
    } else if (event.key === "Enter") {
      commit();
    }
  }
</script>

<div class={["number", { disabled: disabled }]} style:width>
  <input
    class="field tabular"
    type="text"
    inputmode={decimals ? "decimal" : "numeric"}
    aria-label={label}
    {disabled}
    bind:value={text}
    oninput={() => (editing = true)}
    onblur={commit}
    {onkeydown}
  />
  <div class="spin" aria-hidden="true">
    <button tabindex="-1" {disabled} onclick={() => bump(step)} aria-label="Increase">
      <svg width="8" height="8" viewBox="0 0 8 8"><path d="M1 5.5 4 2.5l3 3" fill="none" stroke="currentColor" stroke-width="1.2" /></svg>
    </button>
    <button tabindex="-1" {disabled} onclick={() => bump(-step)} aria-label="Decrease">
      <svg width="8" height="8" viewBox="0 0 8 8"><path d="M1 2.5 4 5.5l3-3" fill="none" stroke="currentColor" stroke-width="1.2" /></svg>
    </button>
  </div>
</div>

<style>
  .number {
    position: relative;
    display: flex;
    min-width: 90px;
  }
  input {
    padding-right: 30px;
  }
  .spin {
    position: absolute;
    right: 4px;
    top: 3px;
    bottom: 3px;
    display: flex;
    flex-direction: column;
    justify-content: center;
  }
  .spin button {
    width: 20px;
    height: 13px;
    padding: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    border: none;
    border-radius: 2px;
    background: transparent;
    color: var(--text-2);
  }
  .spin button:hover:not(:disabled) {
    background: var(--subtle-hover);
  }
  .disabled .spin button {
    color: var(--text-disabled);
  }
</style>
