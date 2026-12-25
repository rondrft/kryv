<script lang="ts">
  import Gate from "../components/Gate.svelte";
  import KeyGroups from "../components/KeyGroups.svelte";
  import { api } from "../lib/api";
  import { vault, type Screen } from "../lib/vault.svelte";

  /** `next` is where the user goes after saving the key. */
  let { secretKey, next }: { secretKey: string; next: Screen } = $props();

  let typed = $state("");
  let isSaving = $state(false);

  const isConfirmed = $derived(typed.trim().toUpperCase() === secretKey.split("-").at(-1));

  async function save() {
    isSaving = true;
    if (await vault.attempt(() => api.saveKit())) {
      vault.say("Recovery kit saved. Print it or move it to another place");
    }
    isSaving = false;
  }

  async function finish(event: SubmitEvent) {
    event.preventDefault();
    if (!isConfirmed) return;
    await vault.attempt(() => api.forgetNewKey());
    vault.screen = next;
    await vault.refresh();
  }
</script>

<Gate
  title="Save your Secret Key"
  text="On another computer you need it together with your master password. The server never sees it, so nobody there can try to guess your password."
  width={460}
>
  <KeyGroups label="Secret Key" value={secretKey} />
  <button class="button large" disabled={isSaving} onclick={save}>Save recovery kit…</button>
  <form onsubmit={finish}>
    <label class="field">
      <span>Type the last group to confirm that you saved it outside this PC</span>
      <input
        class="input mono"
        maxlength="16"
        autocomplete="off"
        spellcheck="false"
        placeholder="Last group"
        bind:value={typed}
      />
    </label>
    <button class="button primary large" disabled={!isConfirmed}>I saved it, continue</button>
  </form>
  <p>
    Kryv shows this key only once. If you lose it, your recovery key also opens the account, and
    while you have this PC you can create another Secret Key.
  </p>
</Gate>

<style>
  form {
    width: 100%;
    margin-top: 22px;
  }

  .input {
    text-transform: uppercase;
  }

  .input::placeholder {
    font-family: var(--sans);
    text-transform: none;
  }

  .button {
    width: 100%;
  }

  form .button {
    margin-top: 18px;
  }

  p {
    margin-top: 22px;
    color: var(--faint);
    font-size: 13px;
  }
</style>
