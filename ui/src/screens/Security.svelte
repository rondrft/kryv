<script lang="ts">
  import { onDestroy } from "svelte";
  import Choice from "../components/Choice.svelte";
  import NewPassword from "../components/NewPassword.svelte";
  import PasswordField from "../components/PasswordField.svelte";
  import ThemeToggle from "../components/ThemeToggle.svelte";
  import { api, type Proof } from "../lib/api";
  import { appearance, setAppearance } from "../lib/appearance.svelte";
  import { LABELS } from "../lib/tour";
  import { vault } from "../lib/vault.svelte";
  import { welcome } from "../lib/welcome.svelte";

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
      () => api.changePassword(proof, password),
      (failure) => {
        if (failure.kind !== "credentials") return false;
        error = kind === "password" ? "That password is not right" : "That recovery key is not right";
        return true;
      },
    );
    clear();
    const isOldErased = await changing;
    isBusy = false;
    if (isOldErased === undefined) return;
    vault.canResetPassword = false;
    if (isOldErased) vault.say("Your master password has changed");
    else {
      vault.say(
        "Your master password has changed, but vault.db-wal may keep the key of the old one until every program that uses Kryv is closed",
        true,
      );
    }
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
  <section class="card password">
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

  <section class="card">
    <h2>Appearance</h2>
    <label class="switch">
      <span>Translucent background</span>
      <input
        type="checkbox"
        role="switch"
        checked={appearance.current.translucent}
        disabled={appearance.obstacle !== null}
        onchange={({ currentTarget }) => setAppearance({ translucent: currentTarget.checked })}
      />
    </label>
    <p class="muted">
      {#if appearance.obstacle === "system"}
        This version of Windows has no translucent windows, so Kryv uses solid colors.
      {:else if appearance.obstacle === "setting"}
        “Transparency effects” is off in Windows, so Kryv uses solid colors.
      {:else}
        Acrylic blurs what is behind the window. Mica Alt takes the tones of your wallpaper and uses
        less graphics power.
      {/if}
    </p>
    <Choice
      label="Material"
      options={[
        { value: "acrylic", label: "Acrylic" },
        { value: "mica", label: "Mica Alt" },
      ]}
      value={appearance.current.material}
      disabled={appearance.obstacle !== null || !appearance.current.translucent}
      onchoose={(material) => setAppearance({ material })}
    />
  </section>

  <section class="card">
    <h2>{LABELS.replayTitle}</h2>
    <p class="muted">{LABELS.replayText}</p>
    <button class="button" onclick={() => welcome.replay()}>{LABELS.replay}</button>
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
    grid-template-rows: auto 1fr;
    align-items: start;
    gap: 16px;
  }

  section {
    padding: 22px;
  }

  .password {
    grid-row: span 2;
  }

  .switch {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-top: 14px;
    font-weight: 500;
  }

  .switch input {
    position: relative;
    width: 40px;
    height: 23px;
    margin: 0;
    border-radius: 12px;
    background: var(--outline);
    appearance: none;
  }

  .switch input:checked {
    background: var(--accent);
  }

  .switch input:disabled {
    opacity: 0.5;
  }

  .switch input::after {
    position: absolute;
    inset: 3px auto auto 3px;
    width: 17px;
    height: 17px;
    border-radius: 50%;
    background: #ffffff;
    content: "";
    transition: transform 160ms var(--ease);
  }

  .switch input:checked::after {
    transform: translateX(17px);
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
