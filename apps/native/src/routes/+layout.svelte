<script lang="ts">
  import "@fontsource-variable/inter";
  import "@fontsource-variable/instrument-sans";
  import "@fontsource-variable/jetbrains-mono";
  import "@workspace/ui/globals.css";
  import { siteConfig } from "@workspace/core/config/site";
  import { ModeWatcher } from "mode-watcher";

  let { children } = $props();
</script>

<svelte:head>
  <title>{siteConfig.name}</title>
  <meta name="description" content={siteConfig.description}>
</svelte:head>

<ModeWatcher defaultMode="light" />
{@render children()}
