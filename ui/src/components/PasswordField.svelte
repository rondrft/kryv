<script lang="ts">
  import { secret } from "../lib/shield";

  interface Props {
    label: string;
    placeholder: string;
    value: string;
    focus?: boolean;
    reveal?: boolean;
    isKey?: boolean;
    oninput?: () => void;
  }

  let {
    label,
    placeholder,
    value = $bindable(),
    focus = false,
    reveal = true,
    isKey = false,
    oninput,
  }: Props = $props();

  let isVisible = $state(false);

  const start = (input: HTMLInputElement) => {
    if (focus) input.focus();
  };
</script>

<label class="field">
  <span>{label}</span>
  <div>
    <input
      class={["input", { mono: isKey, narrow: reveal }]}
      type={isVisible ? "text" : "password"}
      maxlength="256"
      autocomplete="off"
      spellcheck="false"
      {placeholder}
      {oninput}
      bind:value
      {@attach start}
      {@attach isVisible && secret}
    />
    {#if reveal}
      <button type="button" aria-pressed={isVisible} onclick={() => (isVisible = !isVisible)}>
        {isVisible ? "Hide" : "Show"}
      </button>
    {/if}
  </div>
</label>

<style>
  .field,
  div {
    position: relative;
    width: 100%;
  }

  .narrow {
    padding-right: 78px;
  }

  .mono {
    font-family: var(--mono);
    font-size: 13.5px;
  }

  /* The browser draws its own button in password fields. */
  input::-ms-reveal {
    display: none;
  }

  button {
    position: absolute;
    top: 8px;
    right: 8px;
    height: 29px;
    padding: 0 12px;
    border-radius: 9px;
    background: var(--chip);
    font-size: 13.5px;
    font-weight: 600;
  }
</style>
