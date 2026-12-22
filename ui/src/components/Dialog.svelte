<script lang="ts">
  import type { Snippet } from "svelte";
  import { settle } from "../lib/motion";

  interface Props {
    title: string;
    onclose: () => void;
    children: Snippet;
    actions?: Snippet;
  }

  let { title, onclose, children, actions }: Props = $props();

  const open = (dialog: HTMLDialogElement) => dialog.showModal();

  function cancel(event: Event) {
    // The browser would hide the dialog at once, without its transition.
    event.preventDefault();
    onclose();
  }
</script>

<dialog
  {@attach open}
  oncancel={cancel}
  {onclose}
  aria-labelledby="dialog-title"
  transition:settle={{ duration: 160 }}
>
  <section transition:settle={{ scale: 0.98, duration: 160 }}>
    <h2 id="dialog-title">{title}</h2>
    <div class="body muted">{@render children()}</div>
    <footer>
      <button class="button" onclick={onclose}>{actions ? "Cancel" : "Close"}</button>
      {@render actions?.()}
    </footer>
  </section>
</dialog>

<style>
  dialog {
    width: 100vw;
    max-width: none;
    height: 100vh;
    max-height: none;
    padding: 48px 32px;
    border: 0;
    background: rgb(0 0 0 / 0.45);
    color: var(--text);
  }

  dialog[open] {
    display: grid;
    place-items: center;
  }

  dialog::backdrop {
    display: none;
  }

  section {
    width: min(520px, 100%);
    max-height: 100%;
    overflow: auto;
    padding: 24px;
    border: 1px solid var(--edge);
    border-radius: 22px;
    background: var(--raised);
    box-shadow: 0 24px 64px rgb(0 0 0 / 0.4);
  }

  /* Over the window material, the soft edge of this shadow comes out as white specks. */
  :global(:root.glass) section {
    box-shadow: none;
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
