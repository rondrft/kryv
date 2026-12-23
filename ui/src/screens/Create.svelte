<script lang="ts">
  import Gate from "../components/Gate.svelte";
  import NewPassword from "../components/NewPassword.svelte";
  import { api } from "../lib/api";
  import { vault } from "../lib/vault.svelte";

  let password = $state("");
  let isReady = $state(false);
  let isBusy = $state(false);

  async function create(event: SubmitEvent) {
    event.preventDefault();
    isBusy = true;
    const creating = vault.attempt(() => api.createVault(password));
    password = "";
    const key = await creating;
    isBusy = false;
    if (key) vault.screen = { name: "recoveryKey", key };
  }
</script>

<Gate
  title="Create your vault"
  text="Everything is encrypted on this device. Choose a long password only you know."
  step="Step 1 of 2"
  width={460}
>
  <form onsubmit={create}>
    <NewPassword bind:password bind:isReady focus />
    <button class="button primary large" disabled={!isReady || isBusy}>
      {isBusy ? "Creating…" : "Create vault"}
    </button>
  </form>
  <p>
    Kryv cannot reset this password. If you lose it, only the recovery key opens your vault.
  </p>
  <button
    class="link"
    onclick={() => (vault.screen = { name: "restore", step: "backup", isFresh: true })}
  >
    Restore a backup instead
  </button>
  <button class="link" onclick={() => (vault.screen = { name: "signIn" })}>
    Bring the vault of my account
  </button>
</Gate>

<style>
  form {
    width: 100%;
  }

  .button {
    width: 100%;
    margin-top: 18px;
  }

  p {
    margin: 22px 0 10px;
    color: var(--faint);
    font-size: 13px;
    text-wrap: balance;
  }
</style>
