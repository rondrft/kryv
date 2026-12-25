<script lang="ts">
  import { onDestroy } from "svelte";
  import { Draft } from "../lib/draft.svelte";
  import { secret } from "../lib/shield";
  import { vault } from "../lib/vault.svelte";

  interface Props {
    /** Returns the stored value, or nothing if it cannot be read. Missing for a new variable. */
    onreveal?: () => Promise<string | undefined>;
    draft: Draft;
    onsubmit: () => void;
  }

  let { onreveal, draft, onsubmit }: Props = $props();

  let toggle = $state<HTMLButtonElement>();
  let area = $state<HTMLTextAreaElement>();

  /** The text is a property of the element, so it is never part of the markup. */
  const start = (element: HTMLTextAreaElement) => {
    area = element;
    element.value = draft.text;
    if (onreveal) element.focus();
    return () => {
      element.value = "";
      area = undefined;
    };
  };

  export function conceal() {
    // Otherwise the focus would go back to the start of the page.
    const isFocused = document.activeElement === area;
    draft.hide();
    if (isFocused) toggle?.focus();
  }

  async function show() {
    if (draft.isShown) return conceal();
    if (draft.isChanged || !onreveal) return draft.show();
    const value = await onreveal();
    if (value !== undefined && !document.hidden && !vault.isConcealed) draft.reveal(value);
  }

  function keydown(event: KeyboardEvent) {
    if (event.key === "Enter" && event.ctrlKey) {
      event.preventDefault();
      onsubmit();
    }
  }

  $effect(() => {
    if (vault.isConcealed) draft.clear();
  });

  onDestroy(() => draft.clear());
</script>

<svelte:document onvisibilitychange={() => document.hidden && conceal()} />

<div class="field">
  <span id="value-label">Value</span>
  {#if draft.isShown}
    <textarea
      class="input mono"
      rows="3"
      autocomplete="off"
      autocapitalize="off"
      spellcheck="false"
      aria-labelledby="value-label"
      aria-describedby="value-hint"
      oninput={({ currentTarget }) => draft.input(currentTarget.value)}
      onkeydown={keydown}
      {@attach start}
      {@attach secret}
    ></textarea>
  {:else}
    <p class="input masked">
      <span class="dots" aria-hidden="true">••••••••••••</span>
      <span>{draft.isChanged ? "Edited, hidden" : "Hidden"}</span>
    </p>
  {/if}
  <div class="tools">
    <button class="link" type="button" bind:this={toggle} onclick={show}>
      {draft.isShown ? "Hide value" : draft.isChanged || !onreveal ? "Show value" : "Reveal to edit"}
    </button>
    {#if onreveal && !draft.isShown && !draft.isChanged}
      <button class="link" type="button" onclick={() => draft.replace()}>
        Replace without revealing
      </button>
    {/if}
  </div>
  <p class="hint" id="value-hint">
    Write the value itself: quotes count as part of it, and it can have several lines. It is hidden
    again after 15 seconds without typing.
  </p>
</div>

<style>
  textarea,
  .masked {
    min-height: 82px;
    padding: 12px 16px;
    font-size: 13.5px;
    line-height: 19px;
  }

  textarea {
    height: auto;
    max-height: min(240px, 40vh);
    color: inherit;
    resize: vertical;
    overflow-wrap: anywhere;
  }

  .masked {
    display: flex;
    align-items: flex-start;
    gap: 12px;
    cursor: default;
  }

  .dots {
    font-size: 11px;
    letter-spacing: 1.5px;
  }

  .tools {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 14px;
    margin-left: -4px;
  }

  .hint {
    font-size: 13px;
  }
</style>
