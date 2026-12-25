<script lang="ts">
  import { tick } from "svelte";
  import CompareDialog from "../components/CompareDialog.svelte";
  import Choice from "../components/Choice.svelte";
  import Dialog from "../components/Dialog.svelte";
  import Folder from "../components/Folder.svelte";
  import Icon from "../components/Icon.svelte";
  import LeaksDialog from "../components/LeaksDialog.svelte";
  import ThemeToggle from "../components/ThemeToggle.svelte";
  import Value from "../components/Value.svelte";
  import VariableDialog from "../components/VariableDialog.svelte";
  import { api, type Change, type Detail, type EnvFile, type Leaks, type Mode, type Variable } from "../lib/api";
  import { slider } from "../lib/motion";
  import { ago, count, list, matchedBy } from "../lib/text";
  import { vault } from "../lib/vault.svelte";

  let { id }: { id: string } = $props();

  let detail = $state.raw<Detail | null>(null);
  let selected = $state("");
  let isBusy = $state(false);
  let review = $state.raw<Change[] | null>(null);
  let conflict = $state.raw<{ kind: "disk" | "vault"; details: string[] } | null>(null);

  let editing = $state.raw<{ file: EnvFile; variable?: Variable } | null>(null);
  let comparing = $state.raw<EnvFile | null>(null);
  let leaks = $state.raw<Leaks | null>(null);
  let isSearching = $state(false);
  let opener: HTMLElement | undefined;
  let addButton = $state<HTMLButtonElement>();
  const tableId = $props.id();

  const [send, receive] = slider();

  const project = $derived(detail?.project);
  const file = $derived(detail?.files.find(({ name }) => name === selected) ?? detail?.files[0]);
  /** Only the vault changed, so writing the files loses nothing. */
  const isVaultNewer = $derived(
    !!detail?.files.some(({ state }) => state === "vaultChanged") &&
      !detail.files.some(({ state }) => state === "diskChanged"),
  );
  const changes = $derived(review?.filter((change) => !change.unchanged) ?? []);

  const summary = $derived.by(() => {
    if (!project || !detail) return null;
    const { status, affected } = project;
    if (status === "noFolder") return { tone: "warning", text: "No folder on this PC" };
    if (status === "notStored")
      return { tone: "warning", text: `${list(affected)} not in the vault yet` };
    if (status === "empty") return { tone: "warning", text: "No variable files in the folder" };
    if (status === "notWritten")
      return { tone: "warning", text: `${list(affected)} not written to the folder` };
    if (status === "different" && isVaultNewer)
      return { tone: "warning", text: `The vault has changes to write to ${list(affected)}` };
    if (status === "different")
      return { tone: "warning", text: `${list(affected)} on disk differs from the vault` };
    return { tone: "good", text: "Files on disk match the vault" };
  });

  /** The panels about the example files. The table already shows what is missing if it is all. */
  const examples = $derived(
    (detail?.examples ?? [])
      .map((example) => ({
        ...example,
        missing: project?.status === "missing" ? [] : example.missing,
        invalid: example.invalid.filter(({ file }) => file !== null),
      }))
      .filter((it) => [it.missing, it.extra, it.undocumented, it.invalid].some((all) => all.length)),
  );

  async function load() {
    const loaded = await vault.attempt(
      () => api.projectDetail(id),
      (failure) => {
        if (failure.kind !== "notFound") return false;
        vault.screen = { name: "projects" };
        return true;
      },
    );
    if (loaded) detail = loaded;
  }

  $effect(() => {
    void vault.version;
    void load();
  });

  async function act(action: () => Promise<unknown>, done?: string) {
    isBusy = true;
    const isDone = await vault.attempt(async () => {
      const result = await action();
      return result !== false;
    });
    isBusy = false;
    if (isDone && done) vault.say(done);
    await load();
  }

  async function preview(replace: boolean) {
    isBusy = true;
    conflict = null;
    const result = await vault.attempt(
      () => api.previewSave(id, replace),
      ({ kind, details }) => {
        if (kind !== "vaultChanged") return false;
        conflict = { kind: "vault", details };
        return true;
      },
    );
    isBusy = false;
    if (result) review = result;
  }

  async function save() {
    review = null;
    await act(() => api.saveToVault(id), "Saved to the vault");
  }

  async function write(overwrite: boolean) {
    isBusy = true;
    conflict = null;
    const written = await vault.attempt(
      () => api.writeFiles(id, overwrite),
      ({ kind, details }) => {
        if (kind !== "diskChanged") return false;
        conflict = { kind: "disk", details };
        return true;
      },
    );
    isBusy = false;
    if (written !== undefined) {
      vault.say(written ? `${count(written, "file")} written` : "The files were already up to date");
    }
    await load();
  }

  function edit(event: MouseEvent, file: EnvFile, variable?: Variable) {
    opener = event.currentTarget as HTMLElement;
    editing = { file, variable };
  }

  /** A deleted variable takes its button with it. */
  const refocus = () => (opener?.isConnected ? opener : addButton)?.focus();

  async function edited(notice: string) {
    editing = null;
    vault.say(notice);
    await load();
    await tick();
    // The dialog may have left before the button of a deleted variable did.
    if (document.activeElement === document.body) refocus();
  }

  async function findLeaks() {
    isSearching = true;
    leaks = (await vault.attempt(() => api.findLeaks(id))) ?? null;
    isSearching = false;
  }

  const undo = () => act(() => api.undoEdit(id), "Last change undone");

  function keydown(event: KeyboardEvent) {
    const isUndo = event.ctrlKey && !event.shiftKey && !event.altKey && event.key === "z";
    const isElsewhere = document.querySelector("dialog[open]") !== null;
    if (!isUndo || isElsewhere || isBusy || !detail?.lastEdit) return;
    event.preventDefault();
    void undo();
  }

  /** The arrow keys move between the files, and Tab leaves them. */
  function moveTab(event: KeyboardEvent) {
    const names = detail?.files.map(({ name }) => name) ?? [];
    const at = names.indexOf(file?.name ?? "");
    const next = {
      ArrowRight: (at + 1) % names.length,
      ArrowLeft: (at - 1 + names.length) % names.length,
      Home: 0,
      End: names.length - 1,
    }[event.key];
    const name = next === undefined ? undefined : names[next];
    if (name === undefined) return;
    event.preventDefault();
    selected = name;
    const tabs = (event.currentTarget as HTMLElement).querySelectorAll<HTMLElement>("[role=tab]");
    tabs[next ?? 0]?.focus();
  }

  function setMode(mode: Mode) {
    if (project && project.delivery !== mode) void act(() => api.setDelivery(id, mode));
  }
