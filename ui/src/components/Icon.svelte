<script module lang="ts">
  const PATHS = {
    folder: "M3 7a2 2 0 0 1 2-2h4l2 2.5h8a2 2 0 0 1 2 2V17a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z",
    download: "M12 4v11m-4.5-4 4.5 4.5 4.5-4.5M5 20h14",
    shield: "M12 3 5 5.5V11c0 4.5 2.8 8 7 10 4.2-2 7-5.5 7-10V5.5z",
    sync: "M19 8.5A8 8 0 0 0 5 7.5M5 4v3.5h3.5M5 15.5a8 8 0 0 0 14 1M19 20v-3.5h-3.5",
    search: "M11 18a7 7 0 1 0 0-14 7 7 0 0 0 0 14m5-2 4.5 4.5",
    lock: "M6 11h12v9H6zm2.5 0V8a3.5 3.5 0 0 1 7 0v3",
    unlock: "M6 11h12v9H6zm2.5 0V8a3.5 3.5 0 0 1 6.8-1.2",
    check: "m5 12.5 4.5 4.5L19 7.5",
    warning: "M12 4 2.8 19.5h18.4zm0 6v4.5m0 2.6v.1",
    pencil: "m5 19 .9-4L16 4.9l3.1 3.1L9 18.1zM14 7l3 3",
    plus: "M12 5v14M5 12h14",
    undo: "M8.5 5 4.5 9l4 4M5 9h9a5 5 0 0 1 0 10h-4",
    copy: "M9 9h11v11H9zM5 15H4V4h11v1",
  };

  export type IconName = keyof typeof PATHS;
</script>

<script lang="ts">
  let { name, size = 18 }: { name: IconName; size?: number } = $props();
</script>

<svg width={size} height={size} viewBox="0 0 24 24" aria-hidden="true">
  <path d={PATHS[name]} />
</svg>

<style>
  svg {
    flex: none;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.7;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
</style>
