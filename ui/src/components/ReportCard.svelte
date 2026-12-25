<script lang="ts">
  import { api } from "../lib/api";
  import { vault } from "../lib/vault.svelte";
  import Dialog from "./Dialog.svelte";

  let report = $state<string | null>(null);
  let isBusy = $state(false);

  async function show() {
    isBusy = true;
    report = (await vault.attempt(api.diagnosticReport)) ?? null;
    isBusy = false;
  }

  async function copy() {
    if (await vault.attempt(() => api.copyReport().then(() => true))) vault.say("Report copied");
  }
</script>

<section class="card">
  <h2>Report a problem</h2>
  <p class="muted">
    A report with versions, sizes and what the checks found, to add to a bug report. It never has values, names,
    folders or accounts, and Kryv does not send it to anybody.
  </p>
  <button class="button" disabled={isBusy} onclick={show}>Show the report…</button>
</section>

{#if report !== null}
  <Dialog title="Diagnostic report" onclose={() => (report = null)}>
    <!-- It can be longer than the window, so the keyboard has to reach it. -->
    <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
    <pre class="mono" tabindex="0" role="region" aria-label="Diagnostic report">{report}</pre>
    {#snippet actions()}
      <button class="button" onclick={() => (report = null)}>Close</button>
      <button class="button primary" onclick={copy}>Copy</button>
    {/snippet}
  </Dialog>
{/if}

<style>
  pre {
    max-height: 45vh;
    padding: 14px;
    overflow: auto;
    border: 1px solid var(--edge);
    border-radius: 12px;
    background: var(--well);
    font-size: 12px;
    white-space: pre-wrap;
    user-select: text;
  }
</style>
