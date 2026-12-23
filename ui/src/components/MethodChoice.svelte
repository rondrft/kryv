<script lang="ts">
  import type { Method } from "../lib/api";
  import Choice from "./Choice.svelte";

  let { method = $bindable(), disabled = false }: { method: Method; disabled?: boolean } = $props();
</script>

<Choice
  label="How to sign in"
  options={[
    { value: "github", label: "GitHub" },
    { value: "passkey", label: "Passkey" },
    { value: "recoveryCode", label: "Recovery code" },
  ]}
  value={method}
  {disabled}
  onchoose={(value) => (method = value)}
/>
