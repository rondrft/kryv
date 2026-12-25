<script lang="ts">
  import { modal } from "../lib/focus.svelte";
  import { settle } from "../lib/motion";
  import { LABELS, moveFor, SLIDES, step, type Move } from "../lib/tour";
  import { welcome } from "../lib/welcome.svelte";
  import TourArt from "./TourArt.svelte";

  let index = $state(0);
  let nextButton: HTMLButtonElement | undefined = $state();

  const count = SLIDES.length;
  const isLast = $derived(index === count - 1);
  const current = $derived(SLIDES[index] ?? SLIDES[0]);

  function open(dialog: HTMLDialogElement) {
    const close = modal(dialog);
    nextButton?.focus();
    return close;
  }

  function apply(move: Move) {
    const next = step(index, move, count);
    if (next === null) welcome.close();
    else index = next;
  }

  function go(target: number) {
    index = target;
  }

  function cancel(event: Event) {
    // The browser would hide the dialog at once, without its transition.
    event.preventDefault();
    apply("close");
  }

  function keydown(event: KeyboardEvent) {
    const move = moveFor(event.key);
    // Escape arrives as the cancel event, and buttons already answer Enter themselves.
    if (move === null || move === "close") return;
    if (event.key === "Enter" && event.target instanceof HTMLButtonElement) return;
    event.preventDefault();
    apply(move);
  }
</script>

<dialog
  class="tour"
  {@attach open}
  oncancel={cancel}
  onkeydown={keydown}
  aria-label={LABELS.tour}
  transition:settle={{ duration: 180 }}
>
  <section
    class="sheet"
    aria-roledescription="carousel"
    aria-label={LABELS.tour}
    transition:settle={{ y: 10, scale: 0.98, duration: 200 }}
  >
    <button class="skip link" onclick={() => apply("close")}>{LABELS.skip}</button>
    <div class="viewport">
      <div class="track" style:transform="translateX({-index * 100}%)">
        {#each SLIDES as slide, position (slide.art)}
          <div
            class={["slide", { current: position === index }]}
            role="group"
            aria-roledescription="slide"
            aria-label={LABELS.position(position, count)}
            inert={position !== index}
          >
            <TourArt art={slide.art} />
            <h2>{slide.title}</h2>
            <p class="muted">{slide.text}</p>
            {#if slide.art === "ready"}
              <button class="button add" onclick={() => welcome.close(true)}>
                {LABELS.addFolder}
              </button>
            {/if}
          </div>
        {/each}
      </div>
    </div>
    <footer>
      <button class="button" onclick={() => apply("back")} disabled={index === 0}>
        {LABELS.back}
      </button>
      <div class="pips">
        {#each SLIDES as slide, position (slide.art)}
          <button
            class={["pip", { current: position === index }]}
            aria-label={LABELS.dot(position, slide.title)}
            aria-current={position === index ? "step" : undefined}
            onclick={() => go(position)}
          ></button>
        {/each}
      </div>
      <button class="button primary" bind:this={nextButton} onclick={() => apply("next")}>
        {isLast ? LABELS.finish : LABELS.next}
      </button>
    </footer>
    <p class="hidden-text" aria-live="polite">
      {LABELS.position(index, count)}: {current.title}
    </p>
  </section>
</dialog>

<style>
  dialog {
    width: 100vw;
    max-width: none;
    height: 100vh;
    max-height: none;
    padding: clamp(8px, 5vh, 40px) clamp(8px, 4vw, 32px);
    border: 0;
    background: rgb(0 0 0 / 0.45);
    color: var(--text);
  }

  dialog[open] {
    display: grid;
    grid-template: minmax(0, 1fr) / minmax(0, 1fr);
    place-items: center;
  }

  dialog::backdrop {
    display: none;
  }

  .sheet {
    position: relative;
    display: grid;
    grid-template: minmax(0, 1fr) auto / minmax(0, 1fr);
    width: min(560px, 100%);
    max-height: 100%;
    overflow: hidden;
    padding: clamp(12px, 4vh, 28px) 0 clamp(12px, 3vh, 22px);
    border: 1px solid var(--edge);
    border-radius: 24px;
    background:
      radial-gradient(420px 200px at 50% 0, var(--glow-blue), transparent) no-repeat,
      var(--raised);
    box-shadow: 0 24px 64px rgb(0 0 0 / 0.4);
  }

  /* Over the window material, the soft edge of this shadow comes out as white specks. */
  :global(:root.glass) .sheet {
    box-shadow: none;
  }

  .skip {
    position: absolute;
    top: 16px;
    right: 18px;
    z-index: 1;
    font-size: 13px;
  }

  .viewport {
    overflow: hidden auto;
  }

  .track {
    display: flex;
    transition: transform 200ms var(--ease);
  }

  .slide {
    display: grid;
    flex: 0 0 100%;
    justify-items: center;
    align-content: start;
    gap: 10px;
    min-height: min(330px, 60vh);
    padding: 8px clamp(16px, 7vw, 40px) 0;
    text-align: center;
  }

  .slide :global(svg) {
    max-height: 38vh;
    margin-bottom: clamp(4px, 2vh, 14px);
  }

  h2 {
    font-size: 22px;
    font-weight: 700;
    letter-spacing: -0.02em;
  }

  p {
    max-width: 400px;
    line-height: 1.5;
  }

  .add {
    margin-top: 8px;
  }

  footer {
    display: grid;
    grid-template-columns: 1fr auto 1fr;
    align-items: center;
    gap: 12px;
    padding: clamp(10px, 3vh, 18px) clamp(12px, 5vw, 28px) 0;
  }

  footer > :first-child {
    justify-self: start;
  }

  footer > :last-child {
    justify-self: end;
    min-width: 116px;
  }

  @media (max-height: 420px) {
    .slide :global(svg) {
      display: none;
    }

    .slide {
      padding-top: 24px;
    }
  }

  @media (max-width: 480px) {
    footer {
      grid-template-columns: 1fr 1fr;
    }

    .pips {
      grid-row: 1;
      grid-column: 1 / -1;
      justify-self: center;
    }

    footer > :last-child {
      min-width: 0;
    }
  }

  .pips {
    display: flex;
    gap: 4px;
  }

  .pip {
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    padding: 0;
    border-radius: 12px;
  }

  .pip::after {
    content: "";
    width: 8px;
    height: 8px;
    border-radius: 4px;
    background: var(--faint);
    transition:
      transform 200ms var(--ease),
      background-color 200ms var(--ease);
  }

  .pip.current::after {
    background: var(--accent);
    transform: scale(1.25);
  }

  @media (prefers-reduced-motion: reduce) {
    .track {
      transition: none;
    }

    .slide {
      transition: opacity 180ms var(--ease);
    }

    .slide:not(.current) {
      opacity: 0;
    }

    .pip::after {
      transition: none;
    }
  }
</style>
