<script lang="ts">
  import { api } from "../lib/api";
  import { ago, megabytes } from "../lib/text";
  import { updates } from "../lib/updates.svelte";
  import { vault } from "../lib/vault.svelte";
  import Dialog from "./Dialog.svelte";
  import Switch from "./Switch.svelte";

  let isBusy = $state(false);
  let isAsking = $state(false);
  let error = $state("");

  const current = $derived(updates.current);
  const found = $derived(current?.found ?? null);

  const status = $derived.by(() => {
    if (!current) return "";
    if (current.problem) return `It could not be checked: ${current.problem}.`;
    if (found) return `Kryv ${found.version} is available.`;
    if (current.lastCheck === null) return "Not checked yet.";
    return `You have the latest version. Checked ${ago(current.lastCheck, Date.now())}.`;
  });

  async function check() {
    isBusy = true;
    // The card says what failed.
    await vault.attempt(
      () => api.checkUpdates(),
      () => true,
    );
    await updates.refresh();
    isBusy = false;
  }

  async function choose(automatic: boolean) {
    await vault.attempt(() => api.setAutomaticUpdates(automatic));
    await updates.refresh();
  }

  async function install(event: SubmitEvent) {
    event.preventDefault();
    if (!found || isBusy) return;
    isBusy = true;
    error = "";
    const isStarted = await vault.attempt(
      () => api.installUpdate(found.version).then(() => true),
      (failure) => {
        error = failure.message.charAt(0).toUpperCase() + failure.message.slice(1);
        return true;
      },
    );
    isBusy = false;
    if (!isStarted) return;
    isAsking = false;
    vault.say("The installer is open. It closes Kryv and opens it again");
  }
</script>

{#if current?.isSupported}
  <section class="card">
    <h2>Updates</h2>
    <p class="muted">This is Kryv {current.version}. <span role="status">{status}</span></p>
    {#if found}
      <button class="button primary" onclick={() => ((error = ""), (isAsking = true))}>
        See Kryv {found.version}…
      </button>
    {:else}
      <button class="button" disabled={isBusy} onclick={check}>
        {isBusy ? "Checking…" : "Check now"}
      </button>
    {/if}
    <div class="switch">
      <Switch label="Check once a day" checked={current.isAutomatic} onchange={choose} />
    </div>
    <p class="muted">
      It downloads a public list of versions. Nothing about you or your vault is sent, although the
      server sees your IP address. Nothing is installed until you accept it.
    </p>
  </section>
{/if}

{#if isAsking && found}
  <Dialog title="Install Kryv {found.version}?" onclose={() => (isAsking = false)}>
    <p>
      It downloads {megabytes(found.size)}, checks that they come from Kryv, and opens the installer,
      which closes Kryv. Your vault stays as it is.
    </p>
    {#if found.notes.length > 0}
      <h3>What changes</h3>
      <div class="notes">
        {#each found.notes as line, at (at)}<p>{line}</p>{/each}
      </div>
    {/if}
    <p class="error-text" role="alert">{error}</p>
    <form id="update-question" onsubmit={install}></form>
    {#snippet actions()}
      <button class="button primary" form="update-question" disabled={isBusy}>
        {isBusy ? "Downloading…" : "Download and install"}
      </button>
    {/snippet}
  </Dialog>
{/if}

<style>
  section {
    min-width: 0;
    padding: clamp(14px, 3vw, 22px);
  }

  section > p {
    margin: 4px 0 16px;
    line-height: 1.5;
  }

  section > p:last-child {
    margin-bottom: 0;
  }

  .switch {
    margin: 16px 0 12px;
  }

  h3 {
    margin-top: 14px;
    font-size: 14px;
    font-weight: 600;
  }

  .notes {
    margin-top: 6px;
    overflow-wrap: anywhere;
    line-height: 1.5;
  }

  .notes p {
    min-height: 1.5em;
  }

  .error-text:empty,
  form:empty {
    display: none;
  }
</style>
