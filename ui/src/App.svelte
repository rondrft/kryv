<script lang="ts">
  import { vault } from "./lib/vault.svelte";

  void vault.start();
</script>

<!-- The system menu offers to copy, print or save what is on the screen. -->
<svelte:window oncontextmenu={(event) => event.preventDefault()} />

<main class="panel content" data-tauri-drag-region></main>

<div class="notice" role="status">
  {#if vault.notice}
    <p class={["pill", { error: vault.notice.isError }]}>
      <span class={["dot", vault.notice.isError ? "warning" : "good"]}></span>
      {vault.notice.text}
    </p>
  {/if}
</div>

<style>
  .notice {
    position: fixed;
    inset: auto 0 32px;
    display: grid;
    justify-items: center;
    padding: 0 32px;
    pointer-events: none;
  }

  .notice p {
    max-width: 640px;
    height: auto;
    padding: 10px 16px;
    background: var(--raised);
    box-shadow: 0 12px 32px rgb(0 0 0 / 0.3);
    animation: enter 160ms ease-out;
    overflow-wrap: anywhere;
  }
</style>
