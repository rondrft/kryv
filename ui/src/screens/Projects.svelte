<script module lang="ts">
  /** Cards added at a time, which fill the largest screens. A card that nobody sees costs memory. */
  const BATCH = 60;
</script>

<script lang="ts">
  import Dialog from "../components/Dialog.svelte";
  import Folder from "../components/Folder.svelte";
  import Icon from "../components/Icon.svelte";
  import ThemeToggle from "../components/ThemeToggle.svelte";
  import { api, type Added } from "../lib/api";
  import { count, list, status } from "../lib/text";
  import { vault } from "../lib/vault.svelte";
  import { welcome } from "../lib/welcome.svelte";

  let search = $state("");
  let limit = $state(BATCH);
  let added = $state.raw<Exclude<Added, { kind: "project" }> | null>(null);
  let isBusy = $state(false);
  /** The cards enter one after another only when the screen opens. */
  let isEntering = $state(true);

  $effect(() => {
    if (shown.length === 0) return;
    const timer = setTimeout(() => (isEntering = false), 600);
    return () => clearTimeout(timer);
  });

  const now = $derived.by(() => {
    void vault.version;
    return Date.now();
  });
  const files = $derived(vault.projects.reduce((sum, project) => sum + project.files.length, 0));
  const shown = $derived.by(() => {
    const text = search.trim().toLowerCase();
    return vault.projects.filter((project) =>
      [project.name, project.remote ?? "", ...project.files].some((value) =>
        value.toLowerCase().includes(text),
      ),
    );
  });
  const pending = $derived(
    vault.projects.filter((project) => !["upToDate", "noFolder", "empty"].includes(project.status)),
  );

  $effect(() => {
    void search;
    limit = BATCH;
  });

  /** Adds more cards when the end of the list is about to be seen. */
  function more(end: HTMLElement) {
    const options = { root: end.closest(".content"), rootMargin: "800px" };
    const observer = new IntersectionObserver(([entry]) => {
      if (entry?.isIntersecting) limit += BATCH;
    }, options);
    observer.observe(end);
    return () => observer.disconnect();
  }

  function open(project: string) {
    vault.lastProject = project;
    vault.screen = { name: "detail", project };
  }

  async function busy<T>(action: () => Promise<T>): Promise<T | undefined> {
    isBusy = true;
    const result = await vault.attempt(action);
    isBusy = false;
    return result;
  }

  async function add(asNew?: number) {
    const result = await busy(() => api.addFolder(asNew));
    if (!result) return;
    added = null;
    if (result.kind === "project") open(result.id);
    else added = result;
  }

  $effect(() => {
    if (!welcome.wantsFolder) return;
    welcome.wantsFolder = false;
    void add();
  });

  async function load(project: string, token: number) {
    const written = await busy(() => api.acceptDetection(project, token));
    if (written === undefined) return vault.refresh();
    added = null;
    vault.say(`${count(written, "file")} written`);
    await vault.refresh();
  }

  async function dismiss(token: number) {
    await busy(() => api.dismissDetection(token));
    await vault.refresh();
  }

  async function watch(token: number) {
    if (await busy(() => api.addWatchFolder(token))) vault.say("Kryv is watching the folder");
    added = null;
    await vault.refresh();
  }
</script>

