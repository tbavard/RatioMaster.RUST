<script lang="ts">
  let {
    value,
    options,
    label = "",
    disabled = false,
    width = "",
    onchange,
  }: {
    value: string;
    options: { value: string; label: string }[];
    label?: string;
    disabled?: boolean;
    width?: string;
    onchange: (value: string) => void;
  } = $props();
</script>

<select class="field select" aria-label={label} {disabled} {value} style:width onchange={(e) => onchange(e.currentTarget.value)}>
  {#each options as option (option.value)}
    <option value={option.value}>{option.label}</option>
  {/each}
</select>

<style>
  .select {
    appearance: none;
    padding-right: 32px;
    background-image: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='12' height='12' viewBox='0 0 12 12'%3E%3Cpath d='M3 4.5 6 7.5l3-3' fill='none' stroke='%23888' stroke-width='1.2'/%3E%3C/svg%3E");
    background-repeat: no-repeat;
    background-position: right 10px center;
    border-bottom-color: var(--control-stroke);
  }
  .select:focus {
    border-bottom: 1px solid var(--control-stroke);
    padding-bottom: 6px;
  }
  option {
    background: var(--flyout);
    color: var(--text);
  }
</style>
