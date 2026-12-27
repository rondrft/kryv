<script lang="ts">
  import { onDestroy } from "svelte";
  import Dialog from "../components/Dialog.svelte";
  import MethodChoice from "../components/MethodChoice.svelte";
  import PasswordField from "../components/PasswordField.svelte";
  import SignIn from "../components/SignIn.svelte";
  import Switch from "../components/Switch.svelte";
  import ThemeToggle from "../components/ThemeToggle.svelte";
  import Value from "../components/Value.svelte";
  import { lastChange, openingError, projectState, syncStatus, usage, used, warnings } from "../lib/account";
  import { api, type Conflict, type Device, type Method, type WaysIn } from "../lib/api";
  import { secret } from "../lib/shield";
  import { ago, count } from "../lib/text";
  import { vault } from "../lib/vault.svelte";

  type Question =
    | { kind: "remove"; device: Device }
    | { kind: "addPasskey" }
    | { kind: "removePasskey"; id: string; name: string }
    | { kind: "recoveryCodes" }
    | { kind: "github" }
    | { kind: "delete" }
    | { kind: "signOut" }
    | { kind: "secretKey"; isUsed: boolean }
    | { kind: "newKey" }
    | { kind: "finishKey" }
    | { kind: "acceptKey" }
    | { kind: "cancelKey" };

  /** The user has just saved the secrets of a new vault key. */
  let { isKeySaved = false }: { isKeySaved?: boolean } = $props();

  const account = $derived(vault.account);

  let now = $state(Date.now());
  let isSyncing = $state(false);
  let isBusy = $state(false);
  let conflicts = $state.raw<Conflict[]>([]);
  let devices = $state.raw<Device[] | null>(null);
  let ways = $state.raw<WaysIn | null>(null);
  let passkeyName = $state("");
  /** New recovery codes, while they are on the screen. */
  let codes = $state.raw<string[] | null>(null);
  let devicesProblem = $state("");
  let question = $state.raw<Question | null>(null);
  /** The server asks who the user is before some things. */
  let isProving = $state(false);
  let isWaiting = $state(false);
  let method = $state<Method>("github");
  let password = $state("");
  let secretKey = $state("");
  let hasNoKey = $state(false);
  let error = $state("");

  const status = $derived(account && syncStatus(account, isSyncing, now));
  const isSignedIn = $derived(account?.isSignedIn === true);
  const asksPassword = $derived(
    question !== null && ["secretKey", "newKey", "acceptKey"].includes(question.kind),
  );
  /** Whether something that the question needs is not written yet. */
  const isIncomplete = $derived(
    (asksPassword && !password) ||
      (question?.kind === "acceptKey" && !hasNoKey && !secretKey.trim()) ||
      (question?.kind === "addPasskey" && !passkeyName.trim()),
  );

  const clock = setInterval(() => (now = Date.now()), 30_000);
  onDestroy(() => {
    clearInterval(clock);
    close();
    codes = null;
  });

  $effect(() => {
    void vault.version;
    now = Date.now();
    if (account && account.conflicts > 0) void loadConflicts();
    else conflicts = [];
  });
  $effect(() => {
    if (isSignedIn) void loadDevices();
  });

  // Once, when the screen opens.
  // svelte-ignore state_referenced_locally
  if (isKeySaved) question = { kind: "finishKey" };

  async function loadConflicts() {
    conflicts = (await vault.attempt(() => api.conflicts())) ?? [];
  }

  async function loadDevices() {
    devicesProblem = "";
    const found = await vault.attempt(
      () => Promise.all([api.devices(), api.waysIn()]),
      (failure) => {
        if (failure.kind === "locked") return false;
        devicesProblem = failure.message;
        if (failure.kind === "signedOut") void vault.refresh();
        return true;
      },
    );
    if (found) [devices, ways] = found;
  }

  async function synchronize() {
    isSyncing = true;
    // The account says what failed.
    await vault.attempt(
      () => api.synchronize(),
      (failure) => failure.kind !== "locked",
    );
    isSyncing = false;
    await vault.refresh();
  }

  async function choose(project: string, isSynced: boolean) {
    await vault.attempt(() => api.setSynchronized(project, isSynced));
    await vault.refresh();
  }

  async function resolve(conflict: Conflict, keepMine: boolean) {
    isBusy = true;
    const isDone = await vault.attempt(() =>
      api.resolveConflict(conflict.id, keepMine).then(() => true),
    );
    isBusy = false;
    if (isDone) vault.say(`${conflict.key} decided. The other value is in its history`);
    await vault.refresh();
  }

  function title(asked: Question): string {
    switch (asked.kind) {
      case "remove":
        return `Remove ${asked.device.name}?`;
      case "addPasskey":
        return "Add a passkey";
      case "removePasskey":
        return `Remove the passkey ${asked.name}?`;
      case "recoveryCodes":
        return "Create recovery codes?";
      case "github":
        return "Disconnect GitHub?";
      case "delete":
        return "Delete your account?";
      case "signOut":
        return "Sign out on this PC?";
      case "secretKey":
        return asked.isUsed ? "Create a Secret Key?" : "Stop using the Secret Key?";
      case "newKey":
        return "Change the vault key?";
      case "finishKey":
        return "Change the vault key now?";
      case "acceptKey":
        return "Enter the new Secret Key";
      case "cancelKey":
        return "Forget the new vault key?";
    }
  }

  function verb(asked: Question): string {
    switch (asked.kind) {
      case "remove":
      case "removePasskey":
        return "Remove";
      case "addPasskey":
        return "Continue in the browser";
      case "recoveryCodes":
        return "Create";
      case "github":
        return "Disconnect";
      case "delete":
        return "Delete everything";
      case "signOut":
        return "Sign out";
      case "secretKey":
        return asked.isUsed ? "Create" : "Stop using it";
      case "newKey":
      case "acceptKey":
        return "Continue";
      case "finishKey":
        return "Change it";
      case "cancelKey":
        return "Forget it";
    }
  }

  function ask(next: Question) {
    error = "";
    password = "";
    secretKey = "";
    hasNoKey = false;
    passkeyName = "";
    isProving = false;
    question = next;
  }

  function close() {
    if (isWaiting) void api.cancelSignIn();
    question = null;
    password = "";
    secretKey = "";
  }

  async function answer(event: SubmitEvent) {
    event.preventDefault();
    if (!question || isBusy) return;
    isBusy = true;
    error = "";
    if (isProving && account) {
      isWaiting = true;
      const { server } = account;
      const proved = await vault.attempt(() => api.signIn(server, method, true));
      isWaiting = false;
      if (!proved || !question) {
        isBusy = false;
        return;
      }
      isProving = false;
    }
    await act(question);
    isBusy = false;
  }

  async function act(asked: Question) {
    const attempt = <T,>(action: () => Promise<T>) =>
      vault.attempt(
        () => action().then((result) => ({ result })),
        (failure) => {
          if (failure.kind === "signInAgain") {
            isProving = true;
            return true;
          }
          error = openingError(failure, false, asked.kind === "acceptKey") ?? "";
          return error !== "";
        },
      );
    if (asked.kind === "remove") {
      if (!(await attempt(() => api.revokeDevice(asked.device.id)))) return;
      close();
      vault.say(`${asked.device.name} was removed`);
      await loadDevices();
    } else if (asked.kind === "addPasskey") {
      if (!(await attempt(() => api.addPasskey(passkeyName)))) return;
      close();
      vault.say("Create the passkey in your browser, and come back when it is done");
    } else if (asked.kind === "removePasskey") {
      if (!(await attempt(() => api.removePasskey(asked.id)))) return;
      close();
      vault.say(`${asked.name} does not sign in any more`);
      await loadDevices();
    } else if (asked.kind === "recoveryCodes") {
      const done = await attempt(() => api.createRecoveryCodes());
      if (!done) return;
      close();
      codes = done.result;
      await loadDevices();
    } else if (asked.kind === "github") {
      if (!(await attempt(() => api.disconnectGithub()))) return;
      close();
      vault.say("GitHub does not sign in to this account any more");
      await loadDevices();
    } else if (asked.kind === "delete") {
      if (!(await attempt(() => api.deleteAccount()))) return;
      close();
      vault.say("Your account was deleted. Your projects are still here");
    } else if (asked.kind === "signOut") {
      const done = await attempt(() => api.signOut());
      if (!done) return;
      close();
      if (done.result) vault.say("Signed out. Your projects are still here");
      else vault.say("Signed out here, but the server could not be told. Remove this PC from another one", true);
    } else if (asked.kind === "newKey") {
      const typed = password;
      password = "";
      const done = await attempt(() => api.prepareNewKey(typed));
      // It may have found out that another computer changed something.
      if (!done) return void (await vault.refresh());
      close();
      vault.screen = { name: "newKey", ...done.result };
      return;
    } else if (asked.kind === "finishKey") {
      if (!(await attempt(() => api.finishNewKey()))) return void (await vault.refresh());
      close();
      vault.say("The vault key was changed. Your other computers will ask for the new Secret Key");
    } else if (asked.kind === "acceptKey") {
      const typed = [password, hasNoKey ? null : secretKey] as const;
      password = "";
      secretKey = "";
      if (!(await attempt(() => api.acceptNewKey(...typed)))) return void (await vault.refresh());
      close();
      vault.say("This PC has the new key. Its vault opens with the password of the account");
    } else if (asked.kind === "cancelKey") {
      if (!(await attempt(() => api.cancelNewKey()))) return;
      close();
      vault.say("Nothing has changed. Throw away the new keys, and keep the ones that you had");
    } else {
      const { isUsed } = asked;
      const typed = password;
      password = "";
      const done = await attempt(() => api.changeSecretKey(typed, isUsed));
      if (!done) return;
      close();
      if (done.result) {
        vault.screen = { name: "secretKey", key: done.result, next: { name: "account" } };
        return;
      }
      vault.say("The account opens with your master password alone");
    }
    await vault.refresh();
  }
