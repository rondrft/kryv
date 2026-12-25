<script lang="ts">
  import { onDestroy } from "svelte";
  import { fade } from "svelte/transition";
  import { api } from "../lib/api";
  import { VISIBLE } from "../lib/draft.svelte";
  import { ease } from "../lib/motion";
  import { secret } from "../lib/shield";
  import { vault } from "../lib/vault.svelte";
  import Icon from "./Icon.svelte";

  const FADE = { duration: 120, easing: ease };

  interface Props {
    /** The variable. */
    id: string;
    name: string;
    /** A previous value, instead of the current one. */
    version?: string;
    /** One of the two values of a conflict, instead of the current one. */
    side?: "mine" | "theirs";
  }

  let { id, name, version, side }: Props = $props();

  let value = $state.raw<string | null>(null);
  let timer = 0;

  function hide() {
    clearTimeout(timer);
    value = null;
  }

  async function toggle() {
    if (value !== null) return hide();
    const revealed = await vault.attempt(() => {
      if (side) return api.revealConflict(id, side === "mine");
      return version ? api.revealVersion(id, version) : api.revealValue(id);
    });
    if (revealed === undefined || document.hidden) return;
    value = revealed;
    timer = window.setTimeout(hide, VISIBLE);
  }

  async function copy() {
    const isCopied = await vault.attempt(() => api.copyValue(id).then(() => true));
    if (isCopied) vault.say(`${name} copied. The clipboard is cleared in 30 seconds`);
  }

  /** Nothing fades in a window that nobody sees, so the value would stay. */
  const leaving = () => ({ ...FADE, duration: document.hidden || vault.isConcealed ? 0 : 120 });

  function hideWithWindow() {
    if (document.hidden) hide();
  }

  $effect(() => {
    if (vault.isConcealed) hide();
  });

  onDestroy(hide);
</script>

<svelte:document onvisibilitychange={hideWithWindow} />

<div>
  <span class="value">
    {#if value === null}
      <span class="dots" aria-label="Hidden value" transition:fade={FADE}>
        ••••••••••••
      </span>
    {:else}
      <code in:fade={FADE} out:fade={leaving()} {@attach secret}>
        {value === "" ? "(empty)" : value}
      </code>
    {/if}
  </span>
  <button aria-label="{value === null ? 'Reveal' : 'Hide'} {name}" onclick={toggle}>
    {value === null ? "Reveal" : "Hide"}
  </button>
  {#if !version && !side}
    <button class="copy" aria-label="Copy {name}" title="Copy" onclick={copy}>
      <Icon name="copy" size={14} />
    </button>
  {/if}
</div>

<style>
  div {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 8px;
    min-width: 0;
  }

  .value {
    display: grid;
    min-width: 0;
    align-items: center;
    justify-items: end;
  }

  .value > * {
    grid-area: 1 / 1;
  }

  .dots {
    max-width: 100%;
    margin-right: 4px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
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
