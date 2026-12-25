<script lang="ts">
  import Folder from "../components/Folder.svelte";
  import Gate from "../components/Gate.svelte";
  import Icon from "../components/Icon.svelte";
  import Logo from "../components/Logo.svelte";
  import PasswordField from "../components/PasswordField.svelte";
  import ThemeToggle from "../components/ThemeToggle.svelte";
  import WindowControls from "../components/WindowControls.svelte";
  import { api, type Match } from "../lib/api";
  import { count, matchedBy } from "../lib/text";
  import { vault } from "../lib/vault.svelte";

  /** `isFresh` means that there was no vault on this PC. */
  let { step, isFresh }: { step: "backup" | "match"; isFresh: boolean } = $props();

  let backup = $state("");
  let kind = $state<"password" | "recovery">("password");
  let secret = $state("");
  let error = $state("");
  let isBusy = $state(false);

  let matches = $state.raw<Match[] | null>(null);
  /** Folder chosen for each project, when several match. */
  let chosen = $state<Record<string, number | undefined>>({});
  /** Projects whose folder was picked here, so their files are still to be written. */
  let picked = $state<string[]>([]);
  let errors = $state<Record<string, string | undefined>>({});

  const folders = $derived(
    matches?.flatMap(({ project, folders }) => {
      const token = chosen[project] ?? (isCertain(folders) ? folders[0]?.token : undefined);
      return token === undefined ? [] : [[project, token] as [string, number]];
    }) ?? [],
  );
  const linked = $derived(matches?.filter(({ linked }) => linked !== null).length ?? 0);
  const total = $derived(matches?.length ?? 0);
  const found = $derived(linked + folders.length);
  const ready = $derived(folders.length + picked.length);

  /** A folder that several projects match is as doubtful as a project with several folders. */
  function isCertain(folders: Match["folders"]): boolean {
    const [only, ...rest] = folders;
    if (!only || rest.length > 0) return false;
    const owners = matches?.filter((match) =>
      match.folders.some(({ token }) => token === only.token),
    );
    return owners?.length === 1;
  }

  async function load() {
    const result = await vault.attempt(() => api.restoreMatches());
    if (result) matches = result;
  }

  $effect(() => {
    void vault.version;
    if (step === "match") void load();
  });

  async function choose() {
    const name = await vault.attempt(() => api.chooseBackup());
    if (name) backup = name;
  }

  async function restore(event: SubmitEvent) {
    event.preventDefault();
    if (!backup || !secret || isBusy) return;
    isBusy = true;
    error = "";
    const restoring = vault.attempt(
      () => api.restoreBackup({ kind, secret }, !isFresh),
      (failure) => {
        if (failure.kind !== "credentials") return false;
        error = "This does not open the backup";
        return true;
      },
    );
    secret = "";
    const projects = await restoring;
    isBusy = false;
    if (projects !== undefined) {
      await vault.unlocked({ name: "restore", step: "match", isFresh: true });
    }
  }

  async function pick(project: string) {
    isBusy = true;
    const isLinked = await vault.attempt(() => api.linkFolder(project));
    isBusy = false;
    if (isLinked) picked.push(project);
    await load();
  }

  async function watch() {
    isBusy = true;
    await vault.attempt(() => api.addWatchFolder());
    isBusy = false;
    await load();
  }

  async function write() {
    isBusy = true;
    errors = {};
    if (folders.length) {
      const results = await vault.attempt(() => api.loadProjects(folders));
      results?.forEach((result, index) => {
        const project = folders[index]?.[0];
        if (result.error && project) errors[project] = result.error;
      });
    }
    for (const project of picked) {
      await vault.attempt(
        () => api.writeFiles(project, false),
        (failure) => {
          if (failure.kind === "locked") return false;
          errors[project] = failure.message;
          return true;
        },
      );
    }
    isBusy = false;
    if (!vault.isOpen) return;
    const failed = Object.keys(errors).length;
    if (failed) {
      vault.say(`${count(failed, "project")} could not be loaded`, true);
      await load();
    } else {
      vault.screen = { name: "projects" };
      vault.say("Your variables are in place");
      await vault.refresh();
    }
  }

  function leave() {
    vault.screen = isFresh ? { name: "create" } : { name: "projects" };
  }
