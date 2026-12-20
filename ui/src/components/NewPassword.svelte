<script lang="ts">
  import { onDestroy } from "svelte";
  import { api, type Strength } from "../lib/api";
  import { vault } from "../lib/vault.svelte";
  import Icon from "./Icon.svelte";
  import PasswordField from "./PasswordField.svelte";

  interface Props {
    password: string;
    isReady: boolean;
    label?: string;
    focus?: boolean;
  }

  let {
    password = $bindable(),
    isReady = $bindable(),
    label = "Master password",
    focus = false,
  }: Props = $props();

  const NAMES = ["Very weak", "Weak", "Fair", "Good", "Strong"];

  let repeated = $state("");
  let strength = $state.raw<Strength | null>(null);

  async function rate() {
    const typed = password;
    const rated = typed ? await vault.attempt(() => api.passwordStrength(typed)) : null;
    if (typed === password) strength = rated ?? null;
  }

  $effect(() => {
    if (!password) {
      strength = null;
      repeated = "";
    }
  });
  $effect(() => {
    isReady = strength?.isEnough === true && password === repeated;
  });
  onDestroy(() => (repeated = ""));

  const isLong = $derived(strength?.isLong === true);
  const rating = $derived.by(() => {
    if (!strength) return "Enter a password";
    return isLong ? (NAMES[strength.score] ?? "") : "Too short";
  });
  const advice = $derived.by(() => {
    if (!strength) return "A few random words work well";
    return isLong ? (strength.hint ?? "") : "";
  });
  const isDifferent = $derived(repeated !== "" && !password.startsWith(repeated));
</script>

<PasswordField {label} placeholder="At least 12 characters" {focus} bind:value={password} oninput={rate} />
<div class="meter">
  {#each [1, 2, 3, 4] as level (level)}
    <i class={{ on: strength && strength.score >= level, good: strength?.isEnough }}></i>
  {/each}
  <p>
    <span>{rating}</span>
    <span class="hint">{advice}</span>
  </p>
  <p class={["rule", { met: isLong }]}>
    <Icon name={isLong ? "check" : "warning"} size={15} />
    At least 12 characters
  </p>
</div>
<PasswordField label="Repeat it" placeholder="Repeat the password" reveal={false} bind:value={repeated} />
{#if isDifferent}<p class="error-text">The passwords are different</p>{/if}

<style>
  .meter {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 8px 6px;
    width: 100%;
    margin: 13px 0 12px;
    color: var(--muted);
    font-size: 13px;
    text-align: left;
  }

  i {
    height: 5px;
    overflow: hidden;
    border-radius: 3px;
    background: var(--chip);
  }

  i::after {
    display: block;
    height: 100%;
    background: var(--warning);
    content: "";
    transform: scaleX(0);
    transform-origin: left;
    transition: transform 200ms var(--ease);
  }

  i.on::after {
    transform: none;
  }

  i.good::after {
    background: var(--good);
  }

  .meter p {
    display: flex;
    grid-column: 1 / -1;
    justify-content: space-between;
    gap: 16px;
  }

  .meter .rule {
    justify-content: flex-start;
    gap: 7px;
    color: var(--warning);
  }

  .meter .rule.met {
    color: var(--good);
  }

  .hint {
    text-align: right;
  }

  .error-text {
    margin-top: 8px;
  }
</style>
