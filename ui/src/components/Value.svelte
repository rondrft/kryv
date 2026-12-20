<script lang="ts">
  import { onDestroy } from "svelte";
  import { api } from "../lib/api";
  import { vault } from "../lib/vault.svelte";
  import Icon from "./Icon.svelte";

  /** How long a value stays on the screen. */
  const VISIBLE = 15_000;

  let { id, name }: { id: string; name: string } = $props();

  let value = $state.raw<string | null>(null);
  let timer = 0;

  function hide() {
    clearTimeout(timer);
    value = null;
  }

  async function toggle() {
    if (value !== null) return hide();
    const revealed = await vault.attempt(() => api.revealValue(id));
    if (revealed === undefined || document.hidden) return;
    value = revealed;
    timer = window.setTimeout(hide, VISIBLE);
  }

  async function copy() {
    const isCopied = await vault.attempt(() => api.copyValue(id).then(() => true));
    if (isCopied) vault.say(`${name} copied. The clipboard is cleared in 30 seconds`);
  }

  function hideWithWindow() {
    if (document.hidden) hide();
  }

  onDestroy(hide);
</script>

<svelte:document onvisibilitychange={hideWithWindow} />

<div>
  {#if value === null}
    <span class="dots" aria-label="Hidden value">••••••••••••</span>
  {:else}
    <code>{value === "" ? "(empty)" : value}</code>
  {/if}
  <button aria-label="{value === null ? 'Reveal' : 'Hide'} {name}" onclick={toggle}>
    {value === null ? "Reveal" : "Hide"}
  </button>
  <button class="copy" aria-label="Copy {name}" title="Copy" onclick={copy}>
    <Icon name="copy" size={14} />
  </button>
</div>

<style>
  div {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 8px;
    min-width: 0;
  }

  .dots {
    margin-right: 4px;
    font-size: 11px;
    letter-spacing: 1.5px;
  }

  code {
    max-height: 120px;
    overflow: auto;
    font-size: 13px;
    text-align: right;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    user-select: text;
    cursor: text;
  }

  button {
    display: grid;
    flex: none;
    place-items: center;
    height: 24px;
    padding: 0 10px;
    border: 1px solid var(--outline);
    border-radius: 9px;
    font-size: 12.5px;
    font-weight: 600;
  }

  .copy {
    width: 26px;
    padding: 0;
  }
</style>