</script>

<svelte:window onkeydown={keydown} />

<header data-tauri-drag-region>
  <p class="path">
    <button onclick={() => (vault.screen = { name: "projects" })}>Projects</button>
    <span class="muted" title={project?.name}>/ {project?.name}</span>
  </p>
  <ThemeToggle />
</header>

{#if detail && project && summary}
  <section class="hero card">
    <Folder size={85} />
    <div class="about">
      {#if detail.stack}<span class="stack">{detail.stack}</span>{/if}
      <h1 title={project.name}>{project.name}</h1>
      <p class="mono muted" title={project.remote}>{project.remote ?? "No remote"}</p>
      <p class="where">
        <span class="mono muted" title={project.folder}>{project.folder ?? "No folder on this PC"}</span>
        {#if project.folder}
          <span class="matched">
            <Icon name="check" size={14} />
            {detail.signal ? matchedBy(detail.signal) : "Linked by kryv-id"}
          </span>
        {/if}
      </p>
    </div>
    <div class="stats">
      <div class="stat"><strong>{detail.files.length}</strong> files</div>
      <div class="stat"><strong>{project.variables}</strong> variables</div>
    </div>
  </section>

  <div class="columns">
    <div class="left">
      {#if file}
        <div class="bar">
          <div
            class="tabs"
            role="tablist"
            tabindex="-1"
            aria-label="Files"
            onkeydown={moveTab}
          >
            {#each detail.files as { name, state } (name)}
              <button
                role="tab"
                class="mono"
                aria-selected={name === file.name}
                aria-controls={tableId}
                tabindex={name === file.name ? 0 : -1}
                title={name}
                onclick={() => (selected = name)}
              >
                {#if name === file.name}
                  <i in:receive={{ key: "tab" }} out:send={{ key: "tab" }}></i>
                {/if}
                <span class="file">{name}</span>
                {#if state && state !== "same"}
                  <span class="dot warning"><span class="hidden-text">, differs from the vault</span></span>
                {/if}
              </button>
            {/each}
          </div>
          <div class="tools">
            {#if detail.lastEdit}
              {const { key, kind } = $derived(detail.lastEdit)}
              <button
                class="tool"
                disabled={isBusy}
                title="{key} was {kind} (Ctrl+Z)"
                aria-label="Undo: {key} was {kind}"
                aria-keyshortcuts="Control+Z"
                onclick={undo}
              >
                <Icon name="undo" size={15} />
                Undo
              </button>
            {/if}
            <button class="tool" onclick={() => (comparing = file)}>Compare…</button>
            <button class="tool" bind:this={addButton} onclick={(event) => edit(event, file)}>
              <Icon name="plus" size={15} />
              Add variable
            </button>
          </div>
        </div>
        <div id={tableId} role="tabpanel" aria-label="Variables of {file.name}">
        <div class="table card" role="table" aria-label="Variables of {file.name}">
          <div class="row head" role="row">
            <span role="columnheader">Variable</span><span role="columnheader">Value</span>
          </div>
          {#each file.variables as variable (variable.id)}
            <div class="row variable-row" role="row">
              <div class="variable" role="cell">
                <span class="key mono">
                  {variable.key}
                  {#if file.changedKeys.includes(variable.key)}
                    <span class="dot warning" title="Different on disk"></span>
                  {/if}
                </span>
                {#if variable.description}<p class="muted">{variable.description}</p>{/if}
              </div>
              <div class="value" role="cell">
                {#key variable.rev}
                  <Value id={variable.id} name={variable.key} />
                {/key}
                <button
                  class="edit"
                  aria-label="Edit {variable.key}"
                  title="Edit"
                  onclick={(event) => edit(event, file, variable)}
                >
                  <Icon name="pencil" size={14} />
                </button>
              </div>
            </div>
          {:else}
            <p class="none muted">This file has no variables</p>
          {/each}
          {#if project.status === "missing"}
            <p class="none missing">
              <Icon name="warning" size={16} />
              In .env.example but not here: {list(project.affected)}
            </p>
          {/if}
        </div>
        </div>
      {:else}
        <div class="table card">
          {#if project.status === "notStored"}
            <div class="unsaved">
              <h2>Nothing saved yet</h2>
              <p class="muted">
                Save {list(project.affected)} to the vault to see the variables here.
              </p>
              <button class="button primary" disabled={isBusy} onclick={() => preview(false)}>
                Save to vault…
              </button>
            </div>
          {:else}
            <p class="none muted">This project has no variable files.</p>
          {/if}
        </div>
      {/if}
    </div>

    <aside>
      <section class="card side">
        <h2>How variables reach the project</h2>
        <Choice
          label="How variables reach the project"
          options={[
            { value: "files", label: "Write files" },
            { value: "run", label: "Run with wrapper" },
          ]}
          value={project.delivery}
          onchoose={setMode}
        />
        {#if project.delivery === "run"}
          <p class="muted">
            Starts the project with its variables in memory, without writing any file. Run this in a
            terminal, in the project folder.
          </p>
          <code class="code">{detail.runCommand}</code>
          <button
            class="button primary"
            onclick={() => act(() => api.copyRunCommand(id), "Command copied")}
          >
            Copy command
          </button>
        {:else}
          <p class="muted">
            {detail.files.length
              ? `Writes ${list(detail.files.map(({ name }) => name))} into the project folder and keeps them in .gitignore.`
              : "Writes the files into the project folder and keeps them in .gitignore."}
          </p>
          <p class={["state", summary.tone]}>
            <Icon name={summary.tone === "good" ? "check" : "warning"} size={16} />
            <span>{summary.text}</span>
          </p>
          {#if detail.setting}<code class="code">{detail.setting}</code>{/if}
        {/if}
        {#if project.status === "noFolder"}
          <button
            class="button primary"
            disabled={isBusy}
            onclick={() => act(() => api.linkFolder(id), "Folder linked")}
          >
            Choose folder
          </button>
        {:else if project.status === "different"}
          {#if isVaultNewer && project.delivery === "files"}
            <button class="button primary" disabled={isBusy} onclick={() => write(false)}>
              Write files now
            </button>
          {:else if !isVaultNewer}
            <button class="button primary" disabled={isBusy} onclick={() => preview(false)}>
              Save to vault…
            </button>
            <button class="button" disabled={isBusy} onclick={() => write(false)}>
              Write files from vault…
            </button>
          {/if}
        {:else if project.status === "notStored"}
          <button class="button primary" disabled={isBusy} onclick={() => preview(false)}>
            Save to vault…
          </button>
        {:else if project.status !== "empty" && project.delivery === "files"}
          <button class="button primary" disabled={isBusy} onclick={() => write(false)}>
            Write files now
          </button>
        {/if}
      </section>
      {#if detail.files.length}
        <section class="card side">
          <h2>History</h2>
          <p class="muted">
            {detail.lastChange
              ? `${detail.lastChange.key} changed ${ago(detail.lastChange.at, Date.now())}.`
              : "No value has changed yet."}
            Every previous value is kept.
          </p>
        </section>
      {/if}
      {#each examples as example (example.example)}
        <section class="card side">
          <h2>Compared with {example.example}</h2>
          {#each example.invalid as { key, file, issue } (`${file} ${key}`)}
            <p class="state warning">
              <Icon name="warning" size={16} />
              <span><span class="mono">{key}</span> of {file} {issue}</span>
            </p>
          {/each}
          {#if example.missing.length}
            <p class="state warning">
              <Icon name="warning" size={16} />
              <span>Missing here: {list(example.missing)}</span>
            </p>
          {/if}
          {#if example.extra.length}
            <p class="muted">Not in the example: {list(example.extra)}</p>
          {/if}
          {#if example.undocumented.length}
            <p class="muted">Without a description: {list(example.undocumented)}</p>
          {/if}
        </section>
      {/each}
      {#if detail.files.length && project.folder}
        <section class="card side">
          <h2>Leaked values</h2>
          <p class="muted">
            Looks for the values of this project in its git repository, history included. Nothing
            leaves this computer.
          </p>
          <button class="button" disabled={isSearching} onclick={findLeaks}>
            {isSearching ? "Searching…" : "Search the repository"}
          </button>
        </section>
      {/if}
    </aside>
  </div>
{/if}

{#if editing}
  {#key editing}
    <VariableDialog {...editing} onclose={() => (editing = null)} ondone={edited} ongone={refocus} />
  {/key}
{:else if comparing}
  <CompareDialog project={id} file={comparing} onclose={() => (comparing = null)} />
{:else if leaks}
  <LeaksDialog report={leaks} onclose={() => (leaks = null)} />
{:else if review}
  <Dialog
    title={changes.length ? "Save these changes to the vault?" : "Nothing to save"}
    onclose={() => (review = null)}
  >
    {#each changes as change (change.file)}
      <div class="change">
        <strong class="mono">{change.file}{change.isNew ? " · new" : ""}</strong>
        {#if change.added.length}<p>Added: {list(change.added)}</p>{/if}
        {#if change.changed.length}<p>Changed: {list(change.changed)}</p>{/if}
        {#if change.removed.length}<p>Removed: {list(change.removed)}</p>{/if}
        {#if change.duplicates.length}
          <p class="error-text">
            Repeated in the file, and the last one counts: {list(change.duplicates)}
          </p>
        {/if}
        {#if change.tracked}
          <p class="error-text">Git tracks this file, so its values are in the repository.</p>
        {/if}
      </div>
    {:else}
      <p>The vault already has everything in these files.</p>
    {/each}
    {#snippet actions()}
      {#if changes.length}
        <button class="button primary" disabled={isBusy} onclick={save}>Save to vault</button>
      {/if}
    {/snippet}
  </Dialog>
{:else if conflict}
  {const isDisk = $derived(conflict.kind === "disk")}
  <Dialog
    title={isDisk ? "The files were edited" : "The vault has other values"}
    onclose={() => (conflict = null)}
  >
    <p>
      {isDisk
        ? "Writing them again replaces what is in the folder:"
        : "These variables changed in the vault after the files were written. Saving replaces them:"}
    </p>
    <ul>
      {#each conflict.details as line (line)}<li class="mono">{line}</li>{/each}
    </ul>
    {#snippet actions()}
      {#if isDisk}
        <button class="button" disabled={isBusy} onclick={() => preview(false)}>
          Save to vault…
        </button>
        <button class="button primary" disabled={isBusy} onclick={() => write(true)}>
          Replace files
        </button>
      {:else}
        <button class="button" disabled={isBusy} onclick={() => write(false)}>
          Write files from vault…
        </button>
        <button class="button primary" disabled={isBusy} onclick={() => preview(true)}>
          Review and replace
        </button>
      {/if}
    {/snippet}
  </Dialog>
{/if}

<style>
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    margin: -6px 0 clamp(8px, 2.5vh, 20px);
  }

  .path {
    display: flex;
    gap: 0.4em;
    min-width: 0;
  }

  .path span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .path button {
    flex: none;
    min-height: 24px;
    margin-block: -2px;
    padding: 0;
    font-weight: 500;
  }

  .path button:hover {
    text-decoration: underline;
  }

  .hero {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 12px;
    margin-bottom: 20px;
    padding: clamp(12px, 3vh, 24px) clamp(14px, 3vw, 29px);
    border-radius: 24px;
  }

  .about {
    flex: 1 1 260px;
    min-width: 0;
    margin-left: clamp(0px, 1vw, 12px);
    overflow-wrap: anywhere;
  }

  .about .mono {
    display: -webkit-box;
    overflow: hidden;
    font-size: 13.5px;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
  }

  h1 {
    display: -webkit-box;
    margin: 4px 0 2px;
    padding-bottom: 0.08em;
    overflow: hidden;
    font-size: clamp(26px, 4vw, 48px);
    letter-spacing: -0.04em;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
  }

  .stack,
  .matched {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-height: 22px;
    padding: 0 11px;
    border-radius: 11px;
    background: var(--chip);
    font-size: 13px;
  }

  .stack {
    color: var(--muted);
    font-weight: 500;
  }

  .matched :global(svg) {
    color: var(--good);
  }

  .where {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 11px;
    margin-top: 8px;
  }

  .stats {
    display: flex;
    gap: 12px;
  }

  .stat {
    display: grid;
    gap: 2px;
    padding: 13px 22px;
    border: 1px solid var(--edge);
    border-radius: 18px;
    background: var(--chip);
    color: var(--muted);
    font-size: 13.5px;
    line-height: 1.3;
  }

  .stat strong {
    color: var(--text);
    font-size: 27px;
    font-weight: 650;
  }

  .left {
    min-width: 0;
  }

  .columns {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 290px;
    align-items: start;
    gap: 20px;
  }

  .bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 8px 16px;
    margin-bottom: 14px;
  }

  .tabs,
  .tools {
    display: flex;
    min-width: 0;
    flex-wrap: wrap;
    gap: 8px;
  }

  .tool {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    height: 35px;
    padding: 0 13px;
    border: 1px solid var(--outline);
    border-radius: 13px;
    font-size: 13.5px;
    font-weight: 600;
  }

  .tool:hover:enabled,
  .edit:hover {
    background: var(--hover);
  }

  .tool:disabled {
    opacity: 0.45;
  }

  .value {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    align-items: center;
    gap: 8px;
  }

  .edit {
    display: grid;
    place-items: center;
    width: 26px;
    height: 24px;
    padding: 0;
    border: 1px solid var(--outline);
    border-radius: 9px;
  }

  .file {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .tabs button {
    position: relative;
    display: flex;
    max-width: 100%;
    align-items: center;
    gap: 8px;
    height: 35px;
    padding: 0 17px;
    border: 1px solid var(--edge);
    border-radius: 13px;
    color: var(--muted);
    font-size: 13.5px;
  }

  .tabs button > * {
    position: relative;
  }

  .tabs i {
    position: absolute;
    inset: -1px;
    border: 1px solid var(--active-edge);
    border-radius: 13px;
    background: var(--active);
  }

  .tabs button[aria-selected="true"] {
    color: var(--text);
  }

  .table {
    overflow: hidden;
  }

  .row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(170px, 0.9fr);
    align-items: center;
    gap: 16px;
    min-height: 65px;
    padding: 11px 20px 11px 21px;
  }

  .variable-row {
    position: relative;
    animation: appear 160ms var(--ease);
  }

  .variable-row > * {
    position: relative;
  }

  .variable-row::before {
    position: absolute;
    inset: 0;
    background: var(--hover);
    content: "";
    opacity: 0;
    transition: opacity 140ms var(--ease);
  }

  .variable-row:hover::before {
    opacity: 1;
  }

  .row + .row,
  .missing {
    border-top: 1px solid var(--line);
  }

  .head {
    display: flex;
    justify-content: space-between;
    min-height: 40px;
    padding-block: 0;
    color: var(--faint);
    font-size: 12.5px;
    font-weight: 600;
    letter-spacing: 0.05em;
    text-transform: uppercase;
  }

  .variable p {
    line-height: 1.15;
    margin-top: 3px;
  }

  .key {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 13.5px;
    font-weight: 500;
    overflow-wrap: anywhere;
  }

  .none {
    padding: 22px;
    overflow-wrap: anywhere;
  }

  .unsaved {
    display: grid;
    justify-items: center;
    gap: 8px;
    padding: 44px 24px;
    text-align: center;
  }

  .unsaved .button {
    margin-top: 10px;
  }

  .missing {
    display: flex;
    gap: 9px;
    padding: 14px 21px;
    color: var(--warning);
  }

  aside {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 14px;
  }

  .side {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    align-content: start;
    gap: 13px;
    padding: 20px;
    overflow-wrap: anywhere;
  }

  .side h2 {
    font-size: 15.5px;
  }

  .state {
    display: flex;
    align-items: flex-start;
    gap: 9px;
  }

  .state :global(svg) {
    margin-top: 2px;
  }

  .state.good :global(svg) {
    color: var(--good);
  }

  .state.warning {
    color: var(--warning);
  }

  .code {
    padding: 11px 13px;
    border-radius: 11px;
    background: var(--well);
    font-size: 12.5px;
    line-height: 19px;
    overflow-wrap: anywhere;
    word-break: break-all;
  }

  .change strong {
    color: var(--text);
    font-weight: 500;
  }

  ul {
    padding-left: 18px;
    font-size: 13px;
  }

  @media (max-width: 1080px) {
    .columns {
      grid-template-columns: minmax(0, 1fr);
    }

    aside {
      grid-template-columns: repeat(auto-fit, minmax(min(280px, 100%), 1fr));
    }
  }

  @media (max-width: 640px) {
    .row {
      grid-template-columns: minmax(0, 1fr);
      gap: 8px;
      padding-inline: 14px;
    }

    .stat {
      padding: 6px 14px;
    }

    .stat strong {
      font-size: 20px;
    }

    .hero > :global(img) {
      display: none;
    }
  }
</style>
