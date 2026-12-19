<script lang="ts">
  import "@fontsource-variable/inter";

  let { children } = $props();
</script>

{@render children()}

<style>
  :global(*) {
    box-sizing: border-box;
    margin: 0;
  }

  :global(html),
  :global(body) {
    overflow: hidden;
    user-select: none;
    background: transparent;
  }
</style>
