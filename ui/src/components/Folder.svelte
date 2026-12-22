<script lang="ts">
  import folder from "./folder.svg";

  let { size }: { size: number } = $props();
</script>

<!-- An image and not inline, because the list shows hundreds of them. -->
<img src={folder} width={size} height={size * 0.79} alt="" draggable="false" />

<style>
  img {
    flex: none;
  }
</style>
