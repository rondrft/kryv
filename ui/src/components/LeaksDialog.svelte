<script lang="ts">
  import type { Leaks } from "../lib/api";
  import { count, list } from "../lib/text";
  import Dialog from "./Dialog.svelte";

  let { report, onclose }: { report: Leaks; onclose: () => void } = $props();
</script>

<Dialog
  title={report.leaks.length ? "The repository has values of the vault" : "No leaked values"}
  {onclose}
>
  {#each report.leaks as leak (`${leak.file} ${leak.key} ${leak.path}`)}
    <div>
      <strong class="mono">{leak.key}</strong>
      <p>
        In <span class="mono">{leak.path}</span>, {leak.isTracked
          ? "which git tracks now"
          : "only in the history"}{leak.commit ? `, since ${leak.commit}` : ""}
      </p>
    </div>
  {:else}
    <p>None of them is in {count(report.versions, "version")} of the files, history included.</p>
  {/each}
  {#if report.leaks.length}
    <p>
      Change these values where they are used, and then here: whoever has a copy of the repository
      has them. Deleting them from the files is not enough, because they stay in the history.
    </p>
  {/if}
  {#if report.isIncomplete}
    <p>This clone does not have the whole history, and what it lacks was not searched.</p>
  {/if}
  {#if report.skipped.length}
    <p>
      Not searched, because the value is short, common or in the example file: {list(report.skipped)}
    </p>
  {/if}
</Dialog>

<style>
  strong {
    color: var(--text);
    font-weight: 500;
  }
</style>
