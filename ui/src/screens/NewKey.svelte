<script lang="ts">
  import Gate from "../components/Gate.svelte";
  import KeyGroups from "../components/KeyGroups.svelte";
  import { api } from "../lib/api";
  import { vault } from "../lib/vault.svelte";

  let { secretKey, recoveryKey }: { secretKey: string; recoveryKey: string } = $props();

  let typedSecret = $state("");
  let typedRecovery = $state("");
  let isBusy = $state(false);

  const isLast = (typed: string, key: string) => typed.trim().toUpperCase() === key.split("-").at(-1);
  const isConfirmed = $derived(isLast(typedSecret, secretKey) && isLast(typedRecovery, recoveryKey));

  async function save() {
    isBusy = true;
    if (await vault.attempt(() => api.saveKit())) {
      vault.say("Recovery kit saved with the Secret Key. Write down the recovery key too");
    }
    isBusy = false;
  }

  async function finish(event: SubmitEvent) {
    event.preventDefault();
    if (!isConfirmed || isBusy) return;
    isBusy = true;
    if (await vault.attempt(() => api.confirmNewKey().then(() => true))) {
      await vault.refresh();
      vault.screen = { name: "account", isKeySaved: true };
    }
    isBusy = false;
  }

  async function cancel() {
    if (!(await vault.attempt(() => api.cancelNewKey().then(() => true)))) return;
    vault.screen = { name: "account" };
    vault.say("Nothing has changed. The keys that you had stay valid");
    await vault.refresh();
  }
</script>

<Gate
  title="Save your new keys"
  text="They take the place of the ones that you have when the change ends. Until then, keep both."
  width={460}
>
  <KeyGroups label="Secret Key" value={secretKey} />
  <button class="button large" disabled={isBusy} onclick={save}>Save recovery kit…</button>
  <div class="second"><KeyGroups label="Recovery key" value={recoveryKey} /></div>
  <form onsubmit={finish}>
    <label class="field">
      <span>Type the last group of the Secret Key</span>
      <input
        class="input mono"
        maxlength="16"
        autocomplete="off"
        spellcheck="false"
        placeholder="Last group"
        bind:value={typedSecret}
      />
    </label>
    <label class="field">
      <span>Type the last group of the recovery key</span>
      <input
        class="input mono"
        maxlength="16"
        autocomplete="off"
        spellcheck="false"
        placeholder="Last group"
        bind:value={typedRecovery}
      />
    </label>
    <button class="button primary large" disabled={!isConfirmed || isBusy}>I saved both, continue</button>
  </form>
  <button class="link" onclick={cancel}>Cancel, and keep the ones that I have</button>
  <p>
    The recovery kit has only the Secret Key. Keep both keys outside this PC. Backups made before this
    change open with the previous recovery key.
  </p>
</Gate>

<style>
  form {
    display: grid;
    gap: 14px;
    width: 100%;
    margin-top: 22px;
  }

  .second {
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

  .link {
    margin-top: 14px;
  }

  p {
    margin-top: 22px;
    color: var(--faint);
    font-size: 13px;
  }
</style>
