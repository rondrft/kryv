<script lang="ts">
  import { onDestroy } from "svelte";
  import NewPassword from "../components/NewPassword.svelte";
  import PasswordField from "../components/PasswordField.svelte";
  import ThemeToggle from "../components/ThemeToggle.svelte";
  import { api, type Proof } from "../lib/api";
  import { vault } from "../lib/vault.svelte";

  let kind = $state<"password" | "recovery">("password");
  let secret = $state("");
  let password = $state("");
  let isReady = $state(false);
  let isBusy = $state(false);
  let error = $state("");

  function clear() {
    secret = "";
    password = "";
  }

  onDestroy(clear);

  async function change(event: SubmitEvent) {
    event.preventDefault();
    isBusy = true;
    error = "";
    const proof: Proof = vault.canResetPassword ? { kind: "recentRecovery" } : { kind, secret };
    const changing = vault.attempt(
      () => api.changePassword(proof, password).then(() => true),
      (failure) => {
        if (failure.kind !== "credentials") return false;
        error = kind === "password" ? "That password is not right" : "That recovery key is not right";
        return true;
      },
    );
    clear();
    const isChanged = await changing;
    isBusy = false;
    if (!isChanged) return;
    vault.canResetPassword = false;
    vault.say("Your master password has changed");
  }

  async function save() {
    isBusy = true;
    if (await vault.attempt(() => api.exportBackup())) vault.say("Backup saved");
    isBusy = false;
  }
</script>

<header data-tauri-drag-region>
  <div data-tauri-drag-region>
    <h1>Security</h1>
    <p class="muted">Your password, your recovery key and your backups</p>
  </div>
  <ThemeToggle />
</header>

<div class="columns">
  <section class="card">
    <h2>Master password</h2>
    <p class="muted">
      {vault.canResetPassword
        ? "You have just used your recovery key, so you can choose a new password now."
        : "Changing it does not change your recovery key."}
    </p>
    <form onsubmit={change}>
      {#if !vault.canResetPassword}
        {#key kind}
          <PasswordField
            label={kind === "password" ? "Current password" : "Recovery key"}
            placeholder={kind === "password" ? "Current password" : "XXXX-XXXX-XXXX-…"}
            isKey={kind === "recovery"}
            bind:value={secret}
          />
        {/key}
        <button
          type="button"
          class="link"
          onclick={() => {
            kind = kind === "password" ? "recovery" : "password";
            secret = "";
            error = "";
          }}
        >
          {kind === "password" ? "Use recovery key" : "Use the current password"}
        </button>
        <p class="error-text" role="alert">{error}</p>
      {/if}
      <NewPassword label="New password" bind:password bind:isReady />
      <button
        class="button primary"
        disabled={!isReady || isBusy || (!vault.canResetPassword && !secret)}
      >
        Change password
      </button>
    </form>
  </section>

  <section class="card">
    <h2>Backup</h2>
    <p class="muted">
      A copy of the whole vault, encrypted like the original. It opens with the master password or
      the recovery key that the vault has now, also after you change the password here.
    </p>
    <button class="button primary" disabled={isBusy} onclick={save}>Export backup…</button>
  </section>
</div>

<style>
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-bottom: 22px;
  }

  header p {
    margin-top: 4px;
    font-size: 15px;
  }

  h1,
  header p {
    pointer-events: none;
  }

  .columns {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    align-items: start;
    gap: 16px;
  }

  section {
    padding: 22px;
  }

  section > p {
    margin: 4px 0 18px;
  }

  form .link {
    display: block;
    margin: 8px 0;
  }

  .error-text {
    margin-bottom: 10px;
  }

  form .button {
    margin-top: 18px;
  }

  @media (max-width: 1080px) {
    .columns {
      grid-template-columns: 1fr;
    }
  }
</style>
