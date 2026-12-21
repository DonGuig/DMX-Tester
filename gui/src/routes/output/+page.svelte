<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import Dial from "$lib/Dial.svelte";
  import DmxGrid from "$lib/DmxGrid.svelte";
  import NewWindowMenu from "$lib/NewWindowMenu.svelte";
  import SettingsPopover from "$lib/SettingsPopover.svelte";
  import { tooltip } from "$lib/tooltip";
  import Fader from "$lib/Fader.svelte";
  import { parseAddressList } from "$lib/addresses";
  import {
    ENTTEC_TIME_UNIT_US,
    WAVE_PERIOD_RANGE,
    artnetParts,
    inRange,
    isIpv4,
    type NetInterface,
    type OutputConfig,
    type OutputStatus,
    type EnttecInfo,
    type OutputTarget,
    type DriverIssue,
    type SerialDevice,
    type Waves,
  } from "$lib/ipc";

  // --- Destination and technical settings (top strip) ---
  let protocol = $state<"artNet" | "sacn" | "enttec" | "openDmx">("artNet");
  let nic = $state(""); // "" lets the system choose
  let sacnUniverse = $state(1);
  let sacnUnicast = $state("");
  let priority = $state(100);
  let sourceName = $state("DMX Tester");
  let artnetAddress = $state(0);
  let artnetUnicast = $state("");
  let serialPort = $state("");
  let dmxPort = $state(0);
  const DEFAULT_BREAK_US = 181;
  const DEFAULT_MAB_US = 21;
  let breakUs = $state(DEFAULT_BREAK_US);
  const OPEN_DMX_NOTE =
    " With an Open DMX USB the computer times the signal itself, so the actual time comes out longer than set, by up to about a millisecond.";
  const BREAK_HELP =
    "Break: the low period that starts every DMX frame and tells receivers a new frame begins. " +
    "DMX512 requires at least 92 µs; around 176 µs is common. " +
    `Lengthen it if some fixtures miss frames or flicker. Range 96–1355 µs. (Default ${DEFAULT_BREAK_US} µs)` +
    OPEN_DMX_NOTE;
  const MAB_HELP =
    "Mark after break (MAB): the high period between the break and the first byte of the frame. " +
    "DMX512 requires at least 12 µs. " +
    `Lengthen it if some receivers fail to lock onto the signal. Range 11–1355 µs. (Default ${DEFAULT_MAB_US} µs)` +
    OPEN_DMX_NOTE;
  let mabUs = $state(DEFAULT_MAB_US);
  let rateHz = $state(40);
  let slots = $state(512);
  let mode = $state<"grid" | "faders">("grid");

  let interfaces = $state<NetInterface[]>([]);
  let serialPorts = $state<SerialDevice[]>([]);
  let driverIssues = $state<DriverIssue[]>([]);
  // The DMX USB Pro (or compatible) on the selected port, once identified.
  let usbInfo = $state.raw<EnttecInfo | null>(null);

  // --- Values. This window is the source of truth; the backend mirrors it. ---
  let values = $state<number[]>(new Array(512).fill(0));
  let level = $state(255);
  // Latch: a click sets the value and it stays. Momentary: the value is held
  // only while the button is down. Sine: a click starts a sine wave, and it
  // runs until the square is clicked again.
  type ClickMode = "latch" | "momentary" | "sine";
  let clickMode = $state<ClickMode>("latch");
  let hovered = $state<number | null>(null);

  // --- Sine waves. The backend generates them, and the grid shows the
  // frames it actually sends. ---
  let sineLow = $state(0);
  let sineHigh = $state(255);
  let sinePeriod = $state(3); // seconds
  // Addresses running a wave, with when each started (performance.now() ms).
  let waves = $state.raw(new Map<number, number>());
  let waveSet = $derived(new Set(waves.keys()));
  // Last frame the output sent, fetched while waves run.
  let sentFrame = $state.raw<number[] | null>(null);

  // Values set here, with the waves as they last went out on top. While
  // stopped nothing goes out, and the waves' squares stay at 0.
  let shown = $derived.by(() => {
    if (waves.size === 0 || !sentFrame) return values;
    const out = values.slice();
    for (const address of waves.keys()) out[address - 1] = sentFrame[address - 1];
    return out;
  });

  // Fetches the sent frames once per screen refresh while waves run, one
  // request at a time.
  $effect(() => {
    if (!running || waves.size === 0) {
      sentFrame = null;
      return;
    }
    let live = true;
    let pending = false;
    let frame = requestAnimationFrame(function tick() {
      if (!pending) {
        pending = true;
        invoke<number[] | null>("output_frame")
          .then((f) => {
            if (live) sentFrame = f;
          })
          .catch(() => {})
          .finally(() => (pending = false));
      }
      frame = requestAnimationFrame(tick);
    });
    return () => {
      live = false;
      cancelAnimationFrame(frame);
    };
  });

  function wavesPayload(): Waves {
    const t = performance.now();
    return {
      low: sineLow,
      high: sineHigh,
      periodS: sinePeriod,
      channels: [...waves].map(([address, start]) => [address, (t - start) / 1000]),
    };
  }

  // Keeps the backend's waves in step with the ones here.
  $effect(() => {
    const payload = wavesPayload();
    if (untrack(() => running)) invoke("output_waves", { waves: payload }).catch(() => {});
  });

  /** Number typed in a field, or null when it is not within min..max. */
  function typed(e: Event, min: number, max: number, integer = true): number | null {
    const n = Number((e.currentTarget as HTMLInputElement).value);
    const v = integer ? Math.round(n) : n;
    return Number.isFinite(v) && v >= min && v <= max ? v : null;
  }

  // The range settings show while the pointer is on the Sine button or on
  // them, or while one of them has the focus.
  let sineOpen = $state(false);
  let sineWrap = $state<HTMLDivElement>();
  let sinePointer = false;
  let sineTimer: ReturnType<typeof setTimeout> | undefined;

  function sineEnter() {
    sinePointer = true;
    clearTimeout(sineTimer);
    sineTimer = setTimeout(() => (sineOpen = true), 150);
  }

  function sineLeave() {
    sinePointer = false;
    clearTimeout(sineTimer);
    sineTimer = setTimeout(() => {
      if (!sineWrap?.contains(document.activeElement)) sineOpen = false;
    }, 300);
  }

  function sineFocusOut(e: FocusEvent) {
    if (!sinePointer && !sineWrap?.contains(e.relatedTarget as Node | null)) sineOpen = false;
  }

  interface FaderDef {
    id: number;
    label: string;
    /** Address list as typed. */
    addresses: string;
    /** Addresses the fader drives: the last valid list that was typed. */
    patched: number[];
    value: number;
  }
  let faders = $state<FaderDef[]>([{ id: 1, label: "Fader 1", addresses: "1", patched: [1], value: 0 }]);
  let nextFaderId = 2;

  // --- Sending state ---
  let running = $state(false);
  let error = $state<string | null>(null);
  let status = $state.raw<OutputStatus | null>(null);
  // Set briefly when a value is changed while stopped, to light up the banner.
  let nudged = $state(false);
  let nudgeTimer: ReturnType<typeof setTimeout> | undefined;

  function nudge() {
    nudged = false;
    clearTimeout(nudgeTimer);
    // Next frame, so that the animation restarts on repeated attempts.
    requestAnimationFrame(() => {
      nudged = true;
      nudgeTimer = setTimeout(() => (nudged = false), 900);
    });
  }

  let isUsb = $derived(protocol === "enttec" || protocol === "openDmx");
  let maxRate = $derived(isUsb ? 40 : 100);
  let unicast = $derived(protocol === "sacn" ? sacnUnicast.trim() : artnetUnicast.trim());
  let unicastValid = $derived(unicast === "" || isIpv4(unicast));

  /** What is wrong with the settings, or null when they can be used. */
  let problem = $derived.by<string | null>(() => {
    if (!(rateHz >= 1 && rateHz <= maxRate)) return `The frame rate must be between 1 and ${maxRate} Hz.`;
    if (!inRange(slots, 1, 512)) return "The number of slots must be between 1 and 512.";
    if (protocol === "sacn") {
      if (!inRange(sacnUniverse, 1, 63999)) return "sACN universes go from 1 to 63999.";
      if (!inRange(priority, 0, 200)) return "sACN priority goes from 0 to 200.";
    } else if (protocol === "artNet") {
      if (!inRange(artnetAddress, 0, 32767)) return "Art-Net universes (Port-Addresses) go from 0 to 32767.";
    } else {
      if (!serialPort) return "Select the USB port of the interface.";
      if (!(breakUs >= 96 && breakUs <= 1355)) return "The break must be between 96 and 1355 µs.";
      if (!(mabUs >= 11 && mabUs <= 1355)) return "The mark after break must be between 11 and 1355 µs.";
    }
    if (!isUsb && !unicastValid) return "The destination is not a valid IPv4 address.";
    return null;
  });

  let config = $derived.by<OutputConfig | null>(() => {
    if (problem) return null;
    let target: OutputTarget;
    if (protocol === "sacn") {
      target = {
        type: "sacn",
        universe: sacnUniverse,
        nic: nic || null,
        destination: unicast || null,
        priority,
        sourceName,
        preview: false,
      };
    } else if (protocol === "artNet") {
      target = { type: "artNet", portAddress: artnetAddress, nic: nic || null, destination: unicast || null };
    } else if (protocol === "openDmx") {
      target = { type: "openDmx", port: serialPort, breakUs: Math.round(breakUs), mabUs: Math.round(mabUs) };
    } else {
      target = {
        type: "enttec",
        port: serialPort,
        dmxPort,
        breakTime: Math.round(breakUs / ENTTEC_TIME_UNIT_US),
        mabTime: Math.round(mabUs / ENTTEC_TIME_UNIT_US),
      };
    }
    return { target, rateHz, slots };
  });
  let configKey = $derived(JSON.stringify(config));

  // Backend calls are queued so that start, stop and changes never overlap.
  let queue: Promise<void> = Promise.resolve();

  function apply(next: OutputConfig | null) {
    queue = queue.then(async () => {
      try {
        if (next) {
          await invoke("output_open", { config: next, values: $state.snapshot(values), waves: wavesPayload() });
          error = null;
        } else {
          await invoke("output_close");
          status = null;
        }
      } catch (e) {
        error = String(e);
        running = false;
        status = null;
      }
    });
  }

  function start() {
    if (!config) {
      error = problem;
      return;
    }
    running = true;
    apply(config);
  }

  function stop() {
    running = false;
    apply(null);
  }

  // While sending, setting changes are applied live.
  let appliedKey = "";
  $effect(() => {
    const key = configKey;
    if (!running) {
      appliedKey = "";
      return;
    }
    if (key === "null" || key === appliedKey) {
      if (appliedKey === "") appliedKey = key;
      return;
    }
    const first = appliedKey === "";
    appliedKey = key;
    if (first) return; // start() has just sent this one
    const timer = setTimeout(() => apply(JSON.parse(key)), 250);
    return () => clearTimeout(timer);
  });

  function send(updates: [number, number][]) {
    for (const [address, value] of updates) values[address - 1] = value;
    if (running) invoke("output_set", { updates }).catch(() => {});
    else nudge();
  }

  // Value a latch drag paints with, decided by the square where it started.
  let paintValue = 0;
  // Whether a sine drag starts waves or stops them, decided the same way.
  let paintWave = true;
  // Addresses held on by a momentary press.
  const held = new Set<number>();

  /** Starts a wave on `address`, which goes back to 0 when it stops. */
  function startWave(address: number) {
    if (waves.has(address)) return;
    waves = new Map(waves).set(address, performance.now());
    send([[address, 0]]);
  }

  /** Stops the wave on `address`, if any; returns whether there was one. */
  function stopWave(address: number): boolean {
    if (!waves.has(address)) return false;
    const next = new Map(waves);
    next.delete(address);
    waves = next;
    return true;
  }

  function stopAllWaves() {
    if (waves.size) waves = new Map();
  }

  function pick(address: number, drag: boolean) {
    if (clickMode === "momentary") {
      held.add(address);
      send([[address, level]]);
      return;
    }
    if (clickMode === "sine") {
      // Clicking a square that runs a wave stops it.
      if (!drag) paintWave = !waves.has(address);
      if (paintWave) startWave(address);
      else if (stopWave(address)) send([[address, 0]]);
      return;
    }
    // A latch click on a wave replaces it with the value.
    const waving = stopWave(address);
    if (!drag) {
      // Clicking a square that already holds this value turns it off.
      paintValue = !waving && level > 0 && values[address - 1] === level ? 0 : level;
    }
    send([[address, paintValue]]);
  }

  function release() {
    if (held.size === 0) return;
    const updates = [...held].map((a) => [a, 0] as [number, number]);
    held.clear();
    send(updates);
  }

  /** Sets every address and fader to 0, as part of a mode change. */
  function zeroAll() {
    stopAllWaves();
    for (const f of faders) f.value = 0;
    if (!values.some((v) => v > 0)) return;
    const updates = Array.from({ length: 512 }, (_, i) => [i + 1, 0] as [number, number]);
    values.fill(0);
    // No "not sending" flash here: this is a mode change, not a value edit.
    if (running) invoke("output_set", { updates }).catch(() => {});
  }

  function setClickMode(next: ClickMode) {
    if (next === clickMode) return;
    clickMode = next;
    // Latched values would stay on under momentary presses: start from zero.
    if (next === "momentary") zeroAll();
  }

  /** Switches between Grid and Faders, starting the new view from zero. */
  function setMode(next: "grid" | "faders") {
    if (next === mode) return;
    mode = next;
    zeroAll();
  }

  // Addresses "Set range" sets, in either order.
  let rangeStart = $state(1);
  let rangeEnd = $state(512);

  /** Sets addresses `from` to `to` (either order), stopping their waves. */
  function setRange(from: number, to: number, value: number) {
    const [first, last] = from <= to ? [from, to] : [to, from];
    const inRange = [...waves.keys()].filter((a) => a >= first && a <= last);
    if (inRange.length) {
      const next = new Map(waves);
      for (const a of inRange) next.delete(a);
      waves = next;
    }
    send(Array.from({ length: last - first + 1 }, (_, i) => [first + i, value] as [number, number]));
  }

  function setAll(value: number) {
    stopAllWaves();
    send(Array.from({ length: 512 }, (_, i) => [i + 1, value] as [number, number]));
    for (const f of faders) f.value = value;
  }

  function faderAddresses(f: FaderDef): number[] | null {
    return parseAddressList(f.addresses);
  }

  function moveFader(f: FaderDef, value: number) {
    f.value = value;
    send(f.patched.map((a) => [a, value] as [number, number]));
  }

  /**
   * Gives addresses that a fader stopped driving the value of the faders
   * still driving them (the highest one, as lighting consoles do), or 0 when
   * no fader drives them any more.
   */
  function releaseAddresses(dropped: number[]) {
    const updates: [number, number][] = [];
    for (const a of dropped) {
      const drivers = faders.filter((f) => f.patched.includes(a));
      const value = drivers.length ? Math.max(...drivers.map((f) => f.value)) : 0;
      if (values[a - 1] !== value) updates.push([a, value]);
    }
    if (updates.length) send(updates);
  }

  /** Applies a fader's address list once typing is done. */
  function commitAddresses(f: FaderDef) {
    const before = f.patched;
    const parsed = faderAddresses(f);
    // An invalid list keeps the previous one rather than unpatching everything.
    if (parsed) f.patched = parsed;
    releaseAddresses(before.filter((a) => !f.patched.includes(a)));
    moveFader(f, f.value);
  }

  function removeFader(f: FaderDef) {
    faders = faders.filter((x) => x.id !== f.id);
    releaseAddresses(f.patched);
  }

  function addFader() {
    // Start after the highest address already patched.
    let last = 0;
    for (const f of faders) for (const a of f.patched) last = Math.max(last, a);
    const id = nextFaderId++;
    const address = Math.min(512, last + 1);
    faders.push({ id, label: `Fader ${id}`, addresses: String(address), patched: [address], value: 0 });
  }

  // Identifies the interface, to offer its DMX ports when it has several.
  $effect(() => {
    const port = protocol === "enttec" ? serialPort : "";
    usbInfo = null;
    if (!port) return;
    let current = true;
    invoke<EnttecInfo>("usb_device_info", { port })
      .then((info) => {
        if (!current) return;
        usbInfo = info;
        if (dmxPort >= info.dmxPorts) dmxPort = 0;
      })
      .catch(() => {}); // Start sending reports the problem
    return () => (current = false);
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
    const timer = setInterval(async () => {
      if (!running) return;
      status = await invoke<OutputStatus | null>("output_status");
    }, 400);
    return () => clearInterval(timer);
  });

  let shownError = $derived(error ?? (running ? (status?.error ?? null) : null));
