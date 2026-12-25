<script lang="ts">
  import { secret } from "../lib/shield";

  let { label, value }: { label: string; value: string } = $props();
</script>

<div class="mono" role="group" aria-label={label} {@attach secret}>
  {#each value.split("-") as group, index (index)}<span>{group}</span>{/each}
</div>

<style>
  div {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(max(64px, 21%), 1fr));
    gap: 10px 8px;
    width: 100%;
    margin-bottom: 22px;
    padding: 18px 16px;
    border: 1px solid var(--edge);
    border-radius: 15px;
    background: var(--well);
    font-size: 15px;
    user-select: text;
    cursor: text;
  }
</style>
