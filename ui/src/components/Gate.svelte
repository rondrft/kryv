<script lang="ts">
  import type { Snippet } from "svelte";
  import Logo from "./Logo.svelte";
  import ThemeToggle from "./ThemeToggle.svelte";
  import WindowControls from "./WindowControls.svelte";

  interface Props {
    title: string;
    text: string;
    step?: string;
    width?: number;
    children: Snippet;
  }

  let { title, text, step = "", width = 420, children }: Props = $props();
</script>

<main class="panel content">
  <header data-tauri-drag-region>
    <WindowControls />
    <div class="side"><span class="muted">{step}</span><ThemeToggle /></div>
  </header>
  <section class="card" style:width="{width}px">
    <Logo size={52} />
    <h1>{title}</h1>
    <p class="muted intro">{text}</p>
    {@render children()}
  </section>
</main>

<style>
  main {
    display: flex;
    flex-direction: column;
    padding: 16px 15px clamp(12px, 4vh, 32px) 25px;
  }

  header {
    display: flex;
    flex: none;
    margin-bottom: 10px;
    align-items: center;
    justify-content: space-between;
  }

  .side {
    display: flex;
    align-items: center;
    gap: 14px;
  }

  section {
    display: grid;
    justify-items: center;
    max-width: 100%;
    margin: auto;
    padding: clamp(18px, 4.5vh, 35px) clamp(14px, 5vw, 32px);
    border-radius: 26px;
    text-align: center;
    animation: enter 200ms var(--ease);
  }

  section > :global(*) {
    min-width: 0;
    max-width: 100%;
  }

  @media (max-width: 640px) {
    main {
      padding-inline: 12px 4px;
    }
  }

  @media (max-height: 560px) {
    section > :global(svg) {
      display: none;
    }

    h1 {
      margin-top: 0;
    }
  }

  h1 {
    margin-top: 20px;
    font-size: 28px;
    letter-spacing: -0.03em;
  }

  .intro {
    margin: 5px 0 22px;
    font-size: 14.5px;
  }
</style>
