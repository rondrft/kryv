<script lang="ts">
  import { onDestroy } from "svelte";
  import { api, type EnvFile, type Failure, type Variable } from "../lib/api";
  import { Draft, isName } from "../lib/draft.svelte";
  import { vault } from "../lib/vault.svelte";
  import Dialog from "./Dialog.svelte";
  import ValueEditor from "./ValueEditor.svelte";

  interface Props {
    file: EnvFile;
    /** The variable to edit, as the user saw it. Missing to add one. */
    variable?: Variable;
    onclose: () => void;
    ondone: (notice: string) => void;
    /** Once the dialog has left the page, so that the focus can go back to it. */
    ongone?: () => void;
  }

  let { file, variable, onclose, ondone, ongone }: Props = $props();

  // The dialog is about what the user opened, even if the page changes behind it.
  // svelte-ignore state_referenced_locally
  const original = variable;
  // svelte-ignore state_referenced_locally
  const { id: fileId, name: fileName } = file;

  let editor = $state<ReturnType<typeof ValueEditor>>();
  let name = $state("");
  let description = $state(original?.description ?? "");
  let isBusy = $state(false);
  let isDeleting = $state(false);
  let error = $state("");
  const draft = new Draft(() => editor?.conceal());
  if (!original) draft.replace();

  onDestroy(() => ongone?.());

  function fail(failure: Failure) {
    if (failure.kind === "locked") return false;
    const text = failure.message;
    error = `${text.charAt(0).toUpperCase()}${text.slice(1)}.`;
    if (failure.kind === "stale") error += " Close this and open it again to see how it is now.";
    return true;
  }

  async function run(action: () => Promise<void>, notice: string) {
    if (isBusy) return;
    isBusy = true;
    error = "";
    const isDone = await vault.attempt(() => action().then(() => true), fail);
    isBusy = false;
    if (isDone) ondone(notice);
  }

  async function save() {
    if (!original) {
      if (!isName(name)) {
        error = "Use only letters without accents, digits, “_”, “.” and “-” in the name.";
        return;
      }
      const value = draft.value ?? "";
      const action = () => api.addVariable(fileId, name, value, description);
      return run(action, `${name} added to the vault`);
    }
    const newDescription = description === (original.description ?? "") ? null : description;
    const { value } = draft;
    if (value === null && newDescription === null) return onclose();
    const action = () => api.editVariable(original.id, original.rev, value, newDescription);
    await run(action, `${original.key} saved. The previous value is in its history`);
  }

  function remove() {
    if (!original) return;
    const { id, rev, key } = original;
    void run(() => api.deleteVariable(id, rev), `${key} deleted from the vault`);
  }

  async function reveal() {
    if (!original) return undefined;
    error = "";
    return vault.attempt(() => api.revealValue(original.id), fail);
  }
</script>

{#if original && isDeleting}
  <Dialog title="Delete {original.key}?" onclose={() => (isDeleting = false)}>
    <p>
      It is removed from {fileName} in the vault, and from the file the next time it is written. You
      can undo it until you make another change or the vault locks.
    </p>
    {#if error}<p class="error-text" role="alert">{error}</p>{/if}
    {#snippet actions()}
      <button class="button primary" disabled={isBusy} onclick={remove}>Delete</button>
    {/snippet}
  </Dialog>
{:else}
  <Dialog title={original ? `Edit ${original.key}` : `Add a variable to ${fileName}`} {onclose}>
    <form
      id="variable-form"
      onsubmit={(event) => {
        event.preventDefault();
        void save();
      }}
    >
      {#if !original}
        <label class="field">
          <span>Name</span>
          <input
            class="input mono"
            maxlength="256"
            autocomplete="off"
            autocapitalize="off"
            spellcheck="false"
            bind:value={name}
          />
        </label>
      {/if}
      <ValueEditor
        bind:this={editor}
        {draft}
        onreveal={original ? reveal : undefined}
        onsubmit={save}
      />
      <label class="field">
        <span>Description</span>
        <input class="input" maxlength="500" autocomplete="off" bind:value={description} />
      </label>
      {#if error}<p class="error-text" role="alert">{error}</p>{/if}
    </form>
    {#snippet actions()}
      {#if original}
        <button class="button" disabled={isBusy} onclick={() => (isDeleting = true)}>
          Delete…
        </button>
      {/if}
      <button class="button primary" type="submit" form="variable-form" disabled={isBusy}>
        {original ? "Save" : "Add"}
      </button>
    {/snippet}
  </Dialog>
{/if}

<style>
  form {
    display: grid;
    gap: 18px;
    padding-top: 6px;
  }

  .mono {
    font-size: 13.5px;
  }
</style>
