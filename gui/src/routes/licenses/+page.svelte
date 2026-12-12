<script lang="ts">
  // Third-party software shipped in the app, with its licence texts. The list
  // is generated at build time (scripts/third-party-licenses.js).
  import { onMount } from "svelte";

  interface Package {
    name: string;
    version: string;
    license: string;
    url: string;
    ecosystem: "Rust" | "JavaScript";
    /** Indexes into `texts`. */
    texts: number[];
    /** The package ships no licence file: the standard text is shown. */
    standardText: boolean;
  }

  interface Licenses {
    frontendKnown: boolean;
    packages: Package[];
    texts: string[];
  }

  let data = $state.raw<Licenses | null>(null);
  let error = $state<string | null>(null);
  let filter = $state("");
  let open = $state<Record<string, boolean>>({});

  let shown = $derived.by(() => {
    const q = filter.trim().toLowerCase();
    const all = data?.packages ?? [];
    return q ? all.filter((p) => p.name.toLowerCase().includes(q) || p.license.toLowerCase().includes(q)) : all;
  });

  onMount(async () => {
    try {
      const response = await fetch("/licenses.json");
      if (!response.ok) throw new Error(await response.text());
      data = await response.json();
    } catch (e) {
      error = `The licence list could not be loaded (${e}).`;
    }
  });

  const key = (p: Package) => `${p.name}@${p.version}`;
</script>

<div class="page">
  <header>
    <h1>Third-Party Licenses</h1>
    <p>
      DMX Tester is built with the open source software listed below. Each entry shows the licence it is
      distributed under; select one to read the full text.
    </p>
    {#if data && !data.frontendKnown}
      <p class="note">Development build: JavaScript packages are only listed in built versions of the app.</p>
    {/if}
    <input type="text" placeholder="Filter by name or licence" bind:value={filter} />
  </header>

  {#if error}
    <p class="error">{error}</p>
  {:else if !data}
    <p class="muted">Loading…</p>
  {:else}
    <p class="muted count">
      {shown.length === data.packages.length ? `${data.packages.length} packages` : `${shown.length} of ${data.packages.length} packages`}
    </p>
    <ul>
      {#each shown as p (key(p))}
        <li>
          <details bind:open={open[key(p)]}>
            <summary>
              <span class="arrow" aria-hidden="true">{open[key(p)] ? "▾" : "▸"}</span>
              <span class="name">{p.name}</span>
              <span class="version">{p.version}</span>
              <span class="license">{p.license}</span>
              <span class="ecosystem">{p.ecosystem}</span>
            </summary>
            {#if open[key(p)]}
              <div class="body">
                <div class="url">{p.url}</div>
                {#if p.standardText}
                  <p class="note">This package does not ship a licence file; the standard text of its licence is shown.</p>
                {/if}
                {#each p.texts as t (t)}
                  <pre>{data.texts[t]}</pre>
                {/each}
              </div>
            {/if}
          </details>
        </li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .page {
    height: 100vh;
    overflow-y: auto;
    padding: 20px 24px 32px;
    user-select: text;
    -webkit-user-select: text;
  }

  header {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin-bottom: 12px;
  }

  h1 {
    margin: 0;
    font-size: 18px;
    font-weight: 600;
  }

  p {
    margin: 0;
    line-height: 1.45;
  }

  .muted,
  .note {
    color: var(--muted);
  }

  .note {
    font-size: 12px;
  }

  .error {
    color: var(--danger);
  }

  header input {
    max-width: 320px;
    margin-top: 4px;
  }

  .count {
    font-size: 12px;
    margin-bottom: 6px;
  }

  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    border-top: 1px solid var(--border);
  }

  li {
    border-bottom: 1px solid var(--border);
  }

  summary {
    display: grid;
    grid-template-columns: 10px minmax(0, 1fr) 90px minmax(0, 1fr) 80px;
    gap: 12px;
    align-items: baseline;
    padding: 6px 4px;
    cursor: pointer;
  }

  summary:hover {
    background: var(--panel);
  }

  /* A grid summary loses its marker in WebKit: an arrow span replaces it. */
  summary {
    list-style: none;
  }

  summary::-webkit-details-marker {
    display: none;
  }

  .arrow {
    color: var(--muted);
    font-size: 10px;
  }

  .name {
    font-weight: 600;
    overflow-wrap: anywhere;
  }

  .version,
  .ecosystem {
    color: var(--muted);
    font-variant-numeric: tabular-nums;
  }

  .license {
    overflow-wrap: anywhere;
  }

  .body {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 4px 4px 12px 20px;
  }

  .url {
    color: var(--muted);
    font-size: 12px;
    overflow-wrap: anywhere;
  }

  pre {
    margin: 0;
    padding: 10px 12px;
    background: var(--panel);
    border: 1px solid var(--border);
    border-radius: 6px;
    font-size: 11.5px;
    line-height: 1.45;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
</style>
