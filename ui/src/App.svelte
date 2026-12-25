<script lang="ts">
  import Sidebar from "./components/Sidebar.svelte";
  import Tour from "./components/Tour.svelte";
  import { settle } from "./lib/motion";
  import { vault } from "./lib/vault.svelte";
  import { welcome } from "./lib/welcome.svelte";
  import Account from "./screens/Account.svelte";
  import Create from "./screens/Create.svelte";
  import Detail from "./screens/Detail.svelte";
  import Projects from "./screens/Projects.svelte";
  import RecoveryKey from "./screens/RecoveryKey.svelte";
  import Refused from "./screens/Refused.svelte";
  import Restore from "./screens/Restore.svelte";
  import SecretKey from "./screens/SecretKey.svelte";
  import Security from "./screens/Security.svelte";
  import SignIn from "./screens/SignIn.svelte";
  import Unlock from "./screens/Unlock.svelte";

  const screen = $derived(vault.shown);

  $effect(() => {
    if (screen.name === "projects") welcome.showIfPending();
  });
</script>

<!-- The system menu offers to copy, print or save what is on the screen. -->
<svelte:window oncontextmenu={(event) => event.preventDefault()} />

{#if screen.name === "create"}
  <Create />
{:else if screen.name === "recoveryKey"}
  <RecoveryKey recoveryKey={screen.key} />
{:else if screen.name === "secretKey"}
  <SecretKey secretKey={screen.key} next={screen.next} />
{:else if screen.name === "signIn"}
  <SignIn />
{:else if screen.name === "unlock"}
  <Unlock />
{:else if screen.name === "newerVault" || screen.name === "notAVault"}
  <Refused reason={screen.name} />
{:else if screen.name === "restore"}
  <Restore step={screen.step} isFresh={screen.isFresh} />
{:else if screen.name === "loading"}
  <main class="panel content" data-tauri-drag-region></main>
{:else}
  <Sidebar />
  <main class="panel content">
    {#if screen.name === "projects"}
      <Projects />
    {:else if screen.name === "detail"}
      {#key screen.project}<Detail id={screen.project} />{/key}
    {:else if screen.name === "account"}
      <Account />
    {:else}
      <Security />
    {/if}
  </main>
  {#if welcome.isOpen}
    <Tour />
  {/if}
{/if}

<div class="notice" role="status">
  {#if vault.notice}
    <p
      class={["pill", { error: vault.notice.isError }]}
      in:settle={{ y: 8, duration: 200 }}
      out:settle={{ y: 8, duration: 140 }}
    >
      <span class={["dot", vault.notice.isError ? "warning" : "good"]}></span>
      {vault.notice.text}
    </p>
  {/if}
</div>

<style>
  .notice {
    position: fixed;
    inset: auto 0 32px;
    display: grid;
    justify-items: center;
    padding: 0 32px;
    pointer-events: none;
  }

  .notice p {
    max-width: 640px;
    height: auto;
    padding: 10px 16px;
    background: var(--raised);
    box-shadow: 0 12px 32px rgb(0 0 0 / 0.3);
    overflow-wrap: anywhere;
  }
</style>
