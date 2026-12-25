<script lang="ts">
  import { onDestroy } from "svelte";
  import { openingError } from "../lib/account";
  import { api, type JoinProof, type Method, type Next } from "../lib/api";
  import { ago } from "../lib/text";
  import { vault, type Screen } from "../lib/vault.svelte";
  import MethodChoice from "./MethodChoice.svelte";
  import NewPassword from "./NewPassword.svelte";
  import PasswordField from "./PasswordField.svelte";
  import Switch from "./Switch.svelte";

  /** `known` is the server that this vault already uses, and `next` where to go at the end. */
  let { known = "", next }: { known?: string; next: Screen } = $props();

  // The user can write another one.
  // svelte-ignore state_referenced_locally
  let server = $state(known);
  let method = $state<Method>("github");
  let isWaiting = $state(false);
  let isBusy = $state(false);
  let step = $state.raw<Next | null>(null);

  let kind = $state<"password" | "recovery">("password");
  let password = $state("");
  let secretKey = $state("");
  let isReady = $state(false);
  let usesSecretKey = $state(true);
  let hasNoKey = $state(false);
  let isReplacing = $state(false);
  let error = $state("");

  function clear() {
    password = "";
    secretKey = "";
  }

  onDestroy(() => {
    clear();
    // The server gives this computer a place, which has to be given back if nothing uses it.
    if (isWaiting || step) void api.cancelSignIn();
  });

  async function start(event: SubmitEvent) {
    event.preventDefault();
    isWaiting = true;
    const address = server.trim().replace(/\/+$/, "");
    const result = await vault.attempt(() => api.signIn(address, method, false));
    isWaiting = false;
    if (result) await follow(result);
  }

  async function follow(result: Next) {
    // What was answered was about another sign-in, perhaps to another server.
    kind = "password";
    hasNoKey = false;
    isReplacing = false;
    step = result;
    if (result.kind === "connected") await finish("This PC is signed in again");
  }

  async function replace(device: string) {
    isBusy = true;
    const result = await vault.attempt(() => api.replaceDevice(device));
    isBusy = false;
    step = null;
    if (result) await follow(result);
  }

  async function cancel() {
    step = null;
    error = "";
    clear();
    await vault.attempt(() => api.cancelSignIn());
  }

  async function finish(text: string, key: string | null = null) {
    step = null;
    if (key) vault.screen = { name: "secretKey", key, next };
    else vault.screen = next;
    vault.say(text);
    await vault.check();
  }

  async function turnOn(event: SubmitEvent) {
    event.preventDefault();
    if (!password || isBusy) return;
    isBusy = true;
    error = "";
    const turning = vault.attempt(
      () => api.turnOnSync(password, usesSecretKey).then((key) => ({ key })),
      (failure) => {
        error = openingError(failure, false, false) ?? "";
        return error !== "";
      },
    );
    clear();
    const result = await turning;
    isBusy = false;
    if (result) await finish("Your vault is being synchronized", result.key);
  }

  async function join(event: SubmitEvent) {
    event.preventDefault();
    if (step?.kind !== "join" || isBusy) return;
    const { needsSecretKey, replaces } = step;
    isBusy = true;
    error = "";
    const usesRecovery = kind === "recovery";
    const proof: JoinProof = usesRecovery
      ? { kind: "recovery", recovery: secretKey, newPassword: password }
      : { kind: "password", password, secretKey: needsSecretKey ? secretKey : null, isWithoutSecretKey: hasNoKey };
    const joining = vault.attempt(
      () => api.joinAccount(proof, replaces && isReplacing),
      (failure) => {
        error = openingError(failure, usesRecovery, needsSecretKey) ?? "";
        return error !== "";
      },
    );
    clear();
    const joined = await joining;
    if (joined) {
      // The projects arrive now, so that the next screen can look for their folders.
      await vault.attempt(() => api.synchronize());
      const text = joined.previous
        ? `The vault of your account is here. The previous one is ${joined.previous}`
        : "The vault of your account is here";
      await finish(text, joined.secretKey);
    }
    isBusy = false;
  }
</script>

