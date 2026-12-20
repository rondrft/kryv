<script lang="ts">
  let { size }: { size: number } = $props();
</script>

<svg width={size} height={size} viewBox="0 0 28 28" aria-hidden="true">
  <rect width="28" height="28" rx="8" />
  <path d="M10.2 7.5v13M18.3 7.5l-7.7 7.2M12.7 12.8l5.8 7.7" />
</svg>

<style>
  rect {
    fill: var(--primary);
  }

  path {
    fill: none;
    stroke: var(--on-primary);
    stroke-width: 2.4;
    stroke-linecap: round;
  }
</style>
