<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import core from "#lib/assets/orb.webp";

  interface Shown {
    label: string;
    state:
      | "loading"
      | "ready"
      | "listening"
      | "working"
      | "answer"
      | "failed"
      | "stopped";
  }

  /** How long the core stays lit after the last sound, in ms. */
  const FADE_AFTER = 600;
  /** The sprite sheet: each row is a bit further open, each column is the next moment of the fire inside. */
  const SHEET = { rows: 8, cols: 16, cell: 176, perSecond: 14 };
  const SIZE = 84;

  let shown = $state<Shown>({ state: "loading", label: "Loading" });
  let level = $state(0);
  let hears = $state(false);
  let width = $state(0);

  const on = $derived(shown.state === "listening" || shown.state === "working");

  /** How far open the core should be at this moment, 0 to 1. */
  function openness(seconds: number): number {
    const breath = Math.sin(seconds * 2.4) / 2 + 0.5;
    switch (shown.state) {
      case "loading":
        return 0.1 + 0.3 * breath;
      case "working":
        return 0.7 + 0.3 * Math.sin(seconds * 9) ** 2;
      case "answer":
        return 0.35 + 0.15 * breath;
      case "ready":
        return 0.03 + 0.05 * breath;
      case "listening":
        return hears ? 0.4 + 0.6 * level : 0.14 + 0.07 * breath;
      default:
        return 0;
    }
  }

  /** How fast it turns, in radians a second. */
  function spin(open: number): number {
    if (shown.state === "working") {
      return 2.6;
    }
    return on ? 0.12 + open * 0.5 : 0;
  }

  /** Draws the core until the returned function is called. */
  function animate(canvas: HTMLCanvasElement): () => void {
    const pen = canvas.getContext("2d");
    const sheet = new Image();
    sheet.src = core;
    let open = 0;
    let angle = 0;
    let speed = 0;
    let last = performance.now();
    let frame = requestAnimationFrame(draw);

    function draw(now: number) {
      frame = requestAnimationFrame(draw);
      const dt = Math.min((now - last) / 1000, 0.1);
      last = now;
      if (!(pen && sheet.complete)) {
        return;
      }
      const seconds = now / 1000;
      const target = openness(seconds);
      // opens at once, closes slowly
      open += (target - open) * (1 - Math.exp(-dt * (target > open ? 22 : 7)));
      speed += (spin(open) - speed) * (1 - Math.exp(-dt * 5));
      angle += speed * dt;

      const side = Math.round(SIZE * devicePixelRatio);
      canvas.width = side;
      canvas.height = side;
      pen.translate(side / 2, side / 2);
      pen.rotate(angle);
      const { rows, cols, cell, perSecond } = SHEET;
      const col = Math.floor(seconds * perSecond) % cols;
      const row = open * (rows - 1);
      const below = Math.floor(row);
      for (const [r, alpha] of [
        [below, 1],
        [below + 1, row - below],
      ]) {
        if (r < rows && alpha > 0) {
          pen.globalAlpha = alpha;
          pen.drawImage(
            sheet,
            col * cell,
            r * cell,
            cell,
            cell,
            -side / 2,
            -side / 2,
            side,
            side
          );
        }
      }
    }
    return () => cancelAnimationFrame(frame);
  }

  $effect(() => {
    invoke("pill", { width: Math.ceil(width) });
  });

  onMount(() => {
    let quiet: ReturnType<typeof setTimeout>;
    const stops = [
      listen<Shown>("orb", (e) => {
        shown = e.payload;
      }),
      listen<number>("level", (e) => {
        level = Math.max(e.payload, level * 0.8);
        if (e.payload > 0.05) {
          hears = true;
          clearTimeout(quiet);
          quiet = setTimeout(() => {
            hears = false;
          }, FADE_AFTER);
        }
      }),
    ];
    invoke<Shown>("shown").then((now) => {
      shown = now;
    });
    return () => {
      clearTimeout(quiet);
      for (const stop of stops) {
        stop.then((f) => f());
      }
    };
  });
</script>

<main>
  <canvas
    {@attach animate}
    class:off={shown.state === "stopped" || shown.state === "failed"}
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
    opacity: 0.7;
  }

  .pill {
    display: flex;
    gap: 8px;
    align-items: center;
    max-width: 440px;
    min-height: 28px;
    padding: 3px 5px 3px 12px;
    margin-top: -8px;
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