</script>

{#if step === "backup"}
  <Gate
    title="Restore your vault"
    text="Open an encrypted backup with the master password or recovery key it was made with."
    width={460}
  >
    <form onsubmit={restore}>
      <div class="field">
        <span>Backup file</span>
        <button type="button" class="input file" onclick={choose}>
          <span class={{ muted: !backup }}>{backup || "Choose a .kryv file"}</span>
          <Icon name="folder" />
        </button>
      </div>
      {#key kind}
        <PasswordField
          label={kind === "password" ? "Master password" : "Recovery key"}
          placeholder={kind === "password" ? "Master password" : "XXXX-XXXX-XXXX-…"}
          isKey={kind === "recovery"}
          bind:value={secret}
        />
      {/key}
      <p class="error-text" role="alert">{error}</p>
      {#if !isFresh}
        <p class="faint">
          The vault on this PC is replaced. A copy of it stays next to the new one.
        </p>
      {/if}
      <button class="button primary large" disabled={!backup || !secret || isBusy}>
        {isBusy ? "Restoring…" : "Restore"}
      </button>
    </form>
    <button
      class="link"
      onclick={() => {
        kind = kind === "password" ? "recovery" : "password";
        secret = "";
      }}
    >
      {kind === "password" ? "Use recovery key" : "Use the master password"}
    </button>
    <button class="link" onclick={leave}>Go back</button>
  </Gate>
{:else}
  <main class="panel content">
    <div class="page">
      <header data-tauri-drag-region>
        <WindowControls />
        <div class="brand" data-tauri-drag-region><Logo size={28} /> Kryv</div>
        <span class="pill"><span class="dot good"></span> Vault unlocked on this PC</span>
        <ThemeToggle />
      </header>
      {#if matches}
        <h1>{isFresh ? `Your ${count(total, "project")} are back` : "Link your projects"}</h1>
        <p class="intro muted">
          {isFresh ? "Restored from your encrypted vault. " : ""}Kryv looked for each project on this
          PC, so you only link the ones it could not find.
        </p>
        <section class="progress card">
          <strong>{found} of {count(total, "project")} linked</strong>
          <span class="muted">
            {found < total ? `${total - found} need a folder` : "All of them have a folder"}
          </span>
          <div class="track">
            <i style:transform="scaleX({total ? found / total : 1})"></i>
          </div>
          {#if found < total}
            <span class="muted">Kryv searches only the folders that you choose.</span>
            <button class="link" disabled={isBusy} onclick={watch}>Search another folder</button>
          {/if}
        </section>
        {#each matches as match (match.project)}
          {const token = $derived(folders.find(([project]) => project === match.project)?.[1])}
          {const folder = $derived(match.folders.find((folder) => folder.token === token))}
          <section class="match card">
            <Folder size={40} />
            <div class="about">
              <h2>{match.name}</h2>
              {#if errors[match.project]}
                <p class="error-text">{errors[match.project]}</p>
              {:else if match.linked ?? folder}
                <p class="mono muted">{match.linked ?? folder?.folder}</p>
                {#if folder?.remote}<p class="mono muted">{folder.remote}</p>{/if}
              {:else if match.folders.length > 0}
                <p class="muted">Several folders or projects match. Choose the right one.</p>
              {:else}
                <p class="muted">
                  {match.remote
                    ? `Clone ${match.remote} and Kryv will notice`
                    : "No remote, so Kryv cannot find it by itself"}
                </p>
              {/if}
            </div>
            {#if match.linked}
              <span class="result good"><Icon name="check" size={16} /><span>Linked</span></span>
            {:else if match.folders.length > 0 && !isCertain(match.folders)}
              <select
                aria-label="Folder of {match.name}"
                value={token ?? ""}
                onchange={({ currentTarget: { value } }) =>
                  (chosen[match.project] = value === "" ? undefined : Number(value))}
              >
                <option value="">Choose…</option>
                {#each match.folders as option (option.token)}
                  <option value={option.token}>{option.folder}</option>
                {/each}
              </select>
            {:else if folder}
              <span class="result good">
                <Icon name="check" size={16} /><span>{matchedBy(folder.signal)}</span>
              </span>
            {:else}
              <span class="result warning"><Icon name="warning" size={16} /> Not found</span>
              <button class="button" disabled={isBusy} onclick={() => pick(match.project)}>
                Choose folder
              </button>
            {/if}
          </section>
        {/each}
        <footer>
          {#if !isFresh}
            <button
              class="link"
              onclick={() => (vault.screen = { name: "restore", step: "backup", isFresh: false })}
            >
              Restore from a backup file
            </button>
          {/if}
          <button class="button large" onclick={() => (vault.screen = { name: "projects" })}>
            {isFresh ? "Skip for now" : "Back to projects"}
          </button>
          {#if ready > 0}
            <button class="button primary large" disabled={isBusy} onclick={write}>
              {isBusy ? "Loading…" : `Load variables into ${count(ready, "project")}`}
            </button>
          {/if}
        </footer>
      {/if}
    </div>
  </main>
{/if}

<style>
  form {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 14px;
    width: 100%;
    margin-bottom: 14px;
  }

  .file {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    cursor: default;
  }

  .file span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .faint {
    color: var(--faint);
    font-size: 13px;
  }

  .error-text:empty {
    display: none;
  }

  main {
    padding-top: 16px;
  }

  .page {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 11px;
    max-width: 840px;
    margin: 0 auto;
  }

  header {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 11px;
    margin-bottom: clamp(6px, 3vh, 27px);
  }

  .brand {
    display: flex;
    flex: 1;
    align-items: center;
    gap: 10px;
    margin-left: 14px;
    font-size: 20px;
    font-weight: 650;
    letter-spacing: -0.02em;
  }

  h1 {
    font-size: clamp(26px, 5vw, 46px);
    letter-spacing: -0.045em;
  }

  .intro {
    margin: -4px 0 13px;
    font-size: 16px;
    line-height: 1.5;
  }

  .progress {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    gap: 10px;
    margin-bottom: 13px;
    padding: 16px 22px 18px;
  }

  strong {
    font-weight: 600;
  }

  .track {
    width: 100%;
    height: 7px;
    overflow: hidden;
    border-radius: 4px;
    background: var(--chip);
  }

  .track i {
    display: block;
    height: 100%;
    border-radius: 4px;
    background: var(--accent);
    transform-origin: left;
    transition: transform 220ms var(--ease);

    @starting-style {
      transform: scaleX(0);
    }
  }

  .match {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 12px;
    min-height: 67px;
    padding: 12px clamp(12px, 2.5vw, 20px);
  }

  .about {
    flex: 1 1 200px;
    min-width: 0;
    margin-left: 4px;
    overflow-wrap: anywhere;
  }

  .about p {
    font-size: 13px;
    line-height: 1.35;
  }

  .about .mono {
    font-size: 12.5px;
  }

  .result {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .result.good :global(svg) {
    color: var(--good);
  }

  .result.warning {
    color: var(--warning);
  }

  select {
    max-width: min(260px, 100%);
    height: 38px;
    padding: 0 10px;
    border: 1px solid var(--outline);
    border-radius: 13px;
    background: var(--raised);
  }

  footer {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: flex-end;
    gap: 12px;
    margin-top: 13px;
  }

  footer .link {
    margin-right: auto;
  }

  @media (max-width: 560px) {
    header .pill {
      display: none;
    }
  }
</style>
