<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import core from "#lib/assets/core.webp";

  interface Folder {
    free: number | null;
    path: string;
    /** the downloads that are in it already */
    there: string[];
  }
  interface Plan {
    folder: string;
    model: string;
    own: string;
  }
  interface Progress {
    doing?: string;
    done?: number;
    note?: string;
    on: boolean;
    paused?: boolean;
    problem?: string;
    speed?: number;
    total?: number;
  }
  interface Info {
    ear: number;
    folder: Folder;
    models: { about: string; bytes: number; id: string; title: string }[];
    now: string | null;
    plan: Plan | null;
    state: Progress;
  }

  let info = $state<Info>();
  let progress = $state<Progress>({ on: false });
  let model = $state("original");
  let own = $state("");
  let folder = $state<Folder>();
  /** Whether the user's own file can hear, or what is wrong with it. */
  let checked = $state<{ hears?: boolean; problem?: string }>({});

  const showsProgress = $derived(progress.on || progress.paused);
  /** Something of ours is needed, downloaded already or not. */
  const ours = $derived(model !== "own" || checked.hears === false);
  const fetches = $derived(
    ours && !folder?.there.includes(model === "own" ? "ear" : model)
  );
  const inUse = $derived(info?.models.find((m) => m.title === info?.now)?.id);
  const size = $derived(
    info?.models.find((m) => m.id === model)?.bytes ?? info?.ear ?? 0
  );
  const done = $derived(
    progress.total ? (progress.done ?? 0) / progress.total : undefined
  );

  function gb(bytes: number): string {
    const n = bytes / 1e9;
    return `${n < 100 ? n.toFixed(1) : Math.round(n)} GB`;
  }

  function amount(p: Progress): string {
    if (!p.total) {
      return "";
    }
    const unit = p.total > 1e9 ? 1e9 : 1e6;
    const name = unit === 1e9 ? "GB" : "MB";
    const show = (n: number) => (n / unit).toFixed(unit === 1e9 ? 1 : 0);
    return `${show(p.done ?? 0)} of ${show(p.total)} ${name}`;
  }

  function left(p: Progress): string {
    if (!(p.speed && p.total)) {
      return "";
    }
    const seconds = (p.total - (p.done ?? 0)) / p.speed;
    const minutes = Math.round(seconds / 60);
    if (minutes < 1) {
      return "less than a minute left";
    }
    return minutes < 100
      ? `about ${minutes} min left`
      : `about ${Math.round(minutes / 60)} hours left`;
  }

  async function check() {
    checked = {};
    const path = own;
    if (!path.trim()) {
      return;
    }
    let result: typeof checked;
    try {
      result = { hears: await invoke<boolean>("check_model", { path }) };
    } catch (e) {
      result = { problem: String(e) };
    }
    if (path === own) {
      checked = result;
    }
  }

  async function browse() {
    const path = await invoke<string | null>("browse_model");
    if (path) {
      own = path;
      await check();
    }
  }

  async function change() {
    folder = (await invoke<Folder | null>("browse_folder")) ?? folder;
  }

  async function start() {
    if (!folder) {
      return;
    }
    if (model === "own") {
      await check();
      if (checked.hears === undefined) {
        checked.problem ??= "Choose your model file first.";
        return;
      }
    }
    progress = { on: true, doing: "Starting" };
    await invoke("install", { plan: { model, own, folder: folder.path } });
  }

  onMount(() => {
    const stop = listen<Progress>("setup", (e) => {
      progress = e.payload;
    });
    invoke<Info>("setup_info").then((now) => {
      info = now;
      progress = now.state;
      ({ folder } = now);
      if (now.plan) {
        ({ model, own } = now.plan);
        check();
      }
    });
    return () => stop.then((f) => f());
  });
</script>