<header data-tauri-drag-region>
  <div class="title" data-tauri-drag-region>
    <h1>Projects</h1>
    <p class="muted">
      {count(vault.projects.length, "project")} · {count(files, "variable file")} · encrypted on this
      device
    </p>
  </div>
  {#if vault.projects.length > 0}
    <span class="pill">
      <span class={["dot", pending.length ? "warning" : "good"]}></span>
      {pending.length ? `${pending.length} to review` : "Up to date"}
    </span>
    <label class="search">
      <Icon name="search" size={16} />
      <input type="search" aria-label="Search projects" placeholder="Search projects" spellcheck="false" bind:value={search} />
    </label>
  {/if}
  <ThemeToggle />
  <button class="button primary" disabled={isBusy} onclick={() => add()}>Add folder</button>
</header>

{#if vault.canResetPassword}
  <section class="banner card">
    <span class="badge"><Icon name="shield" size={22} /></span>
    <div>
      <h2>You opened the vault with your recovery key</h2>
      <p class="muted">Choose a new master password now, so that you don't need the key again.</p>
    </div>
    <button class="button primary" onclick={() => (vault.screen = { name: "security" })}>
      Change password
    </button>
    <button class="button" onclick={() => (vault.canResetPassword = false)}>Not now</button>
  </section>
{/if}

{#each vault.detections as detection (detection.folder.token)}
  <section class="banner card">
    <span class="badge"><Icon name="download" size={22} /></span>
    <div>
      <h2>{detection.name} was just cloned and you already have its variables</h2>
      <p class="muted">
        Found {list(detection.files)} from your vault. They are written only inside
        {detection.folder.folder} and added to .gitignore.
        {#if detection.folder.remote}Remote: {detection.folder.remote}{/if}
      </p>
    </div>
    <button
      class="button primary"
      disabled={isBusy}
      onclick={() => load(detection.project, detection.folder.token)}
    >
      Write {count(detection.files.length, "file")}
    </button>
    <button class="button" disabled={isBusy} onclick={() => dismiss(detection.folder.token)}>
      Not now
    </button>
  </section>
{/each}

{#if vault.projects.length > 0}
  <div class={["grid", { entering: isEntering }]}>
    {#each shown.slice(0, limit) as project, index (project.id)}
      {const { tone, text } = $derived(status(project, now))}
      <button
        class="project card"
        data-opened={project.id === vault.lastProject ? "" : undefined}
        style:--order={Math.min(index, 8)}
        onclick={() => open(project.id)}>
        <Folder size={51} />
        <h2 title={project.name}>{project.name}</h2>
        <span class="remote mono">{project.remote ?? "No remote · linked by kryv-id"}</span>
        <span class="files">
          {#each project.files as file (file)}<span class="chip">{file}</span>{/each}
        </span>
        <span class="status"><span class={["dot", tone]}></span>{text}</span>
      </button>
    {/each}
  </div>
  {#if shown.length > limit}
    <!-- A new one each time, because an observer does not report what it still sees. -->
    {#key limit}<div {@attach more}></div>{/key}
  {/if}
  <p class="nothing muted" role="status">
    {#if shown.length === 0}No project matches “{search}”{/if}
  </p>
{:else if vault.version > 0}
  <section class="empty">
    <Folder size={85} />
    <h2>Add your first project</h2>
    <p class="muted">
      Choose a folder with .env files. Kryv reads them when you say so and never uploads anything.
    </p>
    <button class="button primary" disabled={isBusy} onclick={() => add()}>Add folder</button>
  </section>
{/if}

{#if added?.kind === "looksKnown"}
  {const { token, folder, projects } = $derived(added)}
  <Dialog title="This folder looks like a project you already have" onclose={() => (added = null)}>
    <p class="mono">{folder}</p>
    <p>Link it to write the files from your vault, or add it as a separate project.</p>
    {#snippet actions()}
      <button class="button" disabled={isBusy} onclick={() => add(token)}>Add as new</button>
      {#each projects as project (project.id)}
        <button
          class="button primary"
          disabled={isBusy}
          onclick={() => load(project.id, token)}
        >
          Link to {project.name}
        </button>
      {/each}
    {/snippet}
  </Dialog>
{:else if added?.kind === "container"}
  {const { token, folder, count: amount } = $derived(added)}
  <Dialog title="This folder contains {count(amount, 'project')}" onclose={() => (added = null)}>
    <p class="mono">{folder}</p>
    <p>
      Kryv can watch it and tell you when a project that is already in your vault appears there. To
      store a new project, add its own folder.
    </p>
    {#snippet actions()}
      <button class="button primary" disabled={isBusy} onclick={() => watch(token)}>
        Watch this folder
      </button>
    {/snippet}
  </Dialog>
{/if}

<style>
  header {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
    margin-bottom: 22px;
  }

  .title {
    flex: 1 1 250px;
    min-width: 0;
  }

  .title p {
    margin-top: 4px;
    font-size: 15px;
    pointer-events: none;
  }

  h1 {
    pointer-events: none;
  }

  .search {
    display: flex;
    align-items: center;
    gap: 9px;
    flex: 0 1 198px;
    min-width: 120px;
    height: 36px;
    padding: 0 14px;
    border: 1px solid var(--edge);
    border-radius: 13px;
    background: var(--chip);
    color: var(--muted);
  }

  .search:focus-within {
    outline: 2px solid var(--accent);
  }

  .search input {
    width: 100%;
    height: 100%;
    min-width: 0;
    border: 0;
    outline: 0;
    background: none;
    color: var(--text);
  }

  .search input::placeholder {
    color: var(--faint);
  }

  .banner {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
    margin-bottom: 22px;
    padding: 17px clamp(14px, 3vw, 22px);
    animation: enter 200ms var(--ease);
  }

  .banner div {
    flex: 1 1 260px;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .banner p {
    line-height: 1.2;
    margin-top: 4px;
  }

  .badge {
    display: grid;
    flex: none;
    place-items: center;
    width: 44px;
    height: 44px;
    margin-right: 8px;
    border-radius: 13px;
    background: var(--chip);
    color: var(--link);
  }

  @media (max-width: 640px) {
    .badge {
      display: none;
    }
  }

  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(270px, 100%), 1fr));
    gap: 16px;
  }

  .project {
    position: relative;
    isolation: isolate;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    min-width: 0;
    min-height: 190px;
    padding: 20px;
    text-align: left;
    transition: transform 160ms var(--ease);
  }

  .project::before {
    position: absolute;
    z-index: -1;
    inset: 0;
    border-radius: inherit;
    background: var(--hover);
    box-shadow: var(--lift);
    content: "";
    opacity: 0;
    transition: opacity 160ms var(--ease);
  }

  .project:hover::before {
    opacity: 1;
  }

  .grid.entering {
    animation: none;
  }

  .entering .project {
    animation: enter 220ms var(--ease) backwards;
    animation-delay: calc(var(--order) * 30ms);
  }

  .project:hover {
    transform: translateY(-2px);
  }

  .project:active {
    transform: scale(0.99);
  }

  .project h2 {
    max-width: 100%;
    margin-top: 10px;
    overflow: hidden;
    font-size: 18px;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .remote {
    max-width: 100%;
    overflow: hidden;
    color: var(--muted);
    font-size: 12.5px;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .files {
    display: flex;
    flex-wrap: wrap;
    gap: 5px 6px;
    max-width: 100%;
    margin: 10px 0;
  }

  .status {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: auto;
  }

  .empty :global(img) {
    animation: arrive 220ms var(--ease);
  }

  @keyframes arrive {
    from {
      opacity: 0;
      transform: scale(var(--small));
    }
  }

  .empty {
    display: grid;
    justify-items: center;
    gap: 10px;
    margin-top: clamp(16px, 12vh, 110px);
    overflow-wrap: anywhere;
    text-align: center;
  }

  .nothing {
    overflow-wrap: anywhere;
    text-align: center;
  }

  .nothing:not(:empty) {
    margin-top: clamp(16px, 12vh, 110px);
  }

  .empty p {
    max-width: 380px;
    margin-bottom: 10px;
  }
</style>
