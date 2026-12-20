<script lang="ts">
  import { countdown, untilNextTick } from "../lib/text";
  import { vault } from "../lib/vault.svelte";

  let left = $state(0);

  // One timer per change of the text, and none while nobody is looking.
  $effect(() => {
    const { deadline } = vault;
    let timer = 0;
    const tick = () => {
      clearTimeout(timer);
      left = (deadline - performance.now()) / 1000;
      if (!document.hidden && left > 0) timer = window.setTimeout(tick, untilNextTick(left));
    };
    tick();
    document.addEventListener("visibilitychange", tick);
    return () => {
      clearTimeout(timer);
      document.removeEventListener("visibilitychange", tick);
    };
  });
</script>

Auto-locks in {countdown(left)}
