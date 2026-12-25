<script lang="ts">
  import Notice from "./components/Notice.svelte";
  import Sidebar from "./components/Sidebar.svelte";
  import Tour from "./components/Tour.svelte";
  import { dialogs, focusScreen } from "./lib/focus.svelte";
  import { vault } from "./lib/vault.svelte";
  import { welcome } from "./lib/welcome.svelte";
  import Account from "./screens/Account.svelte";
  import Create from "./screens/Create.svelte";
  import Detail from "./screens/Detail.svelte";
  import NewKey from "./screens/NewKey.svelte";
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
  $effect(() => {
    if (screen.name !== "loading") void focusScreen();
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
{:else if screen.name === "newKey"}
  <NewKey secretKey={screen.secretKey} recoveryKey={screen.recoveryKey} />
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
      <Account isKeySaved={screen.isKeySaved} />
    {:else}
      <Security />
    {/if}
  </main>
  {#if welcome.isOpen}
    <Tour />
  {/if}
{/if}

<Notice isCovered={dialogs.open > 0} />