</script>

<header data-tauri-drag-region>
  <div data-tauri-drag-region>
    <h1>Account</h1>
    <p class="muted">
      {account ? `${account.login} on ${account.server}` : "Keep your vault on more than one computer"}
    </p>
  </div>
  <ThemeToggle />
</header>

{#if account && status && isSignedIn}
  <section class="card sync">
    <span class={["dot", status.tone]}></span>
    <div class="about" role="status">
      <strong>{status.text}</strong>
      <p class="muted">{lastChange(account, now)}</p>
    </div>
    <button class="button primary" disabled={isSyncing} onclick={synchronize}>Synchronize now</button>
  </section>

  {#each warnings(account) as warning (warning)}
    <p class="card warning"><span class="dot warning"></span>{warning}</p>
  {/each}

  {#if conflicts.length > 0}
    <section class="card">
      <h2>{count(conflicts.length, "variable")} to decide</h2>
      <p class="muted">
        They changed here and on another computer. The value of the other computer is in use until you
        choose, and the one that you do not keep stays in the history.
      </p>
      <ul>
        {#each conflicts as conflict (conflict.id)}
          <li class="conflict">
            <div class="about">
              <strong class="mono">{conflict.key}</strong>
              <small class="muted">
                {conflict.project} · {conflict.file} · {ago(conflict.foundAt, now)}
                {#if conflict.otherKey}· here it was called {conflict.otherKey}{/if}
              </small>
            </div>
            {#each [true, false] as isMine (isMine)}
              {const place = isMine ? "this PC" : "the other computer"}
              <div class="side">
                <span class="muted">{isMine ? "This PC" : "Other computer"}</span>
                <Value id={conflict.id} name="{conflict.key} of {place}" side={isMine ? "mine" : "theirs"} />
                <button
                  class="button"
                  aria-label="Keep this: the value of {place} for {conflict.key}"
                  disabled={isBusy}
                  onclick={() => resolve(conflict, isMine)}
                >
                  Keep this
                </button>
              </div>
            {/each}
          </li>
        {/each}
      </ul>
    </section>
  {/if}

  <div class="columns">
    <section class="card">
      <h2>Projects</h2>
      <p class="muted">
        The server has {usage(used(account), account.mostProjects, "project")}, encrypted. The vault
        of this PC has no limit.
      </p>
      <ul>
        {#each account.projects as project (project.id)}
          {const state = $derived(projectState(project, account.leftOut))}
          <li>
            <div class="about">
              <strong>{project.name}</strong>
              <small class="muted"><span class={["dot", state.tone]}></span>{state.text}</small>
            </div>
            <Switch
              label="Synchronize {project.name}"
              isBare
              checked={project.state !== "excluded"}
              onchange={(checked) => choose(project.id, checked)}
            />
          </li>
        {:else}
          <li class="muted">There are no projects yet</li>
        {/each}
      </ul>
    </section>

    <div class="stack">
      <section class="card">
        <h2>{account.isFree ? "Free plan" : "Pro plan"}</h2>
        <dl>
          <dt>Projects</dt>
          <dd>{usage(used(account), account.mostProjects, "project")}</dd>
          <dt>Computers</dt>
          <dd>
            {devices
              ? usage(devices.length, account.mostDevices, "computer")
              : `Up to ${count(account.mostDevices ?? 0, "computer")}`}
          </dd>
          {#if account.historyDays !== null}
            <dt>Previous values</dt>
            <dd>{count(account.historyDays, "day")} on the server</dd>
          {/if}
        </dl>
      </section>

      <section class="card">
        <h2>Computers</h2>
        {#if devicesProblem}
          <p class="muted">They cannot be shown now: {devicesProblem}.</p>
          <button class="button" onclick={loadDevices}>Try again</button>
        {:else if !devices}
          <p class="muted">Asking the server…</p>
        {:else}
          <ul>
            {#each devices as device (device.id)}
              <li>
                <div class="about">
                  <strong>{device.name}</strong>
                  <small class="muted">
                    {device.isCurrent ? "This PC" : `Last used ${ago(device.seen, now)}`}
                  </small>
                </div>
                {#if !device.isCurrent}
                  <button
                    class="button"
                    aria-label="Remove {device.name}"
                    onclick={() => ask({ kind: "remove", device })}
                  >
                    Remove
                  </button>
                {/if}
              </li>
            {/each}
          </ul>
        {/if}
      </section>

      {#if ways}
        <section class="card">
          <h2>Ways to sign in</h2>
          <p class="muted">
            They let you into the account. To open the vault you still need your master password.
          </p>
          <ul>
            {#if ways.hasGithub}
              <li>
                <strong class="about">GitHub</strong>
                {#if ways.passkeys.length > 0}
                  <button class="link" onclick={() => ask({ kind: "github" })}>Disconnect…</button>
                {/if}
              </li>
            {/if}
            {#each ways.passkeys as { id, name } (id)}
              <li>
                <div class="about"><strong>{name}</strong><small class="muted">Passkey</small></div>
                <button
                  class="button"
                  aria-label="Remove the passkey {name}"
                  onclick={() => ask({ kind: "removePasskey", id, name })}
                >
                  Remove
                </button>
              </li>
            {/each}
            <li>
              <strong class="about">{count(ways.recoveryCodes, "recovery code")} left</strong>
              <button class="link" onclick={() => ask({ kind: "recoveryCodes" })}>
                Create new ones…
              </button>
            </li>
          </ul>
          <button class="button" onclick={() => ask({ kind: "addPasskey" })}>Add a passkey…</button>
        </section>
      {/if}

      <section class="card">
        <h2>Secret Key</h2>
        <p class="muted">
          {account.hasSecretKey
            ? "On another computer, the vault of the account opens with your master password and your Secret Key."
            : "The vault of the account opens with your master password alone."}
        </p>
        <div class="buttons">
          <button class="button" onclick={() => ask({ kind: "secretKey", isUsed: true })}>
            {account.hasSecretKey ? "Create a new one…" : "Use a Secret Key…"}
          </button>
          {#if account.hasSecretKey}
            <button class="link" onclick={() => ask({ kind: "secretKey", isUsed: false })}>
              Stop using it
            </button>
          {/if}
        </div>
      </section>

      <section class="card">
        <h2>Vault key</h2>
        <p class="muted">
          {account.isKeyChanged
            ? "Another computer changed it. This PC needs the new Secret Key once."
            : "It encrypts everything. Change it after removing a computer, so that it cannot read anything new."}
        </p>
        <div class="buttons">
          {#if account.isKeyChanged && account.keyChange !== "sent"}
            <button class="button" onclick={() => ask({ kind: "acceptKey" })}>
              Enter the new Secret Key…
            </button>
          {:else if account.keyChange === "saved" || account.keyChange === "sent"}
            <button class="button" onclick={() => ask({ kind: "finishKey" })}>Continue the change…</button>
          {:else}
            <button class="button" onclick={() => ask({ kind: "newKey" })}>
              {account.keyChange ? "Continue the change…" : "Change the vault key…"}
            </button>
          {/if}
          {#if account.keyChange === "prepared" || account.keyChange === "saved"}
            <button class="link" onclick={() => ask({ kind: "cancelKey" })}>Forget it…</button>
          {/if}
        </div>
      </section>

      <section class="card">
        <h2>Leave</h2>
        <p class="muted">Your projects stay on this PC in both cases.</p>
        <div class="buttons">
          <button class="button" onclick={() => ask({ kind: "signOut" })}>Sign out…</button>
          <button class="link" onclick={() => ask({ kind: "delete" })}>Delete account…</button>
        </div>
      </section>
    </div>
  </div>
{:else}
  <div class="columns">
    <section class="card">
      <h2>{account ? "This PC is signed out" : "Sign in"}</h2>
      <p class="muted">
        {account
          ? "Your projects are still here. Sign in to continue synchronizing."
          : "It is optional. Without an account, nothing leaves this PC."}
      </p>
      <SignIn known={account?.server} next={{ name: "account" }} />
    </section>
    <section class="card">
      <h2>What the server gets</h2>
      <p class="muted">
        An encrypted copy of the projects that you choose. It is encrypted on this PC, with a key that
        the server never receives.
      </p>
      <h3>It can see</h3>
      <p class="muted">
        Your name on GitHub, your IP address, the names of your computers, how many projects and variables there are,
        their sizes, and when they change.
      </p>
      <h3>It cannot see</h3>
      <p class="muted">
        The names of your projects and variables, their values, your master password or your keys.
      </p>
    </section>
  </div>
{/if}

{#if question}
  {const asked = $derived(question)}
  <Dialog title={title(asked)} onclose={close}>
    {#if isWaiting}
      <p role="status">Continue in your browser. Come back when the page says so.</p>
    {:else if isProving}
      <p>The server needs to know that it is really you. Sign in again to continue.</p>
      <MethodChoice bind:method disabled={isBusy} />
    {:else if asked.kind === "remove"}
      <p>
        It stops synchronizing at once, but it keeps the copy of the vault that it had. If it was
        stolen, change the values of your variables too, look for passkeys that are not yours, and
        create new recovery codes. Then change the vault key, so that it cannot read anything new.
      </p>
    {:else if asked.kind === "addPasskey"}
      <p>Your browser creates it, in this PC, a phone or a security key.</p>
      <form id="account-question" onsubmit={answer}>
        <label class="field">
          <span>Name</span>
          <input
            class="input"
            maxlength="64"
            autocomplete="off"
            placeholder="Where it is, such as Phone"
            bind:value={passkeyName}
          />
        </label>
      </form>
    {:else if asked.kind === "removePasskey"}
      <p>It stops signing in to the account. Delete it also where it is stored.</p>
    {:else if asked.kind === "recoveryCodes"}
      <p>Each one signs in once, if you lose the other ways. The previous codes stop working.</p>
    {:else if asked.kind === "github"}
      <p>
        Only your passkeys and your recovery codes will sign in. You need two passkeys, or one and a
        recovery code.
      </p>
    {:else if asked.kind === "delete"}
      <p>
        The server erases everything it has: your vault, your computers and your way to sign in.
        Your projects stay on the computers that have them. This cannot be undone.
      </p>
    {:else if asked.kind === "signOut"}
      <p>
        Your projects stay here and stop synchronizing. This PC leaves its place in your plan to
        another one.
      </p>
    {:else if asked.kind === "finishKey"}
      <p>
        Everything is encrypted again, here and on the server. If it is cut, it continues later and
        nothing is lost.
      </p>
    {:else if asked.kind === "cancelKey"}
      <p>The Secret Key and the recovery key that you had stay valid. The new ones are not.</p>
    {:else if asked.kind === "newKey"}
      <p>
        You get a new Secret Key and a new recovery key, and nothing changes until you save them.
        {account?.isPasswordElsewhere
          ? "Another computer changed the password or the Secret Key of the account. If you go on, the account will have the password of this PC."
          : "Your password stays the same."}
        Your other computers will ask for it once, with the new Secret Key.
      </p>
      <form id="account-question" onsubmit={answer}>
        <PasswordField
          label="Master password"
          placeholder="Master password"
          focus
          bind:value={password}
        />
      </form>
    {:else if asked.kind === "acceptKey"}
      <p>
        If you did not change the vault key on another computer, stop: somebody else may be using your
        account. If you only have the new recovery key, run
        <code>kryv account new-key --recovery-key</code> in a terminal.
      </p>
      <form id="account-question" class="fields" onsubmit={answer}>
        <PasswordField
          label="Master password of the account"
          placeholder="Master password"
          focus
          bind:value={password}
        />
        {#if !hasNoKey}
          <PasswordField
            label="New Secret Key"
            placeholder="In your new recovery kit"
            isKey
            bind:value={secretKey}
          />
        {/if}
        <Switch
          label="I stopped using a Secret Key for this account"
          checked={hasNoKey}
          onchange={(checked) => (hasNoKey = checked)}
        />
      </form>
    {:else}
      <p>
        {asked.isUsed
          ? "The previous one stops opening the account. Computers that already have the vault are not affected."
          : "Whoever steals the copy of the server could try passwords for as long as they want. Only a very strong password is accepted."}
      </p>
      <form id="account-question" onsubmit={answer}>
        <PasswordField
          label="Master password"
          placeholder="Master password"
          focus
          bind:value={password}
        />
      </form>
    {/if}
    <p class="error-text" role="alert">{error}</p>
    {#if isProving || (!asksPassword && asked.kind !== "addPasskey")}
      <form id="account-question" onsubmit={answer}></form>
    {/if}
    {#snippet actions()}
      <button
        class="button primary"
        form="account-question"
        disabled={isBusy || (!isProving && isIncomplete)}
      >
        {#if isBusy}
          One moment…
        {:else if isProving}
          Continue in the browser
        {:else}
          {verb(asked)}
        {/if}
      </button>
    {/snippet}
  </Dialog>
{/if}

{#if codes}
  <Dialog title="Your recovery codes" onclose={() => (codes = null)}>
    <p>Write them down or print them. They are not shown again.</p>
    <ul class="codes mono" {@attach secret}>
      {#each codes as code (code)}<li>{code}</li>{/each}
    </ul>
  </Dialog>
{/if}

<style>
  .codes {
    user-select: text;
    cursor: text;
  }

  .codes li {
    min-height: 0;
    padding: 6px 0;
    border: 0;
    color: var(--text);
  }

  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    margin-bottom: 22px;
  }

  header div {
    min-width: 0;
  }

  header p {
    margin-top: 4px;
    overflow-wrap: anywhere;
    font-size: 15px;
  }

  h1,
  header p {
    pointer-events: none;
  }

  h3 {
    margin-top: 16px;
    font-size: 14px;
    font-weight: 600;
  }

  .card {
    min-width: 0;
    padding: clamp(14px, 3vw, 22px);
  }

  .sync,
  .warning {
    display: flex;
    align-items: center;
    gap: 14px;
  }

  .sync {
    flex-wrap: wrap;
  }

  .warning.card {
    padding: 14px clamp(14px, 3vw, 22px);
    overflow-wrap: anywhere;
    line-height: 1.5;
  }

  .sync,
  .warning.card,
  section:has(.conflict) {
    margin-bottom: 16px;
  }

  .columns {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    align-items: start;
    gap: 16px;
  }

  .stack {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    min-width: 0;
    gap: 16px;
  }

  section > p {
    margin: 4px 0 16px;
    line-height: 1.5;
  }

  h3 + p {
    margin-bottom: 0;
  }

  .about {
    flex: 1 1 130px;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  strong {
    font-weight: 600;
  }

  ul {
    padding: 0;
    list-style: none;
  }

  li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 14px;
    min-height: 56px;
    padding: 9px 0;
    border-top: 1px solid var(--line);
  }

  h2 + ul {
    margin-top: 12px;
  }

  li strong {
    display: block;
  }

  li small {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 7px;
    font-size: 13px;
  }

  .conflict {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 8px;
    padding: 14px 0;
  }

  .side {
    display: grid;
    grid-template-columns: 120px minmax(0, 1fr) auto;
    align-items: center;
    gap: 12px;
  }

  dl {
    display: grid;
    grid-template-columns: 1fr auto;
    gap: 8px 14px;
    margin-top: 12px;
  }

  dt {
    color: var(--muted);
  }

  dd {
    margin: 0;
    font-weight: 500;
    text-align: right;
  }

  .buttons {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 14px;
  }

  .fields {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 14px;
  }

  .error-text:empty,
  form:empty {
    display: none;
  }

  @media (max-width: 640px) {
    .side {
      grid-template-columns: minmax(0, 1fr) auto;
    }

    .side > :global(div) {
      grid-row: 2;
      grid-column: 1 / -1;
    }
  }

  @media (max-width: 1080px) {
    .columns {
      grid-template-columns: minmax(0, 1fr);
    }
  }
</style>
