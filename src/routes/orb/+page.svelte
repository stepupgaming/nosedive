<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import { type Mood, Motion, painter } from "#lib/turbine.ts";

  interface Shown {
    label: string;
    state: Mood;
  }

  const SIZE = 96;

  let shown = $state<Shown>({ state: "loading", label: "Loading" });
  let level = $state(0);
  let width = $state(0);

  const on = $derived(shown.state === "listening" || shown.state === "working");

  /** Draws the turbine until the returned function is called. */
  function animate(canvas: HTMLCanvasElement): () => void {
    const motion = new Motion();
    let last = performance.now();
    let drawn = 0;
    let frame = 0;
    let gone = false;

    painter().then((paint) => {
      function draw(now: number) {
        frame = requestAnimationFrame(draw);
        const dt = Math.min((now - last) / 1000, 0.05);
        last = now;
        motion.step(dt, shown.state, level);
        const side = Math.round(SIZE * devicePixelRatio);
        if (!motion.still || drawn !== side) {
          paint(canvas, motion, side);
          drawn = side;
        }
      }
      if (!gone) {
        frame = requestAnimationFrame(draw);
      }
    });
    return () => {
      gone = true;
      cancelAnimationFrame(frame);
    };
  }

  $effect(() => {
    invoke("pill", { width: Math.ceil(width) });
  });

  onMount(() => {
    const stops = [
      listen<Shown>("orb", (e) => {
        shown = e.payload;
      }),
      listen<number>("level", (e) => {
        level = e.payload;
      }),
    ];
    invoke<Shown>("shown").then((now) => {
      shown = now;
    });
    return () => {
      for (const stop of stops) {
        stop.then((f) => f());
      }
    };
  });
</script>

<main>
  <canvas
    {@attach animate}
    class:off={shown.state === "stopped"}
    style:width="{SIZE}px"
    style:height="{SIZE}px"
    data-tauri-drag-region
  ></canvas>
  <div
    class="pill"
    class:failed={shown.state === "failed"}
    class:answer={shown.state === "answer"}
    bind:offsetWidth={width}
  >
    <span title={shown.label}>{shown.label}</span>
    {#if shown.state === "ready" || shown.state === "answer"}
      <button
        type="button"
        aria-label="Settings"
        onclick={() => invoke("show_settings")}
      >
        <svg viewBox="0 0 10 10" aria-hidden="true">
          <circle cx="2" cy="5" r="1" />
          <circle cx="5" cy="5" r="1" />
          <circle cx="8" cy="5" r="1" />
        </svg>
      </button>
    {:else if shown.state !== "loading"}
      <button
        type="button"
        aria-label={on ? "Stop listening" : "Start listening"}
        onclick={() => invoke("toggle")}
      >
        <svg viewBox="0 0 10 10" aria-hidden="true">
          {#if on}
            <rect x="2" y="2" width="6" height="6" rx="1" />
          {:else}
            <path d="M3 1.6 8.4 5 3 8.4z" />
          {/if}
        </svg>
      </button>
    {/if}
  </div>
</main>

<style>
  main {
    display: flex;
    flex-direction: column;
    align-items: center;
    font:
      500 13px / 1.25 "Inter Variable",
      sans-serif;
  }

  canvas {
    filter: drop-shadow(0 2px 5px rgb(0 0 0 / 0.45));
    transition: opacity 350ms ease;
  }

  .off {
    opacity: 0.6;
  }

  .pill {
    display: flex;
    gap: 8px;
    align-items: center;
    max-width: 440px;
    min-height: 28px;
    padding: 3px 5px 3px 12px;
    margin-top: -6px;
    color: #f4f5f7;
    background: rgb(16 17 20 / 0.92);
    border: 1px solid rgb(255 255 255 / 0.16);
    border-radius: 15px;
  }

  .pill:not(:has(button)) {
    padding-right: 12px;
  }

  .pill span {
    display: -webkit-box;
    -webkit-box-orient: vertical;
    overflow: hidden;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    text-wrap: balance;
  }

  .pill.answer {
    padding: 8px 10px 8px 18px;
    font-size: 21px;
    font-weight: 600;
    border-color: rgb(255 122 41 / 0.7);
    border-radius: 22px;
    animation: arrive 220ms cubic-bezier(0.2, 1.4, 0.4, 1);
  }

  @keyframes arrive {
    from {
      opacity: 0.4;
      transform: translateY(-8px) scale(0.85);
    }
  }

  .pill.failed {
    border-color: rgb(255 92 40 / 0.8);
  }

  button {
    display: grid;
    flex: none;
    place-items: center;
    width: 20px;
    height: 20px;
    padding: 0;
    cursor: pointer;
    background: #f4f5f7;
    border: 0;
    border-radius: 50%;
  }

  button:hover {
    background: #fff;
  }

  button svg {
    width: 12px;
    fill: #101114;
  }
</style>
