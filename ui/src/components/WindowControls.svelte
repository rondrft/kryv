<script lang="ts">
  import { getCurrentWindow } from "@tauri-apps/api/window";

  const app = getCurrentWindow();
</script>

<div class="controls">
  <button class="close" aria-label="Close" title="Close" onclick={() => app.close()}></button>
  <button class="minimize" aria-label="Minimize" title="Minimize" onclick={() => app.minimize()}
  ></button>
  <button
    class="maximize"
    aria-label="Maximize"
    title="Maximize"
    onclick={() => app.toggleMaximize()}
  ></button>
</div>

<style>
  .controls {
    display: flex;
    margin: -6px;
  }

  button {
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    padding: 0;
    border-radius: 50%;
  }

  button::before {
    content: "";
    width: 12px;
    height: 12px;
    border-radius: 50%;
    background: var(--color);
    forced-color-adjust: none;
  }

  button:hover::before {
    opacity: 0.8;
  }

  .close {
    --color: #ff5f57;
  }

  .minimize {
    --color: #ffbc2f;
  }

  .maximize {
    --color: #28c840;
  }
</style>
