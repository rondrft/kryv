<script lang="ts">
  let { size }: { size: number } = $props();
</script>

<svg width={size} height={size * 0.79} viewBox="0 0 56 44" aria-hidden="true">
  <defs>
    <linearGradient id="folder" x2="0" y2="1">
      <stop stop-color="#7fb1fd" />
      <stop offset="1" stop-color="#437af1" />
    </linearGradient>
  </defs>
  <path
    fill="#3263d7"
    d="M1 8a7 7 0 0 1 7-7h10c2 0 3.5.8 4.6 2.1L25.5 6H48a6 6 0 0 1 6 6v16H1z"
  />
  <rect x="7" y="8" width="42" height="10" rx="2.5" fill="#d5e3fd" />
  <rect y="11" width="56" height="33" rx="6.5" fill="url(#folder)" />
</svg>

<style>
  svg {
    flex: none;
  }
</style>
