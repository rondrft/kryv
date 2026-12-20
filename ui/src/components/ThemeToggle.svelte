<script lang="ts">
  import { appearance, setAppearance } from "../lib/appearance.svelte";

  function toggle() {
    setAppearance({ theme: appearance.current.theme === "dark" ? "light" : "dark" });
  }
</script>

<button aria-label="Change theme" title="Change theme" onclick={toggle}>
  <svg width="18" height="18" viewBox="0 0 18 18" aria-hidden="true">
    <circle cx="9" cy="9" r="7" fill="none" stroke="currentColor" stroke-width="1.6" />
    <path d="M9 2a7 7 0 0 1 0 14z" fill="currentColor" />
  </svg>
</button>

<style>
  button {
    display: grid;
    flex: none;
    place-items: center;
    width: 37px;
    height: 37px;
    padding: 0;
    border: 1px solid var(--edge);
    border-radius: 50%;
    background: var(--chip);
  }
</style>
