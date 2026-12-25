<script lang="ts">
  import { settle } from "../lib/motion";
  import { vault } from "../lib/vault.svelte";

  /** Another one, in front, shows the message. */
  let { isCovered = false }: { isCovered?: boolean } = $props();
</script>

<!-- It is always there, because a screen reader only announces what changes inside. -->
<div class="notice" role="status">
  {#if vault.notice && !isCovered}
    <p
      class={["pill", { error: vault.notice.isError }]}
      in:settle={{ y: 8, duration: 200 }}
      out:settle={{ y: 8, duration: 140 }}
    >
      <span class={["dot", vault.notice.isError ? "warning" : "good"]}></span>
      {vault.notice.text}
    </p>
  {/if}
</div>

<style>
  .notice {
    position: fixed;
    z-index: 2;
    inset: auto 0 clamp(12px, 4vh, 32px);
    display: grid;
    justify-items: center;
    padding: 0 16px;
    pointer-events: none;
  }

  p {
    max-width: min(640px, 100%);
    max-height: 60vh;
    height: auto;
    overflow: hidden;
    padding: 10px 16px;
    background: var(--raised);
    box-shadow: 0 12px 32px rgb(0 0 0 / 0.3);
    overflow-wrap: anywhere;
    white-space: normal;
  }
</style>
