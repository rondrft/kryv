<script lang="ts">
  import type { Snippet } from "svelte";

  interface Props {
    title: string;
    onclose: () => void;
    children: Snippet;
    actions: Snippet;
  }

  let { title, onclose, children, actions }: Props = $props();

  const open = (dialog: HTMLDialogElement) => dialog.showModal();
</script>

<dialog {@attach open} {onclose} aria-labelledby="dialog-title">
  <h2 id="dialog-title">{title}</h2>
  <div class="body muted">{@render children()}</div>
  <footer>
    <button class="button" onclick={onclose}>Cancel</button>
    {@render actions()}
  </footer>
</dialog>

<style>
  dialog {
    width: min(520px, calc(100vw - 64px));
    max-height: calc(100vh - 96px);
    margin: auto;
    padding: 24px;
    border: 1px solid var(--edge);
    border-radius: 22px;
    background: var(--raised);
    color: var(--text);
    box-shadow: 0 24px 64px rgb(0 0 0 / 0.4);
    animation: enter 160ms ease-out;
  }

  dialog::backdrop {
    background: rgb(0 0 0 / 0.45);
  }

  h2 {
    font-size: 18px;
  }

  .body {
    display: grid;
    gap: 12px;
    margin: 10px 0 22px;
    overflow-wrap: anywhere;
  }

  footer {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 10px;
  }
</style>
