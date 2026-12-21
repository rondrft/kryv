<script lang="ts">
  import type { Art } from "../lib/tour";

  let { art }: { art: Art } = $props();
</script>

{#snippet folder(x: number, y: number, scale: number, delay = 0)}
  <g class="pop" style:--delay="{delay}ms" transform="translate({x} {y}) scale({scale})">
    <path
      fill="#3263d7"
      d="M1 8a7 7 0 0 1 7-7h10c2 0 3.5.8 4.6 2.1L25.5 6H48a6 6 0 0 1 6 6v16H1z"
    />
    <rect x="7" y="8" width="42" height="10" rx="2.5" fill="#d5e3fd" />
    <rect y="11" width="56" height="33" rx="6.5" fill="url(#tour-folder)" />
  </g>
{/snippet}

{#snippet padlock(x: number, y: number, delay = 0)}
  <g class="pop" style:--delay="{delay}ms" transform="translate({x} {y})">
    <circle r="19" class="accent" />
    <path d="M-6-2v-4a6 6 0 0 1 12 0v4" fill="none" stroke="#fff" stroke-width="2.6" />
    <rect x="-9" y="-3" width="18" height="13" rx="3" fill="#fff" />
  </g>
{/snippet}

<svg viewBox="0 0 280 160" aria-hidden="true">
  <defs>
    <linearGradient id="tour-folder" x2="0" y2="1">
      <stop stop-color="#7fb1fd" />
      <stop offset="1" stop-color="#437af1" />
    </linearGradient>
    <clipPath id="tour-badge">
      <rect width="125" height="125" rx="28" />
    </clipPath>
  </defs>

  {#if art === "vault"}
    <rect class="glass pop" x="64" y="18" width="152" height="124" rx="24" />
    <rect class="chip pop" style:--delay="60ms" x="86" y="112" width="58" height="8" rx="4" />
    <rect class="chip pop" style:--delay="90ms" x="86" y="126" width="36" height="6" rx="3" />
    {@render folder(102, 34, 1.4, 80)}
    {@render padlock(190, 112, 220)}
  {:else if art === "folder"}
    {@render folder(22, 48, 1.55)}
    {#each [".env", ".env.local", ".env.production"] as name, index (name)}
      <g class="pop" style:--delay="{140 + index * 90}ms">
        <path class="trail" d="M112 {82 + (index - 1) * 6}C124 {82 + (index - 1) * 6} 124 {38 + index * 42} 136 {38 + index * 42}" />
        <rect class="glass" x="136" y={24 + index * 42} width="136" height="28" rx="10" />
        <text class="mono" x="148" y={43 + index * 42}>{name}</text>
      </g>
    {/each}
  {:else if art === "ways"}
    <g class="pop">
      <rect class="glass" x="16" y="22" width="108" height="118" rx="18" />
      <text class="mono strong" x="32" y="48">.env</text>
      {#each [0, 1, 2] as row (row)}
        <rect class="chip" x="32" y={62 + row * 20} width={40 - row * 6} height="8" rx="4" />
        <rect class="accent soft" x={78 - row * 6} y={62 + row * 20} width="30" height="8" rx="4" />
      {/each}
    </g>
    <text class="faint or pop" style:--delay="90ms" x="140" y="86">or</text>
    <g class="pop" style:--delay="160ms">
      <rect class="terminal" x="156" y="22" width="108" height="118" rx="18" />
      <circle cx="174" cy="38" r="3.5" fill="#ff5f57" />
      <circle cx="186" cy="38" r="3.5" fill="#febc2e" />
      <circle cx="198" cy="38" r="3.5" fill="#28c840" />
      <text class="mono prompt" x="170" y="70">&gt; kryv run</text>
      <text class="mono dim" x="170" y="90">-- npm start</text>
      <rect class="cursor" x="170" y="102" width="8" height="12" rx="1.5" />
    </g>
  {:else if art === "move"}
    {#each [24, 172] as x, index (x)}
      <g class="pop" style:--delay="{index * 220}ms">
        <rect class="glass" {x} y="34" width="84" height="60" rx="12" />
        <rect class="chip" x={x + 34} y="96" width="16" height="12" />
        <rect class="chip" x={x + 22} y="108" width="40" height="6" rx="3" />
        {@render folder(x + 24, 48, 0.65, index * 220 + 60)}
      </g>
    {/each}
    <g class="pop" style:--delay="110ms">
      <path class="trail" d="M114 64h52" />
      <path class="arrow" d="M160 58l7 6-7 6" />
      <rect class="glass" x="114" y="104" width="52" height="24" rx="8" />
      <text class="mono small" x="122" y="120">.kryv</text>
    </g>
    <g class="pop" style:--delay="300ms" transform="translate(140 144)">
      <circle cx="-14" r="6" fill="none" stroke="#f5b83d" stroke-width="3" />
      <path d="M-8 0h22m-6 0v5m-6-5v4" fill="none" stroke="#f5b83d" stroke-width="3" />
    </g>
  {:else if art === "lock"}
    <g class="pop">
      <circle class="ring" cx="96" cy="82" r="48" />
      <circle class="sweep" cx="96" cy="82" r="48" transform="rotate(-90 96 82)" />
    </g>
    {@render padlock(96, 82, 120)}
    <g class="pop" style:--delay="220ms">
      <path
        class="cloud"
        d="M188 104h54a16 16 0 0 0 2-32 22 22 0 0 0-42-6 18 18 0 0 0-14 38z"
      />
      <path class="cross" d="M186 116l60-62" />
    </g>
  {:else}
    {@render folder(30, 88, 0.9, 160)}
    {@render folder(208, 30, 0.75, 240)}
    <g class="pop" style:--delay="60ms">
      <svg x="92" y="18" width="96" height="96" viewBox="0 0 125 125">
        <g clip-path="url(#tour-badge)">
          <path fill="#042d80" d="M0 0h125v125H0z" />
          <path
            fill="#fff"
            d="M29 9 73 1q3-.4 3.5 2.5L78 8l12-3q3-.5 3.7 2.5l1.3 4.5 10-2.5q3-.5 3.7 2.5L111 24H40z"
          />
          <path fill="#67a9fe" d="M0 20C0 13 5 9 12 9h25c11 0 10 13 20 13h62c4 0 6 3 6 6v97H0z" />
          <path fill="#3f80fd" d="M0 38c20-14 40 1 57-2s33-14 44-14h18c4 0 6 3 6 6v97H0z" />
          <path fill="#2b66f5" d="M0 57h38c27 5 47-12 57-17s20-6 30-6v91H0z" />
          <path fill="#1a50df" d="M60 73c30 0 45-22 65-22v74H60z" />
          <path fill="#0a38b5" d="M80 88c25-5 30-16 45-16v53H80z" />
          <path fill="#032b80" d="M85 108c20-8 25-17 40-17v34H80z" />
          <path
            fill="#c3dcfe"
            d="M0 49c15-5 28-1 38 7 14 12 14 13 29 17 15 2 28 15 28 29 0 10-3 18-9 23H0z"
          />
          <path fill="#6ca8fd" d="M0 125c40-3 55-22 80-22 8 0 12 1 15 3-1 8-4 14-9 19z" />
          <path
            fill="none"
            stroke="#fff"
            stroke-width="1.5"
            d="M0 49c15-5 28-1 38 7 14 12 14 13 29 17 15 2 28 15 28 29"
          />
          <path fill="#dfcdf0" d="M7 96a7 5 0 0 1 14 0 7 5 0 0 1-14 0m56-2a7 5 0 0 1 14 0 7 5 0 0 1-14 0" />
          <path
            fill="#081226"
            stroke="#081226"
            stroke-width="2"
            stroke-linejoin="round"
            d="M13.5 88q8-5 14-5c4 0 4 4 3.5 7a6.8 6.8 0 0 1-13-3zM51 86q6-4 11-4c4 0 4 4 3.5 6a6 6 0 0 1-11.5-3z"
          />
          <path fill="none" stroke="#081226" stroke-width="2.2" stroke-linecap="round" d="M40.5 95q3.5 2 7-.8" />
          <path fill="#fff" d="M26 85.6a1.8 1.8 0 1 0 4 0 1.8 1.8 0 1 0-4 0m34.5-1.6a1.6 1.6 0 1 0 3.4 0 1.6 1.6 0 1 0-3.4 0" />
        </g>
      </svg>
    </g>
    <rect class="chip pop" style:--delay="200ms" x="104" y="128" width="72" height="8" rx="4" />
  {/if}
</svg>

<style>
  svg {
    display: block;
    width: 100%;
    max-width: 320px;
    height: auto;
    margin: 0 auto;
    overflow: visible;
  }

  .glass {
    fill: var(--raised);
    stroke: var(--edge);
  }

  .chip {
    fill: var(--chip);
  }

  .accent {
    fill: var(--accent);
  }

  .soft {
    opacity: 0.55;
  }

  .terminal {
    fill: #17171a;
    stroke: rgb(255 255 255 / 0.1);
  }

  text {
    fill: var(--muted);
    font-size: 12px;
  }

  .mono {
    font-family: var(--mono);
  }

  .strong {
    fill: var(--text);
    font-weight: 600;
  }

  .small {
    font-size: 11px;
  }

  .or {
    font-size: 13px;
    text-anchor: middle;
  }

  .faint {
    fill: var(--faint);
  }

  .prompt {
    fill: #7ee2a8;
  }

  .dim {
    fill: #8b8b91;
  }

  .cursor {
    fill: #f5f5f7;
  }

  .trail {
    fill: none;
    stroke: var(--outline);
    stroke-width: 2;
    stroke-dasharray: 4 5;
    stroke-linecap: round;
  }

  .arrow {
    fill: none;
    stroke: var(--outline);
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  .ring {
    fill: none;
    stroke: var(--chip);
    stroke-width: 9;
  }

  .sweep {
    fill: none;
    stroke: var(--accent);
    stroke-width: 9;
    stroke-linecap: round;
    stroke-dasharray: 226 302;
  }

  .cloud {
    fill: var(--raised);
    stroke: var(--edge);
    stroke-width: 1.5;
  }

  .cross {
    stroke: var(--faint);
    stroke-width: 4;
    stroke-linecap: round;
  }

  /* One entrance when the slide comes into view, never a loop. */
  .pop {
    transform-box: fill-box;
    transform-origin: center;
  }

  :global(.current) .pop {
    animation: pop 420ms var(--ease) var(--delay, 0ms) both;
  }

  @keyframes pop {
    from {
      opacity: 0;
      translate: 0 8px;
      scale: 0.94;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    :global(.current) .pop {
      animation: none;
    }
  }
</style>
