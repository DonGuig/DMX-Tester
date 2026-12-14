<script lang="ts">
  import { onMount } from "svelte";
  import { Channel, invoke } from "@tauri-apps/api/core";
  import DmxGrid from "$lib/DmxGrid.svelte";
  import NewWindowMenu from "$lib/NewWindowMenu.svelte";
  import HistoryPlot, { seriesColor } from "$lib/HistoryPlot.svelte";
  import { tooltip } from "$lib/tooltip";
  import { formatAddressList, parseAddressList } from "$lib/addresses";
  import {
    artnetParts,
    inRange,
    type InputSnapshot,
    type InputSource,
    type NetInterface,
    type DriverIssue,
    type SerialDevice,
  } from "$lib/ipc";

  // Explanations of the protocol-specific rows the backend sends, by label.
  const DETAIL_HELP: Record<string, string> = {
    Protocol: "How the DMX data reaches this computer.",
    Universe: "The sACN universe number listened to (1–63999). Each universe carries one 512-slot DMX stream, sent to its own multicast group.",
    "Port-Address": "The full 15-bit Art-Net universe number (0–32767), made of Net, Sub-Net and Universe.",
    "Net / Sub / Uni": "The three parts of the Art-Net Port-Address: Net (0–127), Sub-Net (0–15) and Universe (0–15).",
    Port: "The serial port the USB interface appears as on this computer.",
    Model:
      "Interface model, as reported by the interface. Interfaces that do not report one are handled as an Enttec DMX USB Pro. \"Untested\" models are supported from their published protocol but have not been tried with DMX Tester yet.",
    "DMX port": "Which DMX connector of the interface is read, on interfaces that have more than one.",
    "Serial number": "Serial number reported by the interface, useful to tell several identical widgets apart.",
    Firmware: "Firmware version reported by the interface.",
    "Source name": "Name the sending device or software gives itself in its sACN packets.",
    "Source address": "IP address of the device sending this universe.",
    "Source port": "UDP port the packets were sent from.",
    CID: "Component Identifier: a unique ID (UUID) of the sACN sender. It stays the same even if the sender's IP address changes.",
    Priority: "sACN priority of this source (0–200, default 100). When several sources send the same universe, receivers follow the one with the highest priority.",
    "Sequence number": "Counter the sender increments with each packet (0–255, wrapping). Receivers use it to detect lost or out-of-order packets. In Art-Net, 0 means the sender does not use it.",
    Synchronisation: "Universe on which the sender sends sACN sync packets. When set, receivers hold new data until the sync packet arrives, so several universes change at exactly the same time.",
    "Preview data": "Whether the sender flags this data as preview only, meant for visualisers rather than for driving actual fixtures.",
    "Physical port": "The DMX input port of the Art-Net node this data originally came from, as reported by the sender (informational only).",
    "Receive queue overflows": "Times the interface reported that its receive buffer overflowed, so frames were lost before reaching the computer.",
    "Receive overruns": "Times the interface reported a receive overrun: a frame arrived before the previous one had been handled, so data was lost.",
    Timing: "Frame timings are measured when data reaches the computer, not on the DMX line itself. USB transfer adds jitter, so the real line is usually steadier than shown.",
    "Last alternate start code": "Start code of the most recent packet that did not carry ordinary levels (non-zero start code), such as 0xCC for RDM.",
  };

  // --- Source selection (top strip) ---
  let protocol = $state<"artNet" | "sacn" | "enttec">("artNet");
  let sacnUniverse = $state(1);
  let nic = $state(""); // "" listens on every interface
  let artnetAddress = $state(0);
  let serialPort = $state("");
  let dmxPort = $state(0);
  let mode = $state<"grid" | "history">("grid");
  let showPanel = $state(true); // the statistics panel on the right

  let interfaces = $state<NetInterface[]>([]);
  let serialPorts = $state<SerialDevice[]>([]);
  let driverIssues = $state<DriverIssue[]>([]);

  // --- Live data ---
  let snap = $state.raw<InputSnapshot | null>(null);
  let openError = $state<string | null>(null);
  let hovered = $state<number | null>(null);
  let chosenSource = $state(""); // "" picks automatically

  // Statistics panel: while paused it keeps showing the snapshot taken at pause time.
  let statsPaused = $state(false);
  let frozen = $state.raw<InputSnapshot | null>(null);
  let stats = $derived(statsPaused ? frozen : snap);

  function toggleStatsPaused() {
    frozen = snap;
    statsPaused = !statsPaused;
  }

  // --- History view ---
  let watch = $state.raw<number[]>([]);
  let watchText = $state("");
  let watchGeneration = -1;
  let span = $state(30);
  let paused = $state(false);
  let showGrid = $state(true);
  let splitGraphs = $state(false);
  let plot = $state<ReturnType<typeof HistoryPlot> | null>(null);

  const EMPTY = new Array(512).fill(0);
  let watched = $derived(new Set(watch));
  // Each watched square is outlined in the colour of its line in the plot.
  let watchColors = $derived(new Map(watch.map((address, i) => [address, seriesColor(i)])));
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
    statsPaused = false; // frozen figures would belong to the previous source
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
    [interfaces, serialPorts, driverIssues] = await Promise.all([
      invoke<NetInterface[]>("list_interfaces"),
      invoke<SerialDevice[]>("list_serial_ports"),
      invoke<DriverIssue[]>("usb_driver_issues"),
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
        <option value="enttec">DMX USB Pro & compatible</option>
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

    <button
      class="panel-toggle"
      class:on={showPanel}
      onclick={() => ((showPanel = !showPanel), (hovered = null))}
      aria-pressed={showPanel}
      aria-label="Signal information panel"
      title={showPanel ? "Hide the signal information panel" : "Show the signal information panel"}
    >
      <svg viewBox="0 0 16 16" aria-hidden="true">
        <rect x="1.5" y="2.5" width="13" height="11" rx="1.5" />
        <path d="M10 2.5v11" />
        {#if showPanel}<rect class="fill" x="11" y="4" width="2.5" height="8" rx="0.5" />{/if}
      </svg>
    </button>
  </div>

  {#if error}
    <div class="banner error">{error}</div>
  {/if}

  {#if protocol === "enttec"}
    {#each driverIssues as issue (issue.device)}
      <div class="banner warn"><strong>{issue.device} is plugged in but cannot be used.</strong> {issue.message}</div>
    {/each}
  {/if}

  <div class="body">
    <div class="main">
      {#if mode === "history"}
        <div class="history-bar">
          <div class="field">
            <span>Graphs</span>
            <div class="layout-toggle" role="radiogroup" aria-label="Graph layout">
              <button
                role="radio"
                aria-checked={!splitGraphs}
                class:on={!splitGraphs}
                onclick={() => (splitGraphs = false)}
                title="Every address on one shared graph"
              >
                <svg viewBox="0 0 16 16" aria-hidden="true">
                  <rect x="1.5" y="2.5" width="13" height="11" rx="1.5" />
                  <path d="M3.5 10.5 6 7l2.5 2 4-4.5" />
                  <path d="M3.5 6.5h3v3h3v-2h3" />
                </svg>
                All in one
              </button>
              <button
                role="radio"
                aria-checked={splitGraphs}
                class:on={splitGraphs}
                onclick={() => (splitGraphs = true)}
                title="A separate graph for each address, stacked"
              >
                <svg viewBox="0 0 16 16" aria-hidden="true">
                  <rect x="1.5" y="1.5" width="13" height="5.5" rx="1.2" />
                  <rect x="1.5" y="9" width="13" height="5.5" rx="1.2" />
                  <path d="M3.5 5.5 6 3.5l2.5 1.2 4-1.7" />
                  <path d="M3.5 12.5h3v-1.5h3v1h3" />
                </svg>
                One per address
              </button>
            </div>
          </div>
          <label class="field grow">
            <span>Addresses to plot <span class="hint">· type a list such as 1-4, 10{showGrid ? ", or click squares below" : ""}</span></span>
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
            <HistoryPlot bind:this={plot} addresses={watch} {span} {paused} split={splitGraphs} />
          {:else}
            <div class="empty">Select one or more addresses to plot their value over time.</div>
          {/if}
        </div>
        <div class="grid-toggle">
          <button onclick={() => ((showGrid = !showGrid), (hovered = null))} aria-expanded={showGrid}>
            <span class="arrow">{showGrid ? "▾" : "▸"}</span>
            {showGrid ? "Hide grid" : "Show grid"}
          </button>
        </div>
        {#if showGrid}
          <div class="mini-grid">
            <DmxGrid
              values={snap?.values ?? EMPTY}
              slotCount={snap?.slotCount || 512}
              dimmed={!snap?.active}
              highlighted={watched}
              highlightColors={watchColors}
              onpick={(address, drag) => !drag && toggleWatched(address)}
              onhover={(address) => (hovered = address)}
            />
          </div>
        {/if}
      {:else}
        <DmxGrid
          values={snap?.values ?? EMPTY}
          slotCount={snap?.slotCount || 512}
          dimmed={!snap?.active}
          highlighted={watched}
          highlightColors={watchColors}
          onhover={(address) => (hovered = address)}
        />
      {/if}
    </div>

    {#if showPanel}
      <aside>
        <div class="status" class:live={snap?.active}>
          {snap?.active ? "Receiving" : source ? "No signal" : "Not configured"}
        </div>

        <div class="rate">
          <strong>{fmt(stats?.rate.fps, 1)}</strong>
          <span use:tooltip={"Frame rate: DMX frames received per second, measured over roughly the last second. A full 512-slot DMX512 universe tops out at about 44 frames per second."}>frames / s</span>
        </div>

        <dl>
          <dt><span use:tooltip={"Frames per second averaged since the first frame received (or the last statistics reset). The big number above is the rate over roughly the last second."}>Average rate</span></dt>
          <dd>{fmt(stats?.rate.fpsAvg, 2, " Hz")}</dd>
          <dt><span use:tooltip={"Time between the last two frames received. At 44 Hz (the DMX512 maximum for a full universe) this is about 22.7 ms."}>Frame period</span></dt>
          <dd>{fmt(stats?.rate.periodMs, 2, " ms")}</dd>
          <dt><span use:tooltip={"Shortest and longest time seen between two consecutive frames since the first frame (or the last reset). A large maximum reveals dropouts or stalls."}>Period min / max</span></dt>
          <dd>{fmt(stats?.rate.periodMinMs, 1)} / {fmt(stats?.rate.periodMaxMs, 1, " ms")}</dd>
          <dt><span use:tooltip={"How much the frame period varies, as its standard deviation over roughly the last second. Low jitter means a steady, regular sender."}>Jitter (std. dev.)</span></dt>
          <dd>{fmt(stats?.rate.jitterMs, 2, " ms")}</dd>
          <dt><span use:tooltip={"Time elapsed since the most recent frame arrived. It keeps growing when the signal stops."}>Last frame</span></dt>
          <dd>{age(stats?.rate.lastFrameAgeMs ?? null)}</dd>
          <dt><span use:tooltip={"Number of DMX frames (start code 0x00) received since the source appeared or the last reset."}>Frames received</span></dt>
          <dd>{stats?.rate.frames ?? 0}</dd>
          <dt><span use:tooltip={"Number of channel values carried in each frame, from 1 to 512. Senders may transmit fewer than 512 slots to refresh faster."}>Slots per frame</span></dt>
          <dd>{stats?.active ? stats.slotCount : "–"}</dd>
          <dt><span use:tooltip={"First byte of a DMX frame, telling what the following data is. 0x00 is the null start code used for ordinary dimmer/channel levels."}>Start code</span></dt>
          <dd>{stats?.active ? "0x00" : "–"}</dd>
          <dt><span use:tooltip={"Packets received with a non-zero start code, such as RDM (0xCC), text (0x17) or system information (0xCF) packets. They are counted but not shown as levels."}>Other start codes</span></dt>
          <dd>{stats?.alternateStartCodes ?? 0}</dd>
          {#if protocol !== "enttec"}
            <dt><span use:tooltip={"Packets that arrived out of order or after lost packets, detected from the sequence number each sACN / Art-Net packet carries. Should stay at 0 on a healthy network."}>Sequence errors</span></dt>
            <dd class:bad={!!stats?.sequenceErrors}>{stats?.sequenceErrors ?? 0}</dd>
          {/if}
        </dl>

        <div class="stats-actions">
          <button onclick={() => invoke("input_reset_stats")}>Reset statistics</button>
          <button
            class="pause"
            class:on={statsPaused}
            onclick={toggleStatsPaused}
            title={statsPaused ? "Resume live statistics" : "Freeze the statistics shown"}
            aria-label={statsPaused ? "Resume statistics" : "Pause statistics"}
          >{statsPaused ? "▶" : "❚❚"}</button>
        </div>

        <dl class="details">
          {#each stats?.details ?? [] as d (d.label)}
            <dt>
              {#if DETAIL_HELP[d.label]}
                <span use:tooltip={DETAIL_HELP[d.label]}>{d.label}</span>
              {:else}
                {d.label}
              {/if}
            </dt>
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
    {/if}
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

  /* Graph layout switch: a pill with icons, so it reads as a view setting
     rather than as one of the action buttons beside it. */
  .layout-toggle {
    display: flex;
    height: 28px;
    padding: 2px;
    gap: 2px;
    border: 1px solid var(--border);
    border-radius: 999px;
    background: var(--bg);
  }

  .layout-toggle button {
    height: 22px;
    padding: 0 10px 0 8px;
    border: none;
    border-radius: 999px;
    background: none;
    color: var(--muted);
    font-size: 11.5px;
    white-space: nowrap;
    display: flex;
    align-items: center;
    gap: 5px;
  }

  .layout-toggle button:hover {
    color: var(--text);
  }

  .layout-toggle button.on {
    background: rgba(77, 163, 255, 0.18);
    color: var(--accent);
    font-weight: 600;
  }

  .layout-toggle svg {
    width: 14px;
    height: 14px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.3;
    stroke-linecap: round;
    stroke-linejoin: round;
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

  /* Thin row holding the collapse toggle of the address grid. */
  .grid-toggle {
    display: flex;
    margin: -4px 0;
  }

  .grid-toggle button {
    height: 27px;
    padding: 0 6px 0 2px;
    border: none;
    background: none;
    color: var(--muted);
    font-size: 11px;
    line-height: 1;
    display: flex;
    align-items: center;
    gap: 4px;
  }

  .grid-toggle button:hover {
    color: var(--text);
  }

  .grid-toggle .arrow {
    width: 10px;
    text-align: center;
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

  /* Icon-only toggle for the statistics panel, at the right end of the strip. */
  .panel-toggle {
    width: 28px;
    padding: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--muted);
  }

  .panel-toggle:hover,
  .panel-toggle.on {
    color: var(--text);
  }

  .panel-toggle svg {
    width: 16px;
    height: 16px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.3;
    stroke-linejoin: round;
  }

  .panel-toggle .fill {
    fill: currentColor;
    stroke: none;
    opacity: 0.45;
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

  .stats-actions {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }

  /* 75 % of a regular button. */
  .pause {
    height: 21px;
    min-width: 26px;
    padding: 2px 7px;
    font-size: 10px;
    line-height: 1;
  }

  /* Highlighted while paused, so frozen figures are not mistaken for live ones. */
  .pause.on {
    background: var(--accent);
    border-color: var(--accent);
    color: #06121f;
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
