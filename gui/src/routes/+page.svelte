<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";

  let error = $state<string | null>(null);

  async function open(kind: "input" | "output") {
    try {
      error = null;
      await invoke("open_window", { kind });
    } catch (e) {
      error = String(e);
    }
  }
</script>

<main>
  <h1>DMX Tester</h1>
  <div class="choices">
    <button onclick={() => open("input")}>
      <svg viewBox="0 0 48 48" aria-hidden="true">
        <path d="M24 6v24m0 0-9-9m9 9 9-9M8 34v6h32v-6" />
      </svg>
      <strong>Input</strong>
      <span>Monitor a DMX signal</span>
    </button>
    <button onclick={() => open("output")}>
      <svg viewBox="0 0 48 48" aria-hidden="true">
        <path d="M24 30V6m0 0-9 9m9-9 9 9M8 34v6h32v-6" />
      </svg>
      <strong>Output</strong>
      <span>Send DMX values</span>
    </button>
  </div>
  <p class:error>{error ?? "Each click opens a new window with its own interface or universe."}</p>
</main>

<style>
  main {
    height: 100vh;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 18px;
    padding: 24px;
  }

  h1 {
    margin: 0;
    font-size: 18px;
    font-weight: 600;
    letter-spacing: 0.02em;
  }

  .choices {
    display: flex;
    gap: 20px;
    width: 100%;
    max-width: 560px;
  }

  .choices button {
    flex: 1;
    height: 190px;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 8px;
    border-radius: 12px;
    background: var(--panel);
  }

  .choices button:hover {
    border-color: var(--accent);
    background: var(--panel-2);
  }

  svg {
    width: 56px;
    height: 56px;
    fill: none;
    stroke: var(--accent);
    stroke-width: 3;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  strong {
    font-size: 20px;
  }

  span,
  p {
    color: var(--muted);
  }

  p {
    margin: 0;
    font-size: 12px;
  }

  p.error {
    color: var(--danger);
  }
</style>
