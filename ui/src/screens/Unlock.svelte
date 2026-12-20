<script lang="ts">
  import Gate from "../components/Gate.svelte";
  import Icon from "../components/Icon.svelte";
  import PasswordField from "../components/PasswordField.svelte";
  import { api } from "../lib/api";
  import { vault } from "../lib/vault.svelte";

  let kind = $state<"password" | "recovery">("password");
  let secret = $state("");
  let error = $state("");
  let isBusy = $state(false);

  async function unlock(event: SubmitEvent) {
    event.preventDefault();
    if (!secret || isBusy) return;
    isBusy = true;
    error = "";
    const used = kind;
    const unlocking = vault.attempt(
      () => api.unlock({ kind: used, secret }).then(() => true),
      (failure) => {
        if (failure.kind !== "credentials") return false;
        error = used === "password" ? "That password is not right" : "That recovery key is not right";
        return true;
      },
    );
    secret = "";
    const isUnlocked = await unlocking;
    isBusy = false;
    if (!isUnlocked) return;
    vault.canResetPassword = used === "recovery";
    await vault.unlocked();
  }

  function change() {
    kind = kind === "password" ? "recovery" : "password";
    secret = "";
    error = "";
  }
</script>

<Gate
  title="Unlock your vault"
  text={kind === "password"
    ? "Enter your master password to open your projects."
    : "Enter the recovery key that you saved when you created the vault."}
>
  <form onsubmit={unlock}>
    {#key kind}
      <PasswordField
        label={kind === "password" ? "Master password" : "Recovery key"}
        placeholder={kind === "password" ? "Master password" : "XXXX-XXXX-XXXX-…"}
        isKey={kind === "recovery"}
        focus
        bind:value={secret}
      />
    {/key}
    <p class="error-text" role="alert">{error}</p>
    <button class="button primary large" disabled={isBusy}>
      {isBusy ? "Unlocking…" : "Unlock"}
    </button>
  </form>
  <button class="link" onclick={change}>
    {kind === "password" ? "Forgot your password? Use recovery key" : "Use the master password"}
  </button>
  <p class="foot"><Icon name="lock" size={14} /> Locks itself after 15 minutes without use</p>
</Gate>

<style>
  form {
    width: 100%;
  }

  .error-text:not(:empty) {
    margin-top: 10px;
    text-align: left;
  }

  .button {
    width: 100%;
    margin: 18px 0 22px;
  }

  .foot {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    width: 100%;
    margin-top: 20px;
    padding-top: 18px;
    border-top: 1px solid var(--line);
    color: var(--faint);
    font-size: 13px;
  }
</style>
