<script lang="ts">
  import { api, type Comparison, type EnvFile } from "../lib/api";
  import { count, list } from "../lib/text";
  import { vault } from "../lib/vault.svelte";
  import Dialog from "./Dialog.svelte";
  import Value from "./Value.svelte";

  interface Props {
    /** The project on the screen, and its file that is compared. */
    project: string;
    file: EnvFile;
    onclose: () => void;
  }

  let { project, file, onclose }: Props = $props();

  // svelte-ignore state_referenced_locally
  let other = $state(project);
  let files = $state.raw<EnvFile[]>([]);
  let chosen = $state("");
  let comparison = $state.raw<Comparison | null>(null);
  let isRevealing = $state(false);

  const projects = $derived(vault.projects.filter(({ id, files }) => id === project || files.length));
  /** Two projects usually have files with the same name. */
  const otherName = $derived.by(() => {
    const name = files.find(({ id }) => id === chosen)?.name ?? "";
    const owner = vault.projects.find(({ id }) => id === other);
    return other === project || !owner ? name : `${owner.name}/${name}`;
  });

  $effect(() => {
    const id = other;
    comparison = null;
    void vault.attempt(() => api.projectDetail(id)).then((detail) => {
      if (!detail || id !== other) return;
      files = detail.files.filter(({ id }) => id !== file.id);
      // The file with the same role in the other project is the likely one.
      chosen = (files.find(({ name }) => name === file.name) ?? files[0])?.id ?? "";
    });
  });

  $effect(() => {
    const right = chosen;
    comparison = null;
    isRevealing = false;
    if (!right) return;
    void vault.attempt(() => api.compare(file.id, right)).then((result) => {
      if (result && right === chosen) comparison = result;
    });
  });
</script>

<Dialog title="Compare {file.name}" {onclose}>
  <div class="choices">
    <label class="field">
      <span>Project</span>
      <select class="input" bind:value={other}>
        {#each projects as { id, name } (id)}
          <option value={id}>{name}{id === project ? " (this one)" : ""}</option>
        {/each}
      </select>
    </label>
    <label class="field">
      <span>File</span>
      <select class="input" bind:value={chosen} disabled={!files.length}>
        {#each files as { id, name } (id)}<option value={id}>{name}</option>{/each}
      </select>
    </label>
  </div>
  {#if comparison}
    {#each comparison.differences as { key, left, right } (key)}
      <div class="difference">
        <strong class="mono">{key}</strong>
        <span>{left && right ? "Different values" : `Only in ${left ? file.name : otherName}`}</span>
        {#if isRevealing}
          {#if left}
            <span class="mono">{file.name}</span><Value id={left} name="{key} in {file.name}" />
          {/if}
          {#if right}
            <span class="mono">{otherName}</span><Value id={right} name="{key} in {otherName}" />
          {/if}
        {/if}
      </div>
    {:else}
      <p>Both have the same variables with the same values.</p>
    {/each}
    {#if comparison.differences.length && comparison.same.length}
      <p>{count(comparison.same.length, "variable")} with the same value: {list(comparison.same)}</p>
    {/if}
    {#if comparison.differences.length}
      <button class="link" onclick={() => (isRevealing = !isRevealing)}>
        {isRevealing ? "Hide the values" : "Compare the values"}
      </button>
    {/if}
  {:else if !files.length}
    <p>There is no other file in this project. Choose another project.</p>
  {/if}
</Dialog>

<style>
  .choices {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(200px, 100%), 1fr));
    gap: 12px;
  }

  .difference {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1.4fr);
    align-items: center;
    gap: 6px 14px;
    padding-bottom: 10px;
    border-bottom: 1px solid var(--line);
  }

  .difference > span:nth-child(2) {
    text-align: right;
  }

  .mono {
    font-size: 12.5px;
  }

  @media (max-width: 480px) {
    .difference {
      grid-template-columns: minmax(0, 1fr);
    }

    .difference > span:nth-child(2) {
      text-align: left;
    }
  }

  strong {
    color: var(--text);
    font-size: 13.5px;
    font-weight: 500;
  }

  .link {
    justify-self: start;
  }
</style>
