<script lang="ts">
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";

  interface Shape {
    attrs: [string, string][];
    tag: string;
  }

  /** A ring around something on the screen, in thousandths of it. */
  interface Mark {
    bottom: number;
    label: string;
    left: number;
    right: number;
    top: number;
  }

  /** Rings go away by themselves after this many ms. */
  const FADE_AFTER = 12_000;

  let shapes = $state<Shape[]>([]);
  let marks = $state<Mark[]>([]);

  onMount(() => {
    let fade: ReturnType<typeof setTimeout>;
    const stops = [
      listen("clear", () => {
        shapes = [];
      }),
      listen<Shape>("shape", (e) => {
        shapes.push(e.payload);
      }),
      listen<Mark>("mark", (e) => {
        marks.push(e.payload);
        clearTimeout(fade);
        fade = setTimeout(() => {
          marks = [];
        }, FADE_AFTER);
      }),
      listen("wipe", () => {
        marks = [];
      }),
    ];
    return () => {
      clearTimeout(fade);
      for (const stop of stops) {
        stop.then((f) => f());
      }
    };
  });
</script>

<svg class="drawing" viewBox="0 0 800 600" aria-hidden="true">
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

{#each marks as mark, i (i)}
  <div
    class="mark"
    style:left="{mark.left / 10}vw"
    style:top="{mark.top / 10}vh"
    style:width="{(mark.right - mark.left) / 10}vw"
    style:height="{(mark.bottom - mark.top) / 10}vh"
  >
    <svg aria-hidden="true">
      <rect
        x="4"
        y="4"
        width="calc(100% - 8px)"
        height="calc(100% - 8px)"
        rx="18"
        pathLength="100"
      />
    </svg>
    {#if mark.label}
      <span class:below={mark.top < 90}>{mark.label}</span>
    {/if}
  </div>
{/each}

<style>
  .drawing {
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

  .mark {
    position: fixed;
    box-sizing: content-box;
    padding: 10px;
    margin: -10px;
  }

  .mark svg {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    overflow: visible;
    filter: drop-shadow(0 0 10px rgb(255 106 26 / 0.75));
  }

  .mark rect {
    fill: none;
    stroke: #ff6a1a;
    stroke-width: 6;
    stroke-linecap: round;
    stroke-dasharray: 100;
    animation: trace 380ms cubic-bezier(0.3, 0.1, 0.2, 1) backwards;
  }

  .mark span {
    position: absolute;
    bottom: calc(100% + 6px);
    left: 4px;
    padding: 4px 12px;
    font:
      650 17px / 1.3 "Inter Variable",
      sans-serif;
    color: #fff;
    white-space: nowrap;
    background: #141518;
    border: 2px solid #ff6a1a;
    border-radius: 10px;
    animation: pop 260ms 200ms cubic-bezier(0.2, 1.4, 0.4, 1) backwards;
  }

  .mark span.below {
    top: calc(100% + 6px);
    bottom: auto;
  }

  @keyframes trace {
    from {
      stroke-dashoffset: 100;
    }
  }

  @keyframes pop {
    from {
      opacity: 0;
      transform: scale(0.6);
    }
  }
</style>
