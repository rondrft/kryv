<script lang="ts" generics="T extends string">
  import { slider } from "../lib/motion";

  interface Props {
    label: string;
    options: { value: T; label: string }[];
    value: T;
    disabled?: boolean;
    onchoose: (value: T) => void;
  }

  let { label, options, value, disabled = false, onchoose }: Props = $props();

  const [send, receive] = slider();
</script>

<div class="choice" role="group" aria-label={label}>
  {#each options as option (option.value)}
    <button
      aria-pressed={option.value === value}
      {disabled}
      onclick={() => option.value !== value && onchoose(option.value)}
    >
      {#if option.value === value}
        <i in:receive={{ key: "marker" }} out:send={{ key: "marker" }}></i>
      {/if}
      <span>{option.label}</span>
    </button>
  {/each}
</div>

<style>
  .choice {
    display: grid;
    grid-auto-flow: column;
    grid-auto-columns: minmax(0, 1fr);
    padding: 3px;
    border: 1px solid var(--edge);
    border-radius: 15px;
    background: var(--chip);
  }

  button {
    position: relative;
    min-height: 48px;
    min-width: 0;
    padding: 4px clamp(4px, 1.5vw, 14px);
    overflow-wrap: break-word;
    border-radius: 12px;
    color: var(--muted);
    font-size: 13.5px;
    font-weight: 500;
    line-height: 1.15;
  }

  button[aria-pressed="true"] {
    color: var(--text);
    font-weight: 600;
  }

  button:disabled {
    opacity: 0.5;
  }

  span {
    position: relative;
  }

  i {
    position: absolute;
    inset: 0;
    border: 1px solid var(--active-edge);
    border-radius: 12px;
    background: var(--active);
  }

  @media (forced-colors: active) {
    i {
      border: 2px solid Highlight;
    }
  }
</style>
