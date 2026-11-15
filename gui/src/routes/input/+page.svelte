<script lang="ts">
  import { onMount } from "svelte";
  import { Channel, invoke } from "@tauri-apps/api/core";
  import DmxGrid from "$lib/DmxGrid.svelte";
  import NewWindowMenu from "$lib/NewWindowMenu.svelte";
  import HistoryPlot from "$lib/HistoryPlot.svelte";
  import { formatAddressList, parseAddressList } from "$lib/addresses";
  import {
    artnetParts,
    inRange,
    type InputSnapshot,
    type InputSource,
    type NetInterface,
    type SerialDevice,
  } from "$lib/ipc";

  // --- Source selection (top strip) ---
  let protocol = $state<"artNet" | "sacn" | "enttec">("artNet");
  let sacnUniverse = $state(1);
  let nic = $state(""); // "" listens on every interface
  let artnetAddress = $state(0);
  let serialPort = $state("");
  let dmxPort = $state(0);
  let mode = $state<"grid" | "history">("grid");

  let interfaces = $state<NetInterface[]>([]);
  let serialPorts = $state<SerialDevice[]>([]);

  // --- Live data ---
  let snap = $state.raw<InputSnapshot | null>(null);
  let openError = $state<string | null>(null);
  let hovered = $state<number | null>(null);
  let chosenSource = $state(""); // "" picks automatically

  // --- History view ---
  let watch = $state.raw<number[]>([]);
  let watchText = $state("");
  let watchGeneration = -1;
  let span = $state(30);
  let paused = $state(false);
  let plot = $state<ReturnType<typeof HistoryPlot> | null>(null);

  const EMPTY = new Array(512).fill(0);
  let watched = $derived(new Set(watch));
  let watchTextValid = $derived(parseAddressList(watchText) !== null);

  let source = $derived.by<InputSource | null>(() => {
    if (protocol === "sacn") {
      return inRange(sacnUniverse, 1, 63999)
        ? { type: "sacn", universe: sacnUniverse, nic: nic || null }
        : null;
    }
    if (protocol === "artNet") {
      return inRange(artnetAddress, 0, 32767) ? { type: "artNet", portAddress: artnetAddress } : null;
    }
    return serialPort ? { type: "enttec", port: serialPort, dmxPort } : null;
  });
  let sourceKey = $derived(JSON.stringify(source));

  // Opens and closes are queued so that they never overlap.
  let queue: Promise<void> = Promise.resolve();
  let generation = 0;

  function reopen(next: InputSource | null) {
    const mine = ++generation;
    snap = null;
    openError = null;
    chosenSource = "";
    queue = queue.then(async () => {
      if (mine !== generation) return; // superseded while waiting
      try {
        if (!next) {
          await invoke("input_close");
          return;
        }
        const channel = new Channel<InputSnapshot>();
        channel.onmessage = (message) => {
          if (mine !== generation) return;
          snap = message;
          if (message.watchGeneration === watchGeneration) plot?.push(message.history, message.now);
        };
        await invoke("input_open", { source: next, channel });
        await sendWatch();
      } catch (e) {
        if (mine === generation) openError = String(e);
      }
    });
  }

  async function sendWatch() {
    plot?.reset();
    watchGeneration = (await invoke<number | null>("input_set_watch", { addresses: watch })) ?? -1;
  }

  function setWatch(addresses: number[]) {
    watch = addresses;
    watchText = formatAddressList(addresses);
    queue = queue.then(sendWatch).catch(() => {});
  }

  function toggleWatched(address: number) {
    setWatch(watched.has(address) ? watch.filter((a) => a !== address) : [...watch, address].sort((a, b) => a - b));
  }

  function commitWatchText() {
    const parsed = parseAddressList(watchText);
    if (parsed) setWatch(parsed);
  }

  $effect(() => {
    const next: InputSource | null = JSON.parse(sourceKey);
    // Short delay so that typing a universe number does not open each digit.
    const timer = setTimeout(() => reopen(next), 250);
    return () => clearTimeout(timer);
  });

  $effect(() => {
    const id = chosenSource || null;
    invoke("input_select_source", { id }).catch(() => {});
  });

  async function refreshDevices() {
    [interfaces, serialPorts] = await Promise.all([
      invoke<NetInterface[]>("list_interfaces"),
      invoke<SerialDevice[]>("list_serial_ports"),
    ]);
    if (serialPort && !serialPorts.some((p) => p.port === serialPort)) serialPort = "";
    if (nic && !interfaces.some((i) => i.ip === nic)) nic = "";
  }

  onMount(() => {
    refreshDevices();
  });

  function fmt(n: number | null | undefined, digits = 1, unit = ""): string {
    return n == null || !Number.isFinite(n) ? "–" : `${n.toFixed(digits)}${unit}`;
  }

  function age(ms: number | null): string {
    if (ms == null) return "–";
    return ms < 1000 ? `${ms.toFixed(0)} ms` : `${(ms / 1000).toFixed(1)} s`;
  }

  let error = $derived(openError ?? snap?.error ?? null);
  let hoveredValue = $derived(hovered !== null && snap ? snap.values[hovered - 1] : null);