<main>
  <header>
    <img src={core} alt="" width="52" height="52">
    <div>
      <h1>{info?.now ? "Change the model" : "Set up Nosedive"}</h1>
      <p>
        {#if info?.now}
          {info.now}
          is in use now.
        {:else}
          Pick a model. Nosedive gets everything else and starts.
        {/if}
      </p>
    </div>
  </header>

  {#if info && showsProgress}
    <div class="progress">
      <h2>{progress.paused ? "Paused" : progress.doing}</h2>
      <div
        class="bar"
        class:busy={progress.on && done === undefined}
        role="progressbar"
        aria-label={progress.doing ?? "Paused"}
        aria-valuemin="0"
        aria-valuemax="100"
        aria-valuenow={done === undefined ? undefined : Math.round(done * 100)}
      >
        <span style:width="{(done ?? 0) * 100}%"></span>
      </div>
      <p class="numbers">
        <span>{amount(progress)}</span>
        {#if progress.speed}
          <span>{Math.round(progress.speed / 1e6)} MB/s, {left(progress)}</span>
        {/if}
      </p>
      {#if progress.note}
        <p class="problem">{progress.note}</p>
      {/if}
      <p>
        {#if progress.paused}
          What is downloaded stays, and it goes on from there.
        {:else}
          You can close this window. It goes on in the background and starts by
          itself.
        {/if}
      </p>
    </div>
    <footer>
      {#if progress.paused}
        <button
          type="button"
          onclick={() => {
            progress = { on: false };
          }}
        >
          Back
        </button>
        <button type="button" class="main" onclick={start}>Go on</button>
      {:else}
        <button type="button" onclick={() => invoke("pause_install")}>
          Pause
        </button>
      {/if}
    </footer>
  {:else if info}
    <fieldset>
      <legend>Model</legend>
      {#each info.models as m (m.id)}
        <label>
          <input type="radio" name="model" value={m.id} bind:group={model}>
          <span>
            <strong>{m.title}</strong>
            {m.about}
          </span>
          <small>
            {#if m.id === inUse}
              in use
            {:else if folder?.there.includes(m.id)}
              on this PC
            {:else}
              {gb(m.bytes)}
            {/if}
          </small>
        </label>
      {/each}
      <label>
        <input type="radio" name="model" value="own" bind:group={model}>
        <span>
          <strong>My own</strong>
          A Qwen4-35B-A3B .basalt file you already have.
        </span>
      </label>
    </fieldset>

    {#if model === "own"}
      <div class="own">
        <input
          type="text"
          aria-label="Path to your model file"
          placeholder="C:\Models\my-qwen4.basalt"
          spellcheck="false"
          bind:value={own}
          onchange={check}
        >
        <button type="button" onclick={browse}>Browse</button>
      </div>
      {#if checked.problem}
        <p class="problem" role="alert">{checked.problem}</p>
      {:else if checked.hears}
        <p>This one can hear already, so it is used as it is.</p>
      {:else if checked.hears === false}
        <p>
          This one can't hear yet. Nosedive downloads the ear for it,
          {gb(info.ear)}. Your file stays as it is.
        </p>
      {/if}
    {/if}

    {#if ours && folder}
      <section>
        <div>
          <h2>Save it in</h2>
          <p class="path" title={folder.path}>{folder.path}</p>
          {#if folder.free !== null}
            <p>{gb(folder.free)} free</p>
          {/if}
        </div>
        <button type="button" onclick={change}>Change</button>
      </section>
    {/if}

    <footer>
      <p class:problem={progress.problem} role="status">
        {#if progress.problem}
          {progress.problem}
        {:else if !info.now}
          Needs an NVIDIA RTX 50 card with 16 GB, and 32 GB of RAM.
        {:else if fetches}
          This downloads {gb(size)} first. You can keep using Nosedive
          meanwhile. The old model stays on your PC.
        {:else}
          Nosedive restarts with it, which takes about half a minute.
        {/if}
      </p>
      <button
        type="button"
        class="main"
        disabled={model === inUse}
        onclick={start}
      >
        {#if info.plan && !progress.problem}
          Go on
        {:else if fetches}
          {info.now ? "Download and switch" : "Download and start"}
        {:else}
          {info.now ? "Switch" : "Start"}
        {/if}
      </button>
    </footer>
  {/if}
</main>

<style>
  main {
    display: flex;
    flex-direction: column;
    height: 100vh;
    padding: 24px 28px;
    font:
      400 14px / 1.45 "Inter Variable",
      sans-serif;
    color: #eceae7;
    background: #131416;
  }

  header {
    display: flex;
    gap: 14px;
    align-items: center;
    margin-bottom: 18px;
  }

  h1 {
    font-size: 20px;
    font-weight: 650;
    line-height: 1.25;
  }

  h2,
  strong {
    display: block;
    font-size: 14px;
    font-weight: 600;
    color: #eceae7;
  }

  p,
  label,
  small {
    color: #a5a29d;
  }

  small {
    margin-left: auto;
    font-size: 13px;
    white-space: nowrap;
  }

  fieldset {
    padding: 0;
    margin: 0 0 14px;
    border: 0;
  }

  legend {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }

  label {
    display: flex;
    gap: 14px;
    align-items: center;
    padding: 11px 14px;
    margin-bottom: 8px;
    cursor: pointer;
    background: #1c1d20;
    border: 1px solid #2a2b2e;
    border-radius: 8px;
  }

  label:hover {
    border-color: #66686d;
  }

  label:has(:checked) {
    border-color: #ff7a29;
  }

  input[type="radio"] {
    flex: none;
    width: 18px;
    height: 18px;
    appearance: none;
    cursor: pointer;
    border: 2px solid #66686d;
    border-radius: 50%;
  }

  input[type="radio"]:checked {
    background: #ff7a29;
    border-color: #ff7a29;
    box-shadow: inset 0 0 0 3px #1c1d20;
  }

  .own {
    display: flex;
    gap: 8px;
    margin-bottom: 8px;
  }

  input[type="text"] {
    flex: 1;
    min-width: 0;
    height: 38px;
    padding: 0 12px;
    font: inherit;
    color: inherit;
    background: #0d0e10;
    border: 1px solid #3a3b3f;
    border-radius: 8px;
  }

  input[type="text"]::placeholder {
    color: #85827d;
  }

  section {
    display: flex;
    gap: 24px;
    align-items: center;
    justify-content: space-between;
    padding: 14px 0;
    margin-top: 6px;
    border-top: 1px solid #2a2b2e;
  }

  section div {
    min-width: 0;
  }

  .path {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .problem {
    color: #ff9a52;
  }

  button {
    flex: none;
    height: 38px;
    padding: 0 16px;
    font: inherit;
    font-weight: 550;
    color: inherit;
    cursor: pointer;
    background: #1c1d20;
    border: 1px solid #3a3b3f;
    border-radius: 8px;
  }

  button:hover {
    border-color: #66686d;
  }

  .main {
    color: #16100c;
    background: #ff7a29;
    border-color: #ff7a29;
  }

  .main:disabled {
    cursor: default;
    opacity: 0.4;
  }

  .main:hover:enabled {
    background: #ff9a52;
    border-color: #ff9a52;
  }

  :is(button, input):focus-visible {
    outline: 2px solid #ff7a29;
    outline-offset: 2px;
  }

  footer {
    display: flex;
    gap: 10px;
    align-items: center;
    justify-content: flex-end;
    margin-top: auto;
  }

  footer p {
    margin-right: auto;
    font-size: 13px;
  }

  .progress {
    display: flex;
    flex-direction: column;
    gap: 12px;
    margin: auto 0;
  }

  .bar {
    height: 8px;
    overflow: hidden;
    background: #2a2b2e;
    border-radius: 4px;
  }

  .bar span {
    display: block;
    height: 100%;
    background: #ff7a29;
    border-radius: 4px;
  }

  .busy span {
    width: 30% !important;
    animation: slide 1.4s ease-in-out infinite alternate;
  }

  @keyframes slide {
    to {
      translate: 234%;
    }
  }

  .numbers {
    display: flex;
    justify-content: space-between;
    min-height: 20px;
    font-variant-numeric: tabular-nums;
  }

  @media (prefers-reduced-motion: reduce) {
    .busy span {
      animation: none;
    }
  }
</style>
