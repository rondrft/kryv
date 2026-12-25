<script lang="ts">
  import { MediaQuery } from "svelte/reactivity";
  import { updates } from "../lib/updates.svelte";
  import { vault, type Screen } from "../lib/vault.svelte";
  import Countdown from "./Countdown.svelte";
  import Icon, { type IconName } from "./Icon.svelte";
  import Logo from "./Logo.svelte";
  import WindowControls from "./WindowControls.svelte";

  /** Without room for the names, they are in the tooltips. The style has the same width. */
  const isNarrow = new MediaQuery("(max-width: 900px)", false);

  /** What the user would not notice in the other screens. */
  const alert = $derived.by(() => {
    if (!vault.account) return "";
    if (!vault.account.isSignedIn) return "This PC is signed out";
    return vault.account.conflicts > 0 ? "There are variables to decide" : "";
  });
</script>

{#snippet item(label: string, icon: IconName, screen: Screen, isActive: boolean, alert = "")}
  <button
    class={["item", { active: isActive }]}
    aria-current={isActive ? "page" : undefined}
    title={isNarrow.current ? label : undefined}
    onclick={() => (vault.screen = screen)}
  >
    <Icon name={icon} />
    <span class="name">{label}</span>
    {#if alert}
      <span class="dot warning" title={alert}></span>
      <span class="hidden-text">{alert}</span>
    {/if}
  </button>
{/snippet}

<aside class="panel" aria-label="Kryv" data-tauri-drag-region>
  <WindowControls />
  <div class="brand" data-tauri-drag-region><Logo size={28} /> <span class="name">Kryv</span></div>
  <nav aria-label="Screens">
    <h3>Workspace</h3>
    {@render item(
      "Projects",
      "folder",
      { name: "projects" },
      vault.shown.name === "projects" || vault.shown.name === "detail",
    )}
    {@render item(
      "Restore",
      "download",
      { name: "restore", step: "match", isFresh: false },
      false,
    )}
    <h3>Account</h3>
    {@render item(
      "Security",
      "shield",
      { name: "security" },
      vault.shown.name === "security",
      updates.current?.found ? "There is a new version of Kryv" : "",
    )}
    {@render item(
      "Account",
      "sync",
      { name: "account" },
      vault.shown.name === "account",
      alert,
    )}
  </nav>
  <div class="state card">
    <span class="open" title={isNarrow.current ? "Vault unlocked" : undefined}><Icon name="unlock" /></span>
    <div class="name">
      <strong>Vault unlocked</strong>
      <small class="muted"><Countdown /></small>
    </div>
    <button
      class="button"
      title={isNarrow.current ? "Lock now" : undefined}
      onclick={() => vault.lock()}
    >
      <Icon name="lock" /><span class="name">Lock now</span>
    </button>
  </div>
</aside>

<style>
  aside {
    display: flex;
    flex: none;
    flex-direction: column;
    width: 244px;
    padding: 18px 14px 14px;
    overflow: hidden auto;
    background: var(--sidebar);
    scrollbar-width: none;
  }

  aside > :global(.controls) {
    margin-left: 2px;
  }

  .brand {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: clamp(10px, 2.5vh, 20px) 10px clamp(10px, 2.5vh, 22px);
    font-size: 20px;
    font-weight: 650;
    letter-spacing: -0.02em;
  }

  .brand :global(svg) {
    pointer-events: none;
  }

  nav {
    display: grid;
    gap: 4px;
    margin-bottom: 14px;
  }

  h3 {
    padding: 0 12px 6px;
    color: var(--faint);
    font-size: 13px;
    font-weight: 500;
  }

  h3:not(:first-child) {
    padding-top: 14px;
  }

  .item {
    display: flex;
    align-items: center;
    gap: 13px;
    height: 38px;
    padding: 0 12px;
    border: 1px solid transparent;
    border-radius: 13px;
    color: var(--muted);
    font-size: 15px;
    font-weight: 500;
  }

  .item .dot {
    margin-left: auto;
  }

  .item .name {
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .item:hover {
    color: var(--text);
  }

  .item.active {
    border-color: var(--active-edge);
    background: var(--active);
    color: var(--text);
    font-weight: 600;
  }

  .state {
    display: grid;
    grid-template-columns: auto 1fr;
    align-items: center;
    gap: 0 12px;
    margin-top: auto;
    padding: 12px 14px 14px;
  }

  .open {
    display: grid;
    color: var(--good);
  }

  strong,
  small {
    display: block;
    font-size: 13.5px;
    line-height: 16px;
  }

  strong {
    font-weight: 600;
  }

  small {
    font-size: 12.5px;
  }

  .state .button {
    grid-column: 1 / -1;
    min-height: 33px;
    margin-top: 11px;
    border-radius: 12px;
  }

  .state .button :global(svg) {
    display: none;
  }

  @media (max-width: 900px) {
    aside {
      align-items: center;
      width: 84px;
      padding: 18px 5px 10px;
    }

    aside > :global(.controls) {
      margin: -6px 0;
    }

    /* Still read by screen readers. */
    .name,
    h3 {
      position: absolute;
      width: 1px;
      height: 1px;
      padding: 0;
      overflow: hidden;
      clip-path: inset(50%);
      white-space: nowrap;
    }

    .item {
      position: relative;
      justify-content: center;
      width: 48px;
      padding: 0;
    }

    .item .dot {
      position: absolute;
      top: 6px;
      right: 6px;
    }

    .state {
      display: grid;
      grid-template-columns: auto;
      justify-items: center;
      padding: 10px 6px 6px;
      border-radius: 16px;
    }

    .state .button {
      width: 38px;
      min-height: 34px;
      margin-top: 8px;
      padding: 0;
    }

    .state .button :global(svg) {
      display: block;
    }
  }

  @media (max-width: 900px) and (max-height: 400px) {
    .brand,
    .open {
      display: none;
    }

    nav {
      margin-top: 12px;
    }

    .state {
      padding: 0;
      border: 0;
      background: none;
    }

    .state .button {
      margin-top: 0;
    }
  }

  @media (max-width: 480px) {
    aside {
      width: 74px;
      padding-inline: 0;
    }
  }
</style>
