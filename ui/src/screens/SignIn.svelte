<script lang="ts">
  import Gate from "../components/Gate.svelte";
  import SignIn from "../components/SignIn.svelte";
  import { vault } from "../lib/vault.svelte";
</script>

<Gate
  title="Bring your vault here"
  text="Sign in to the account where another computer of yours synchronizes its vault."
  width={460}
>
  <SignIn next={{ name: "restore", step: "match", isFresh: true }} />
  <button class="link" onclick={() => (vault.screen = { name: "create" })}>Go back</button>
</Gate>

<style>
  .link {
    margin-top: 14px;
  }
</style>