{#if isWaiting}
  <div class="waiting" role="status">
    <strong>Continue in your browser</strong>
    <p class="muted">Kryv has opened the page of the server. Come back when it says so.</p>
    <button class="button" onclick={cancel}>Cancel</button>
  </div>
{:else if !step || step.kind === "connected"}
  <form onsubmit={start}>
    <label class="field">
      <span>Server</span>
      <input
        class="input"
        maxlength="256"
        autocomplete="off"
        spellcheck="false"
        placeholder="https://"
        bind:value={server}
      />
    </label>
    <div class="field">
      <span>Sign in with</span>
      <MethodChoice bind:method />
    </div>
    <button class="button primary large" disabled={!server.trim()}>Continue in the browser</button>
  </form>
{:else if step.kind === "full"}
  <div class="step">
    <p>
      Your plan includes {step.most} {step.most === 1 ? "computer" : "computers"}, and all of them
      are in use. Choose the one to remove. It keeps its copy of the vault, but it stops
      synchronizing.
    </p>
    <ul>
      {#each step.devices as device (device.id)}
        <li>
          <div>
            <strong>{device.name}</strong>
            <small class="muted">Last used {ago(device.seen, Date.now())}</small>
          </div>
          <button
            class="button"
            aria-label="Remove {device.name}"
            disabled={isBusy}
            onclick={() => replace(device.id)}
          >
            Remove
          </button>
        </li>
      {/each}
    </ul>
    <button class="link" onclick={cancel}>Cancel</button>
  </div>
{:else if step.kind === "turnOn"}
  <form onsubmit={turnOn}>
    <p>
      Signed in as <strong>{step.login}</strong>. The account has no vault yet, so it will keep an
      encrypted copy of this one.
    </p>
    <PasswordField
      label="Master password"
      placeholder="Master password"
      focus
      bind:value={password}
    />
    <Switch
      label="Protect it with a Secret Key too"
      checked={usesSecretKey}
      onchange={(checked) => (usesSecretKey = checked)}
    />
    <p class="muted">
      {usesSecretKey
        ? "Whoever steals the copy of the server cannot even try passwords. You need the key to open the vault on another computer."
        : "Without it, whoever steals the copy of the server can try passwords for as long as they want. Only a very strong password is accepted."}
    </p>
    <p class="error-text" role="alert">{error}</p>
    <button class="button primary large" disabled={!password || isBusy}>
      {isBusy ? "Preparing…" : "Start synchronizing"}
    </button>
    <button type="button" class="link" onclick={cancel}>Cancel</button>
  </form>
{:else}
  <form onsubmit={join}>
    <p>
      Signed in as <strong>{step.login}</strong>.
      {step.replaces
        ? "The account has another vault, and only one can be in use on this PC."
        : "Open the vault of the account to bring it here."}
    </p>
    {#key kind}
      {#if kind === "password"}
        <PasswordField
          label="Master password of the account"
          placeholder="Master password"
          focus
          bind:value={password}
        />
        {#if step.needsSecretKey}
          <PasswordField
            label="Secret Key"
            placeholder="In your recovery kit"
            isKey
            bind:value={secretKey}
          />
        {:else}
          <Switch
            label="I never had a Secret Key for this account"
            checked={hasNoKey}
            onchange={(checked) => (hasNoKey = checked)}
          />
          <p class="muted">
            The server says that this account does not use one. If you have a recovery kit with a
            Secret Key, stop here: the vault that it offers is not yours, and it could read what you
            add to it.
          </p>
        {/if}
      {:else}
        <PasswordField
          label="Recovery key"
          placeholder="XXXX-XXXX-XXXX-…"
          isKey
          focus
          bind:value={secretKey}
        />
        <div><NewPassword label="New master password" bind:password bind:isReady /></div>
        <p class="muted">
          The account gets this password and a new Secret Key. The ones that you lost stop working.
        </p>
      {/if}
    {/key}
    {#if step.replaces}
      <Switch
        label="Put the vault of this PC aside"
        checked={isReplacing}
        onchange={(checked) => (isReplacing = checked)}
      />
      <p class="muted">
        Its projects are not added to the account. It stays next to the new one, with its own
        password.
      </p>
    {/if}
    <p class="error-text" role="alert">{error}</p>
    <button
      class="button primary large"
      disabled={isBusy ||
        !password ||
        (step.replaces && !isReplacing) ||
        (kind === "recovery" ? !secretKey || !isReady : step.needsSecretKey ? !secretKey : !hasNoKey)}
    >
      {isBusy ? "Opening…" : "Open the vault"}
    </button>
    <button
      type="button"
      class="link"
      onclick={() => {
        kind = kind === "password" ? "recovery" : "password";
        error = "";
        clear();
      }}
    >
      {kind === "password" ? "Lost one of them? Use recovery key" : "Use the master password"}
    </button>
    <button type="button" class="link" onclick={cancel}>Cancel</button>
  </form>
{/if}

<style>
  form,
  .step,
  .waiting {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 14px;
    width: 100%;
    text-align: left;
    line-height: 1.5;
  }

  .waiting {
    justify-items: start;
  }

  .link {
    justify-self: center;
  }

  .step .link {
    justify-self: start;
  }

  .error-text:empty {
    display: none;
  }

  ul {
    padding: 0;
    list-style: none;
  }

  li {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    justify-content: space-between;
    gap: 8px 12px;
    padding: 10px 0;
    border-top: 1px solid var(--line);
  }

  li div {
    min-width: 0;
    overflow-wrap: anywhere;
  }

  li strong,
  li small {
    display: block;
  }
</style>
