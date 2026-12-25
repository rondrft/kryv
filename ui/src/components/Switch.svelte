<script lang="ts">
  interface Props {
    label: string;
    checked: boolean;
    disabled?: boolean;
    /** Leaves the label to screen readers, when the text beside it already says it. */
    isBare?: boolean;
    onchange: (checked: boolean) => void;
  }

  let { label, checked, disabled = false, isBare = false, onchange }: Props = $props();
</script>

<label class={{ wide: !isBare }}>
  <span class={{ "hidden-text": isBare }}>{label}</span>
  <input
    type="checkbox"
    role="switch"
    {checked}
    {disabled}
    onchange={({ currentTarget }) => onchange(currentTarget.checked)}
  />
</label>

<style>
  label {
    position: relative;
    display: flex;
    align-items: center;
    font-weight: 500;
  }

  .wide {
    justify-content: space-between;
    gap: 14px;
  }

  input {
    position: relative;
    flex: none;
    width: 40px;
    height: 23px;
    margin: 0;
    border-radius: 12px;
    background: var(--switch);
    appearance: none;
  }

  input:checked {
    background: var(--accent);
  }

  input:disabled {
    opacity: 0.5;
  }

  input::after {
    position: absolute;
    inset: 3px auto auto 3px;
    width: 17px;
    height: 17px;
    border-radius: 50%;
    background: #ffffff;
    content: "";
    transition: transform 160ms var(--ease);
  }

  input:checked::after {
    transform: translateX(17px);
  }

  @media (forced-colors: active) {
    input {
      background: GrayText;
      forced-color-adjust: none;
    }

    input:checked {
      background: Highlight;
    }
  }
</style>