</script>

<svelte:window
  onpointerup={release}
  onpointercancel={release}
  onblur={release}
  onkeydown={(e) => {
    if (e.key === "Escape") sineOpen = false;
  }}
/>

<div class="window">
  <div class="strip">
    <NewWindowMenu />

    <label class="field">
      <span>Output</span>
      <select bind:value={protocol}>
        <option value="artNet">Art-Net</option>
        <option value="sacn">sACN (E1.31)</option>
        <option value="enttec">DMX USB Pro & compatible</option>
        <option value="openDmx">Open DMX USB (untested)</option>
      </select>
    </label>

    {#if protocol === "sacn"}
      <label class="field">
        <span>Universe</span>
        <input type="number" min="1" max="63999" bind:value={sacnUniverse} style="width: 78px" />
      </label>
      <label class="field">
        <span>Destination</span>
        <input type="text" placeholder="Multicast" bind:value={sacnUnicast} class:invalid={!unicastValid} style="width: 120px" />
      </label>
      <label class="field">
        <span>Priority</span>
        <input type="number" min="0" max="200" bind:value={priority} style="width: 62px" />
      </label>
      <label class="field">
        <span>Source name</span>
        <input type="text" maxlength="63" bind:value={sourceName} style="width: 120px" />
      </label>
    {:else if protocol === "artNet"}
      <label class="field">
        <span>Universe <span class="hint">· {artnetParts(artnetAddress)}</span></span>
        <input type="number" min="0" max="32767" bind:value={artnetAddress} style="width: 78px" />
      </label>
      <label class="field">
        <span>Destination</span>
        <input type="text" placeholder="Broadcast" bind:value={artnetUnicast} class:invalid={!unicastValid} style="width: 120px" />
      </label>
    {:else}
      <label class="field">
        <span>USB port</span>
        <div class="row">
          <select bind:value={serialPort} style="max-width: 230px">
            <option value="">{serialPorts.length ? "Select a port…" : "No USB interface found"}</option>
            {#each serialPorts as p (p.port)}
              <option value={p.port}>{p.label} — {p.port}</option>
            {/each}
          </select>
          <button onclick={refreshDevices} title="Refresh the list">↻</button>
        </div>
      </label>
      {#if protocol === "enttec" && usbInfo && usbInfo.dmxPorts > 1}
        <label class="field">
          <span>DMX port</span>
          <select bind:value={dmxPort}>
            {#each Array.from({ length: usbInfo.dmxPorts }, (_, i) => i) as i (i)}
              <option value={i}>{String.fromCharCode(65 + i)}</option>
            {/each}
          </select>
        </label>
      {/if}
      <div class="field">
        <span>Timing</span>
        <SettingsPopover label="Break and mark-after-break settings">
          <label class="field">
            <span class="explained" use:tooltip={BREAK_HELP}>Break (µs)</span>
            <input type="number" min="96" max="1355" bind:value={breakUs} style="width: 80px" />
          </label>
          <label class="field">
            <span class="explained" use:tooltip={MAB_HELP}>MAB (µs)</span>
            <input type="number" min="11" max="1355" bind:value={mabUs} style="width: 80px" />
          </label>
        </SettingsPopover>
      </div>
    {/if}

    {#if !isUsb}
      <label class="field">
        <span>Network interface</span>
        <div class="row">
          <select bind:value={nic} style="max-width: 170px">
            <option value="">Automatic</option>
            {#each interfaces as i (i.ip)}
              <option value={i.ip}>{i.name} — {i.ip}</option>
            {/each}
          </select>
          <button onclick={refreshDevices} title="Refresh the list">↻</button>
        </div>
      </label>
    {/if}

    <label class="field">
      <span>Rate (Hz)</span>
      <input type="number" min="1" max={maxRate} bind:value={rateHz} style="width: 62px" />
    </label>
    <label class="field">
      <span>Slots</span>
      <input type="number" min="1" max="512" bind:value={slots} style="width: 62px" />
    </label>

    <div class="spacer"></div>

    <div class="field">
      <span>Mode</span>
      <div class="segmented">
        <button class:on={mode === "grid"} onclick={() => setMode("grid")}>Grid</button>
        <button class:on={mode === "faders"} onclick={() => setMode("faders")}>Faders</button>
      </div>
    </div>

    <button class="power" class:running onclick={() => (running ? stop() : start())}>
      {#if running}
        <svg viewBox="0 0 16 16" aria-hidden="true"><rect x="3" y="3" width="10" height="10" rx="1.5" /></svg>
        Stop
      {:else}
        <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4 2.5v11l9.5-5.5z" /></svg>
        Start sending
      {/if}
    </button>
  </div>

  {#if shownError}
    <div class="banner error">{shownError}</div>
  {:else if !running}
    <div class="banner idle" class:nudged>
      <strong>Not sending.</strong> Values you set here are kept, and go out when you press Start sending.
    </div>
  {:else if running && problem}
    <div class="banner warn">{problem} The previous settings stay in use.</div>
  {:else if running && status?.conflict}
    <div class="banner warn">
      Another output window is sending to the same destination. Receivers will see two competing sources.
    </div>
  {/if}

  {#if isUsb}
    {#each driverIssues as issue (issue.device)}
      <div class="banner warn"><strong>{issue.device} is plugged in but cannot be used.</strong> {issue.message}</div>
    {/each}
  {/if}

  <div class="body">
    {#if mode === "grid"}
      <aside>
        <Dial bind:value={level} />
        <label class="field">
          <span>Value to send (0–255)</span>
          <input
            type="number"
            min="0"
            max="255"
            value={level}
            oninput={(e) => {
              const n = Math.round(Number(e.currentTarget.value));
              if (n >= 0 && n <= 255) level = n;
            }}
          />
        </label>
        <div class="row presets">
          <button onclick={() => (level = 0)}>0</button>
          <button onclick={() => (level = 128)}>50 %</button>
          <button onclick={() => (level = 255)}>Full</button>
        </div>
        <div class="field">
          <span>Click mode</span>
          <div class="segmented click-mode">
            <button class:on={clickMode === "latch"} onclick={() => setClickMode("latch")}>Latch</button>
            <button class:on={clickMode === "momentary"} onclick={() => setClickMode("momentary")}>Momentary</button>
            <!-- The pointer handlers only show the settings; keyboard users get them on focus. -->
            <!-- svelte-ignore a11y_no_static_element_interactions -->
            <div
              class="sine"
              bind:this={sineWrap}
              onpointerenter={sineEnter}
              onpointerleave={sineLeave}
              onfocusin={() => (sineOpen = true)}
              onfocusout={sineFocusOut}
            >
              <button class:on={clickMode === "sine"} onclick={() => setClickMode("sine")} aria-expanded={sineOpen}
                >Sine</button
              >
              {#if sineOpen}
                <div class="sine-panel">
                  <div class="sine-box">
                    <strong>Sine wave</strong>
                    <div class="row">
                      <label class="field">
                        <span>Low</span>
                        <input
                          type="number"
                          min="0"
                          max="255"
                          value={sineLow}
                          oninput={(e) => {
                            const v = typed(e, 0, 255);
                            if (v !== null) sineLow = v;
                          }}
                        />
                      </label>
                      <label class="field">
                        <span>High</span>
                        <input
                          type="number"
                          min="0"
                          max="255"
                          value={sineHigh}
                          oninput={(e) => {
                            const v = typed(e, 0, 255);
                            if (v !== null) sineHigh = v;
                          }}
                        />
                      </label>
                      <label class="field">
                        <span>Period (s)</span>
                        <input
                          type="number"
                          min={WAVE_PERIOD_RANGE[0]}
                          max={WAVE_PERIOD_RANGE[1]}
                          step="0.1"
                          value={sinePeriod}
                          oninput={(e) => {
                            const v = typed(e, WAVE_PERIOD_RANGE[0], WAVE_PERIOD_RANGE[1], false);
                            if (v !== null) sinePeriod = v;
                          }}
                        />
                      </label>
                    </div>
                    <span class="hint">Each wave starts at Low. Changes apply to the waves already running.</span>
                  </div>
                </div>
              {/if}
            </div>
          </div>
        </div>
        <p>
          {#if clickMode === "latch"}
            Click a square, or drag across several, to send this value. Clicking a square that already has this
            value sets it back to 0.
          {:else if clickMode === "sine"}
            Click a square, or drag across several, to start a sine wave between {sineLow} and {sineHigh} every
            {sinePeriod} s. Click it again to stop it and set it back to 0. Point at Sine to change the wave.
          {:else}
            Squares get this value while the mouse button is held down, and go back to 0 when it is released.
            Switching to Momentary sets every address to 0.
          {/if}
        </p>
        <div class="field">
          <span>Range</span>
          <button onclick={() => setRange(rangeStart, rangeEnd, level)}>Set range to {level}</button>
          <div class="row range">
            <label class="field">
              <span>From</span>
              <input
                type="number"
                min="1"
                max="512"
                value={rangeStart}
                oninput={(e) => {
                  const v = typed(e, 1, 512);
                  if (v !== null) rangeStart = v;
                }}
              />
            </label>
            <label class="field">
              <span>To</span>
              <input
                type="number"
                min="1"
                max="512"
                value={rangeEnd}
                oninput={(e) => {
                  const v = typed(e, 1, 512);
                  if (v !== null) rangeEnd = v;
                }}
              />
            </label>
          </div>
        </div>
        <button class="clear" onclick={() => setAll(0)}>Clear all</button>
      </aside>
      <div class="main">
        <DmxGrid
          values={shown}
          highlighted={waveSet}
          slotCount={inRange(slots, 1, 512) ? slots : 512}
          onpick={pick}
          onrelease={release}
          onhover={(address) => (hovered = address)}
        />
      </div>
    {:else}
      <div class="main bank">
        {#each faders as f (f.id)}
          {@const addresses = faderAddresses(f)}
          <div class="fader">
            <button
              class="remove"
              onclick={() => removeFader(f)}
              aria-label="Remove this fader"
              use:tooltip={"Remove this fader"}>×</button
            >
            <input class="name" type="text" bind:value={f.label} aria-label="Fader name" />
            <strong>{f.value}</strong>
            <Fader label={f.label} bind:value={() => f.value, (v) => moveFader(f, v)} />
            <!-- The hidden copy of the text sizes the card to fit the whole list. -->
            <div class="addresses" data-text={f.addresses || "1-4, 10"}>
              <input
                type="text"
                placeholder="1-4, 10"
                aria-label="Addresses"
                use:tooltip={"Addresses this fader controls: one, a range or a list, such as 1-4, 10"}
                bind:value={f.addresses}
                class:invalid={!addresses}
                onchange={() => commitAddresses(f)}
              />
            </div>
          </div>
        {/each}
        <button class="add" onclick={addFader}>+ Add fader</button>
      </div>
    {/if}
  </div>

  <footer>
    <span class="dot" class:live={running && !shownError}></span>
    {#if !running}
      Stopped — nothing is being sent.
    {:else if protocol === "enttec"}
      Sending on {status?.destination ?? serialPort}
      {#if status?.device}
        · {status.device.model}{status.device.untested ? " (untested)" : ""}
        · interface repeats frames at {status.device.rate} Hz · firmware {status.device.firmware} · serial {status.device.serial}
      {/if}
    {:else if protocol === "openDmx"}
      Sending on {status?.destination ?? serialPort} · Open DMX USB (untested) · measured
      {status ? status.rate.fps.toFixed(1) : "–"} Hz · {status?.rate.frames ?? 0} frames
    {:else}
      Sending to {status?.destination ?? "…"} · measured {status ? status.rate.fps.toFixed(1) : "–"} Hz ·
      {status?.rate.frames ?? 0} frames
    {/if}
    <span class="spacer"></span>
    {#if mode === "grid" && hovered !== null}
      Address <strong>{hovered}</strong> = <strong>{shown[hovered - 1]}</strong>
      {#if waves.has(hovered)}(sine){/if}
    {/if}
  </footer>
</div>

<style>
  aside {
    width: 200px;
    flex: none;
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: 10px;
    padding: 12px;
    background: var(--panel);
    border-right: 1px solid var(--border);
  }

  aside :global(svg) {
    align-self: center;
  }

  aside input,
  aside button {
    height: 24px;
    font-size: 12px;
    padding: 2px 6px;
  }

  aside p {
    margin: 0;
    color: var(--muted);
    font-size: 12px;
  }

  .click-mode button {
    flex: 1;
  }

  /* The Sine button sits in a wrapper that also holds its settings. */
  .click-mode .sine {
    position: relative;
    display: flex;
    flex: 1;
  }

  .click-mode .sine > button {
    margin-left: -1px;
    border-radius: 0 5px 5px 0;
  }

  /* Starts right under the button, so the pointer can move onto it, and
     spreads over the grid: the side panel is too narrow for it. */
  .sine-panel {
    position: absolute;
    top: 100%;
    left: 0;
    z-index: 10;
    padding-top: 4px;
  }

  .sine-box {
    display: flex;
    flex-direction: column;
    gap: 8px;
    width: 220px;
    padding: 10px 12px;
    font-size: 12px;
    background: var(--panel-2);
    border: 1px solid var(--border);
    border-radius: 6px;
    box-shadow: 0 6px 18px rgba(0, 0, 0, 0.45);
  }

  .sine-box .row {
    gap: 8px;
  }

  .sine-box input {
    width: 56px;
  }

  .sine-box .hint {
    color: var(--muted);
  }

  /* Names that show an explanation on hover. */
  .explained {
    cursor: help;
    text-decoration: underline dotted;
    text-underline-offset: 2px;
  }

  .presets button {
    flex: 1;
  }

  .range {
    gap: 8px;
  }

  .range .field {
    flex: 1;
    min-width: 0;
  }

  .range input {
    width: 100%;
  }

  .clear {
    margin-top: 5px;
  }

  /* Written as typed, so they don't read as section headers. */
  .range .field > span {
    text-transform: none;
    letter-spacing: 0;
  }

  .main {
    flex: 1;
    display: flex;
    min-width: 0;
    padding: 10px;
  }

  /* Compact fader cards laid out in a grid that wraps, scrolling down when
     there are more than fit. */
  .bank {
    display: flex;
    flex-wrap: wrap;
    align-content: flex-start;
    gap: 8px;
    overflow-y: auto;
  }

  .fader,
  .add {
    width: min-content;
    min-width: 58px;
    height: 224px;
  }

  .fader {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
    min-height: 0;
    padding: 4px;
    background: var(--panel);
    border: 1px solid var(--border);
    border-radius: 6px;
  }

  .fader input {
    width: 100%;
    height: 22px;
    font-size: 11px;
    padding: 2px;
  }

  /* The input and a hidden copy of its text share one grid cell, so the cell
     (and the card) is as wide as the text. */
  .addresses {
    display: grid;
    width: 100%;
  }

  .addresses input,
  .addresses::after {
    grid-area: 1 / 1;
  }

  .addresses::after {
    content: attr(data-text);
    visibility: hidden;
    white-space: pre;
    height: 0;
    font-size: 11px;
    padding: 0 3px; /* the input's padding and border */
  }

  .fader .name {
    text-align: center;
    background: transparent;
    border-color: transparent;
    font-weight: 600;
  }

  .fader .name:hover,
  .fader .name:focus {
    border-color: var(--border);
    background: var(--panel-2);
  }

  .remove {
    flex: none;
    width: 18px;
    height: 18px;
    padding: 0;
    line-height: 1;
    font-size: 14px;
    color: var(--muted);
    background: transparent;
    border-color: transparent;
  }

  .remove:hover {
    color: var(--danger);
    border-color: var(--danger);
  }

  .fader strong {
    font-size: 13px;
    font-variant-numeric: tabular-nums;
  }

  .bank .fader :global(.track) {
    width: 40px;
    min-height: 40px;
    margin: 6px 0;
  }

  .add {
    border-style: dashed;
    color: var(--muted);
    background: transparent;
    white-space: normal;
  }

  .add:hover {
    color: var(--text);
    border-color: var(--accent);
  }

  /* The one control that makes anything happen: solid and glowing while the
     window is not sending. */
  .power {
    flex: none;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    height: 24px;
    min-width: 120px;
    font-weight: 700;
    background: var(--ok);
    border-color: #7dffbd;
    color: #04170d;
    box-shadow: 0 0 14px rgba(71, 209, 140, 0.7);
    animation: glow 1.6s ease-in-out infinite;
  }

  .power:hover {
    border-color: #ffffff;
    background: #5fe6a2;
  }

  .power svg {
    width: 12px;
    height: 12px;
    fill: currentColor;
  }

  .power.running {
    background: #3a1a1e;
    border-color: var(--danger);
    color: #ffb3b3;
    box-shadow: none;
    animation: none;
  }

  .power.running:hover {
    background: #4a2026;
  }

  .banner.idle {
    background: #16281f;
    color: #b9ecd2;
  }

  .banner.idle.nudged {
    background: var(--ok);
    color: #04170d;
  }

  @keyframes glow {
    0%,
    100% {
      box-shadow: 0 0 6px rgba(71, 209, 140, 0.45);
    }
    50% {
      box-shadow: 0 0 22px 4px rgba(71, 209, 140, 0.95);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .power {
      animation: none;
    }
  }

  footer {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 6px 12px;
    font-size: 12px;
    color: var(--muted);
    background: var(--panel);
    border-top: 1px solid var(--border);
    font-variant-numeric: tabular-nums;
  }

  footer strong {
    color: var(--text);
  }

  .dot {
    width: 9px;
    height: 9px;
    border-radius: 50%;
    background: var(--border);
  }

  .dot.live {
    background: var(--ok);
    box-shadow: 0 0 6px var(--ok);
  }
</style>
