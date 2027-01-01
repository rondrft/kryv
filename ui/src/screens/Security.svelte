<script lang="ts">
  import { onDestroy } from "svelte";
  import Choice from "../components/Choice.svelte";
  import NewPassword from "../components/NewPassword.svelte";
  import PasswordField from "../components/PasswordField.svelte";
  import Switch from "../components/Switch.svelte";
  import ReportCard from "../components/ReportCard.svelte";
  import UpdatesCard from "../components/UpdatesCard.svelte";
  import ThemeToggle from "../components/ThemeToggle.svelte";
  import { api, type Proof } from "../lib/api";
  import { appearance, setAppearance, system } from "../lib/appearance.svelte";
  import { LABELS } from "../lib/tour";
  import { vault } from "../lib/vault.svelte";
  import { welcome } from "../lib/welcome.svelte";

  let kind = $state<"password" | "recovery">("password");
  let secret = $state("");
  let password = $state("");
  let isReady = $state(false);
  let isBusy = $state(false);
  let error = $state("");

  let hidesSecrets = $state(true);
  void vault.attempt(async () => {
    hidesSecrets = await api.hidesSecrets();
  });

  async function chooseCapture(isOn: boolean) {
    hidesSecrets = isOn;
    await vault.attempt(() => api.setHidesSecrets(isOn));
  }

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
    <div class="theme">
      <Choice
        label="Theme"
        options={[
          { value: "system", label: system.isWindows ? "Like Windows" : "Like the system" },
          { value: "light", label: "Light" },
          { value: "dark", label: "Dark" },
        ]}
        value={appearance.current.theme ?? "system"}
        onchoose={(theme) => setAppearance({ theme: theme === "system" ? null : theme })}
      />
    </div>
    {#if system.isWindows}
    <div class="switch">
      <Switch
        label="Translucent background"
        checked={appearance.current.translucent}
        disabled={appearance.obstacle !== null}
        onchange={(translucent) => setAppearance({ translucent })}
      />
    </div>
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
    {/if}
  </section>

  <UpdatesCard />

  <section class="card">
    <h2>Screenshots</h2>
    {#if system.hidesSecrets}
    <div class="switch">
      <Switch
        label="Hide Kryv while a secret is shown"
        checked={hidesSecrets}
        onchange={chooseCapture}
      />
    </div>
    <p class="muted">
      While a value or a key is on the screen, the window is not in screenshots, recordings or shared
      screens. Turn it off if you use this PC from another one and the window disappears.
    </p>
    {:else}
    <p class="muted">
      This system cannot keep a window out of screenshots, recordings and shared screens. Look at what is on
      the screen before you show a value or a key.
    </p>
    {/if}
  </section>

  <section class="card">
    <h2>{LABELS.replayTitle}</h2>
    <p class="muted">{LABELS.replayText}</p>
    <button class="button" onclick={() => welcome.replay()}>{LABELS.replay}</button>
  </section>

  <ReportCard />
</div>

<style>
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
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
    min-width: 0;
    padding: clamp(14px, 3vw, 22px);
  }

  .password {
    grid-row: span 2;
  }

  .theme,
  .switch {
    margin-top: 14px;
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
