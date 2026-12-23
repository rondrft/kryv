<script lang="ts">
  import { vault, type Screen } from "../lib/vault.svelte";
  import Countdown from "./Countdown.svelte";
  import Icon, { type IconName } from "./Icon.svelte";
  import Logo from "./Logo.svelte";
  import WindowControls from "./WindowControls.svelte";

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
    onclick={() => (vault.screen = screen)}
  >
    <Icon name={icon} />
    {label}
    {#if alert}
      <span class="dot warning" title={alert}></span>
      <span class="hidden-text">{alert}</span>
    {/if}
  </button>
{/snippet}

<aside class="panel" data-tauri-drag-region>
  <WindowControls />
  <div class="brand" data-tauri-drag-region><Logo size={28} /> Kryv</div>
  <nav>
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
    {@render item("Security", "shield", { name: "security" }, vault.shown.name === "security")}
    {@render item(
      "Account",
      "sync",
      { name: "account" },
      vault.shown.name === "account",
      alert,
    )}
  </nav>
  <div class="state card">
    <span class="open"><Icon name="unlock" /></span>
    <div>
      <strong>Vault unlocked</strong>
      <small class="muted"><Countdown /></small>
    </div>
    <button class="button" onclick={() => vault.lock()}>Lock now</button>
  </div>
</aside>

<style>
  aside {
    display: flex;
    flex: none;
    flex-direction: column;
    width: 244px;
    padding: 18px 14px 14px;
    background: var(--sidebar);
  }

  aside > :global(.controls) {
    margin-left: 2px;
  }

  .brand {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 20px 10px 22px;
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
</style>
