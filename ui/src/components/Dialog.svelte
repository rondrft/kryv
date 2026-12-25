<script lang="ts">
  import type { Snippet } from "svelte";
  import { modal } from "../lib/focus.svelte";
  import { settle } from "../lib/motion";
  import Notice from "./Notice.svelte";

  interface Props {
    title: string;
    onclose: () => void;
    children: Snippet;
    actions?: Snippet;
  }

  let { title, onclose, children, actions }: Props = $props();

  // Two of them are there for a moment when one replaces the other.
  const id = $props.id();

  function cancel(event: Event) {
    // The browser would hide the dialog at once, without its transition.
    event.preventDefault();
    onclose();
  }
</script>

<dialog
  {@attach modal}
  oncancel={cancel}
  {onclose}
  aria-labelledby={id}
  transition:settle={{ duration: 160 }}
>
  <section transition:settle={{ scale: 0.98, duration: 160 }}>
    <h2 {id} {title}>{title}</h2>
    <div class="body muted">{@render children()}</div>
    <footer>
      <button class="button" onclick={onclose}>{actions ? "Cancel" : "Close"}</button>
      {@render actions?.()}
    </footer>
  </section>
  <Notice />
</dialog>

<style>
  dialog {
    width: 100vw;
    max-width: none;
    height: 100vh;
    max-height: none;
    padding: clamp(8px, 6vh, 48px) clamp(8px, 4vw, 32px);
    border: 0;
    background: rgb(0 0 0 / 0.45);
    color: var(--text);
  }

  dialog[open] {
    display: grid;
    grid-template: minmax(0, 1fr) / minmax(0, 1fr);
    place-items: center;
  }

  dialog::backdrop {
    display: none;
  }

  section {
    width: min(520px, 100%);
    display: grid;
    grid-template: auto minmax(0, 1fr) auto / minmax(0, 1fr);
    max-height: 100%;
    padding: clamp(14px, 4vh, 24px) 0;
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
    display: -webkit-box;
    overflow: hidden;
    padding: 0 24px;
    font-size: 18px;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    overflow-wrap: anywhere;
  }

  @media (max-height: 420px) {
    h2 {
      /* A long name would leave the first line almost empty. */
      word-break: break-all;
      -webkit-line-clamp: 1;
      line-clamp: 1;
    }
  }

  .body {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    align-content: start;
    gap: 12px;
    margin: 6px 0 clamp(8px, 2vh, 16px);
    /* Room for the outline of the focus, which the scrolling would cut. */
    padding: 4px 24px 6px;
    overflow: hidden auto;
    overflow-wrap: anywhere;
  }

  footer {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 10px;
    padding: 0 24px;
  }

  footer :global(.button) {
    padding-block: 6px;
    overflow-wrap: anywhere;
    white-space: normal;
  }

  @media (max-width: 480px) {
    h2,
    .body,
    footer {
      padding-inline: 16px;
    }
  }
</style>
