<script lang="ts">
  import Gate from "../components/Gate.svelte";
  import { vault } from "../lib/vault.svelte";
</script>

<Gate
  title="Update Kryv to open this vault"
  text="A newer version of Kryv saved it in a format that this one does not understand. The vault was not changed."
>
  <button class="button primary large" onclick={() => vault.check()}>Try again</button>
</Gate>

<style>
  .button {
    width: 100%;
  }
</style>
