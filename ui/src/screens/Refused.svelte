<script lang="ts">
  import Gate from "../components/Gate.svelte";
  import { vault } from "../lib/vault.svelte";

  const { reason }: { reason: "newerVault" | "notAVault" } = $props();

  const messages = {
    newerVault: {
      title: "Update Kryv to open this vault",
      text: "A newer version of Kryv saved it in a format that this one does not understand. The vault was not changed.",
    },
    notAVault: {
      title: "This file is not a Kryv vault",
      text: "The vault.db file in the Kryv data folder is damaged or belongs to another program. Nothing was changed. Put your vault back in its place, or move the file elsewhere to start again.",
    },
  };
</script>

<Gate {...messages[reason]}>
  <button class="button primary large" onclick={() => vault.check()}>Try again</button>
</Gate>

<style>
  .button {
    width: 100%;
  }
</style>
