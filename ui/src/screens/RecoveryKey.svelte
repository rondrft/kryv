<script lang="ts">
  import Gate from "../components/Gate.svelte";
  import { vault } from "../lib/vault.svelte";
  import { welcome } from "../lib/welcome.svelte";

  let { recoveryKey }: { recoveryKey: string } = $props();

  let typed = $state("");

  const groups = $derived(recoveryKey.split("-"));
  const isConfirmed = $derived(typed.trim().toUpperCase() === groups.at(-1));

  function finish(event: SubmitEvent) {
    event.preventDefault();
    if (!isConfirmed) return;
    welcome.offer();
    vault.screen = { name: "unlock" };
  }
</script>

<Gate
  title="Save your recovery key"
  text="It opens your vault if you forget the password. Write it on paper or keep it in a password manager."
  step="Step 2 of 2"
  width={460}
>
  <div class="key mono" aria-label="Recovery key">
    {#each groups as group, index (index)}<span>{group}</span>{/each}
  </div>
  <form onsubmit={finish}>
    <label class="field">
      <span>Type the last group to confirm that you saved it</span>
      <input
        class="input mono"
        maxlength="16"
        autocomplete="off"
        spellcheck="false"
        placeholder="Last group"
        bind:value={typed}
      />
    </label>
    <button class="button primary large" disabled={!isConfirmed}>I saved it, continue</button>
  </form>
  <p>Kryv shows this key only once. Anyone who has it can open your vault.</p>
</Gate>

<style>
  .key {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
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

  form {
    width: 100%;
  }

  .input {
    text-transform: uppercase;
  }

  .input::placeholder {
    font-family: var(--sans);
    text-transform: none;
  }

  .button {
    width: 100%;
    margin-top: 18px;
  }

  p {
    margin-top: 22px;
    color: var(--faint);
    font-size: 13px;
  }
</style>
