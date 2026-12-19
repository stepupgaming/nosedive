<script lang="ts">
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";

  interface Shape {
    attrs: [string, string][];
    tag: string;
  }

  let shapes = $state<Shape[]>([]);

  onMount(() => {
    const stops = [
      listen("clear", () => {
        shapes = [];
      }),
      listen<Shape>("shape", (e) => {
        shapes.push(e.payload);
      }),
    ];
    return () => {
      for (const stop of stops) {
        stop.then((f) => f());
      }
    };
  });
</script>

<svg viewBox="0 0 800 600" aria-hidden="true">
  {#each shapes as shape, i (i)}
    <g>
      <svelte:element
        this={shape.tag}
        xmlns="http://www.w3.org/2000/svg"
        {...Object.fromEntries(shape.attrs)}
      />
    </g>
  {/each}
</svg>

<style>
  svg {
    position: fixed;
    inset: 16vh 0 0;
    width: 100%;
    height: 72vh;
    overflow: visible;
    filter: drop-shadow(0 10px 24px rgb(0 0 0 / 0.35));
  }

  g {
    transform-origin: center;
    transform-box: fill-box;
    animation: pop 320ms cubic-bezier(0.2, 1.4, 0.4, 1) backwards;
  }

  @keyframes pop {
    from {
      opacity: 0;
      transform: scale(0.6);
    }
  }
</style>