</script>

<div class="window">
  <div class="strip">
    <NewWindowMenu />

    <label class="field">
      <span>Input</span>
      <select bind:value={protocol}>
        <option value="artNet">Art-Net</option>
        <option value="sacn">sACN (E1.31)</option>
        <option value="enttec">Enttec DMX USB Pro</option>
      </select>
    </label>

    {#if protocol === "sacn"}
      <label class="field">
        <span>Universe</span>
        <input type="number" min="1" max="63999" bind:value={sacnUniverse} class:invalid={!source} style="width: 84px" />
      </label>
      <label class="field">
        <span>Network interface</span>
        <div class="row">
          <select bind:value={nic}>
            <option value="">All interfaces</option>
            {#each interfaces as i (i.ip)}
              <option value={i.ip}>{i.name} — {i.ip}</option>
            {/each}
          </select>
          <button onclick={refreshDevices} title="Refresh the list">↻</button>
        </div>
      </label>
    {:else if protocol === "artNet"}
      <label class="field">
        <span>Universe (Port-Address) <span class="hint">· net / sub / uni {artnetParts(artnetAddress)}</span></span>
        <input type="number" min="0" max="32767" bind:value={artnetAddress} class:invalid={!source} style="width: 84px" />
      </label>
    {:else}
      <label class="field">
        <span>USB port</span>
        <div class="row">
          <select bind:value={serialPort}>
            <option value="">{serialPorts.length ? "Select a port…" : "No USB interface found"}</option>
            {#each serialPorts as p (p.port)}
              <option value={p.port}>{p.label} — {p.port}</option>
            {/each}
          </select>
          <button onclick={refreshDevices} title="Refresh the list">↻</button>
        </div>
      </label>
    {/if}

    {#if snap && snap.sources.length > 1}
      <label class="field">
        <span>Source ({snap.sources.length} on this universe)</span>
        <select bind:value={chosenSource}>
          <option value="">Automatic</option>
          {#each snap.sources as s (s.id)}
            <option value={s.id}>{s.label}</option>
          {/each}
        </select>
      </label>
    {/if}

    <div class="spacer"></div>

    <div class="field">
      <span>View</span>
      <div class="segmented">
        <button class:on={mode === "grid"} onclick={() => (mode = "grid")}>Grid</button>
        <button class:on={mode === "history"} onclick={() => (mode = "history")}>History</button>
      </div>
    </div>
  </div>

  {#if error}
    <div class="banner error">{error}</div>
  {/if}

  <div class="body">
    <div class="main">
      {#if mode === "history"}
        <div class="history-bar">
          <label class="field grow">
            <span>Addresses to plot <span class="hint">· type a list such as 1-4, 10, or click squares below</span></span>
            <input
              type="text"
              placeholder="1-4, 10"
              bind:value={watchText}
              class:invalid={!watchTextValid}
              onchange={commitWatchText}
            />
          </label>
          <label class="field">
            <span>Time span</span>
            <select bind:value={span}>
              <option value={5}>5 s</option>
              <option value={10}>10 s</option>
              <option value={30}>30 s</option>
              <option value={60}>1 min</option>
              <option value={300}>5 min</option>
            </select>
          </label>
          <button onclick={() => (paused = !paused)}>{paused ? "Resume" : "Pause"}</button>
          <button onclick={() => setWatch([])} disabled={!watch.length}>Clear</button>
        </div>
        <div class="plot-area">
          {#if watch.length}
            <HistoryPlot bind:this={plot} addresses={watch} {span} {paused} />
          {:else}
            <div class="empty">Select one or more addresses to plot their value over time.</div>
          {/if}
        </div>
        <div class="mini-grid">
          <DmxGrid
            values={snap?.values ?? EMPTY}
            slotCount={snap?.slotCount || 512}
            dimmed={!snap?.active}
            highlighted={watched}
            onpick={(address, drag) => !drag && toggleWatched(address)}
            onhover={(address) => (hovered = address)}
          />
        </div>
      {:else}
        <DmxGrid
          values={snap?.values ?? EMPTY}
          slotCount={snap?.slotCount || 512}
          dimmed={!snap?.active}
          highlighted={watched}
          onhover={(address) => (hovered = address)}
        />
      {/if}
    </div>

    <aside>
      <div class="status" class:live={snap?.active}>
        {snap?.active ? "Receiving" : source ? "No signal" : "Not configured"}
      </div>

      <div class="rate">
        <strong>{fmt(snap?.rate.fps, 1)}</strong>
        <span>frames / s</span>
      </div>

      <dl>
        <dt>Average rate</dt>
        <dd>{fmt(snap?.rate.fpsAvg, 2, " Hz")}</dd>
        <dt>Frame period</dt>
        <dd>{fmt(snap?.rate.periodMs, 2, " ms")}</dd>
        <dt>Period min / max</dt>
        <dd>{fmt(snap?.rate.periodMinMs, 1)} / {fmt(snap?.rate.periodMaxMs, 1, " ms")}</dd>
        <dt>Jitter (std. dev.)</dt>
        <dd>{fmt(snap?.rate.jitterMs, 2, " ms")}</dd>
        <dt>Last frame</dt>
        <dd>{age(snap?.rate.lastFrameAgeMs ?? null)}</dd>
        <dt>Frames received</dt>
        <dd>{snap?.rate.frames ?? 0}</dd>
        <dt>Slots per frame</dt>
        <dd>{snap?.active ? snap.slotCount : "–"}</dd>
        <dt>Start code</dt>
        <dd>{snap?.active ? "0x00" : "–"}</dd>
        <dt>Other start codes</dt>
        <dd>{snap?.alternateStartCodes ?? 0}</dd>
        {#if protocol !== "enttec"}
          <dt>Sequence errors</dt>
          <dd class:bad={!!snap?.sequenceErrors}>{snap?.sequenceErrors ?? 0}</dd>
        {/if}
      </dl>

      <button class="reset" onclick={() => invoke("input_reset_stats")}>Reset statistics</button>

      <dl class="details">
        {#each snap?.details ?? [] as d (d.label)}
          <dt>{d.label}</dt>
          <dd>{d.value}</dd>
        {/each}
      </dl>

      <div class="hover">
        {#if hovered !== null}
          Address <strong>{hovered}</strong>
          {#if hoveredValue !== null}
            = <strong>{hoveredValue}</strong> ({Math.round((hoveredValue / 255) * 100)} %)
          {/if}
        {:else}
          Hover a square for its value
        {/if}
      </div>
    </aside>
  </div>
</div>

<style>
  .main {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-width: 0;
    padding: 10px;
    gap: 8px;
  }

  .history-bar {
    display: flex;
    align-items: end;
    gap: 10px;
  }

  .grow {
    flex: 1;
  }

  .plot-area {
    flex: 3;
    display: flex;
    min-height: 0;
    background: var(--panel);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 6px;
  }

  .mini-grid {
    flex: 2;
    display: flex;
    min-height: 0;
  }

  .empty {
    margin: auto;
    color: var(--muted);
  }

  aside {
    width: 270px;
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 12px;
    background: var(--panel);
    border-left: 1px solid var(--border);
    overflow-y: auto;
    user-select: text;
    -webkit-user-select: text;
  }

  .status {
    align-self: flex-start;
    padding: 3px 10px;
    border-radius: 999px;
    font-size: 11px;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    background: var(--panel-2);
    color: var(--muted);
  }

  .status.live {
    background: #173a2a;
    color: var(--ok);
  }

  .rate {
    display: flex;
    align-items: baseline;
    gap: 6px;
  }

  .rate strong {
    font-size: 34px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }

  .rate span {
    color: var(--muted);
  }

  dl {
    display: grid;
    /* Long labels wrap rather than squeezing the values. */
    grid-template-columns: fit-content(55%) 1fr;
    gap: 4px 10px;
    margin: 0;
  }

  dt {
    color: var(--muted);
  }

  dd {
    margin: 0;
    text-align: right;
    font-variant-numeric: tabular-nums;
    overflow-wrap: anywhere;
  }

  dd.bad {
    color: var(--danger);
    font-weight: 600;
  }

  .details {
    padding-top: 10px;
    border-top: 1px solid var(--border);
  }

  .reset {
    align-self: flex-start;
  }

  .hover {
    margin-top: auto;
    padding-top: 10px;
    border-top: 1px solid var(--border);
    color: var(--muted);
  }

  .hover strong {
    color: var(--text);
  }
</style>
