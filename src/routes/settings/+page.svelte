<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import core from "#lib/assets/core.webp";

  interface Settings {
    hands_free: boolean;
    look: boolean;
    switch_key: string;
    talk_key: string;
  }
  type Key = "talk_key" | "switch_key";

  const ROWS: { key: Key; name: string; about: string }[] = [
    {
      key: "talk_key",
      name: "Talk",
      about: "Hold it, say what you want, let go.",
    },
    {
      key: "switch_key",
      name: "Turn on or off",
      about: "Press Esc twice to turn it off as well.",
    },
  ];

  let settings = $state<Settings>();
  let model = $state("");
  let waiting = $state<Key>();
  let problem = $state<{ key: Key; text: string }>();

  async function record(key: Key) {
    if (waiting) {
      return;
    }
    waiting = key;
    problem = undefined;
    try {
      settings = await invoke<Settings>("record_key", { which: key });
    } catch (e) {
      problem = { key, text: String(e) };
    }
    waiting = undefined;
  }

  async function handsFree(on: boolean) {
    settings = await invoke<Settings>("hands_free", { on });
  }

  async function look(on: boolean) {
    settings = await invoke<Settings>("look", { on });
  }

  onMount(async () => {
    model = await invoke<string>("model");
    settings = await invoke<Settings>("settings");
  });
</script>

<main>
  <header>
    <img src={core} alt="" width="52" height="52">
    <div>
      <h1>Nosedive</h1>
      <p>Voice control for Windows that runs on your own PC.</p>
    </div>
  </header>

  {#if settings}
    {#each ROWS as row (row.key)}
      <section class:dim={settings.hands_free && row.key === "talk_key"}>
        <div>
          <h2>{row.name}</h2>
          {#if problem?.key === row.key}
            <p class="problem" role="alert">{problem.text}</p>
          {:else}
            <p>{row.about}</p>
          {/if}
        </div>
        <button
          type="button"
          class="key"
          class:waiting={waiting === row.key}
          aria-label="Change the keys for: {row.name}"
          onclick={() => record(row.key)}
          onkeydown={(e) => waiting && e.preventDefault()}
          onkeyup={(e) => waiting && e.preventDefault()}
        >
          {#if waiting === row.key}
            Press your keys
          {:else}
            {#each settings[row.key].split("+") as name (name)}
              <kbd>{name}</kbd>
            {/each}
          {/if}
        </button>
      </section>
    {/each}

    <section>
      <div>
        <h2>Look at the screen</h2>
        <p>
          For "which one is cheapest?" or "press the green one". Pictures of
          your screen stay on this PC and are never saved.
        </p>
      </div>
      <label>
        <input
          type="checkbox"
          role="switch"
          aria-label="Look at the screen"
          aria-checked={settings.look}
          checked={settings.look}
          onchange={(e) => look(e.currentTarget.checked)}
        >
      </label>
    </section>

    <section>
      <div>
        <h2>Hands-free <em>experimental</em></h2>
        <p>
          The microphone stays on, and Nosedive judges from your voice when
          you're done. Sometimes it acts too early and corrects itself.
        </p>
      </div>
      <label>
        <input
          type="checkbox"
          role="switch"
          aria-label="Hands-free"
          aria-checked={settings.hands_free}
          checked={settings.hands_free}
          onchange={(e) => handsFree(e.currentTarget.checked)}
        >
      </label>
    </section>

    <section>
      <div>
        <h2>Model</h2>
        <p>
          {model}
          is in use. Switching to another one downloads it first, 39 GB, unless
          it is on this PC already.
        </p>
      </div>
      <button type="button" class="key" onclick={() => invoke("show_setup")}>
        Change
      </button>
    </section>
  {/if}
</main>

<style>
  main {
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

  h2 {
    font-size: 14px;
    font-weight: 600;
  }

  p {
    color: #a5a29d;
  }

  em {
    margin-left: 6px;
    font-size: 12px;
    font-style: normal;
    font-weight: 500;
    color: #ff9a52;
  }

  section {
    display: flex;
    gap: 24px;
    align-items: center;
    justify-content: space-between;
    min-height: 84px;
    padding: 16px 0;
    border-top: 1px solid #2a2b2e;
  }

  .dim {
    opacity: 0.5;
  }

  .problem {
    color: #ff9a52;
  }

  .key {
    display: flex;
    flex: none;
    gap: 5px;
    align-items: center;
    justify-content: center;
    min-width: 132px;
    height: 42px;
    padding: 0 8px;
    font: inherit;
    color: inherit;
    cursor: pointer;
    background: #1c1d20;
    border: 1px solid #3a3b3f;
    border-radius: 8px;
  }

  .key:hover {
    border-color: #66686d;
  }

  .key.waiting {
    color: #ff9a52;
    border-color: #ff7a29;
  }

  :is(.key, input):focus-visible {
    outline: 2px solid #ff7a29;
    outline-offset: 2px;
  }

  kbd {
    padding: 2px 8px;
    font: inherit;
    font-weight: 550;
    background: #313338;
    border-radius: 5px;
  }

  input {
    position: relative;
    display: block;
    width: 44px;
    height: 26px;
    appearance: none;
    cursor: pointer;
    background: #3a3b3f;
    border-radius: 13px;
    transition: background 150ms ease;
  }

  input::before {
    position: absolute;
    top: 3px;
    left: 3px;
    width: 20px;
    height: 20px;
    content: "";
    background: #eceae7;
    border-radius: 50%;
    transition: translate 150ms ease;
  }

  input:checked {
    background: #f0641e;
  }

  input:checked::before {
    translate: 18px;
  }
</style>
