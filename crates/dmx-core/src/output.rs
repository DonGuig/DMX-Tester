//! Output sessions: one per output window, each with its own buffer, its own
//! destination and its own clock.

use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::enttec::{EnttecInfo, OutputClaim, RATE_RANGE};
use crate::hub::{Hub, OutputRegistration};
use crate::opendmx::OpenDmxPort;
use crate::stats::{FrameStats, RateSnapshot};
use crate::{artnet, net, sacn, timing, Error, Result, UNIVERSE_SIZE};

/// Frame rate limits for network outputs. DMX512 itself tops out at about
/// 44 Hz for a full universe; going above is only useful to stress a receiver.
pub const NET_RATE_RANGE: (f32, f32) = (1.0, 100.0);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum OutputTarget {
    #[serde(rename_all = "camelCase")]
    Sacn {
        universe: u16,
        nic: Option<Ipv4Addr>,
        /// `None` sends to the universe's multicast group.
        destination: Option<Ipv4Addr>,
        priority: u8,
        source_name: String,
        preview: bool,
    },
    #[serde(rename_all = "camelCase")]
    ArtNet {
        port_address: u16,
        nic: Option<Ipv4Addr>,
        /// `None` broadcasts.
        destination: Option<Ipv4Addr>,
    },
    #[serde(rename_all = "camelCase")]
    Enttec {
        port: String,
        dmx_port: u8,
        /// In units of 10.67 µs.
        break_time: u8,
        /// In units of 10.67 µs.
        mab_time: u8,
    },
    /// Enttec Open DMX USB and other FTDI interfaces without a processor.
    #[serde(rename_all = "camelCase")]
    OpenDmx {
        port: String,
        break_us: u16,
        mab_us: u16,
    },
}

impl OutputTarget {
    /// Identifies what the output feeds, to detect two outputs on one universe.
    fn key(&self) -> String {
        match self {
            OutputTarget::Sacn { universe, .. } => format!("sacn:{universe}"),
            OutputTarget::ArtNet { port_address, .. } => format!("artnet:{port_address}"),
            OutputTarget::Enttec { port, dmx_port, .. } => format!("enttec:{port}:{dmx_port}"),
            OutputTarget::OpenDmx { port, .. } => format!("opendmx:{port}"),
        }
    }

    /// True when switching from `self` to `other` needs no new socket or device.
    fn same_route(&self, other: &OutputTarget) -> bool {
        match (self, other) {
            (
                OutputTarget::Sacn {
                    universe: u1,
                    nic: n1,
                    destination: d1,
                    ..
                },
                OutputTarget::Sacn {
                    universe: u2,
                    nic: n2,
                    destination: d2,
                    ..
                },
            ) => u1 == u2 && n1 == n2 && d1 == d2,
            (a @ OutputTarget::ArtNet { .. }, b @ OutputTarget::ArtNet { .. }) => a == b,
            (
                OutputTarget::Enttec {
                    port: p1,
                    dmx_port: d1,
                    ..
                },
                OutputTarget::Enttec {
                    port: p2,
                    dmx_port: d2,
                    ..
                },
            ) => p1 == p2 && d1 == d2,
            (OutputTarget::OpenDmx { port: p1, .. }, OutputTarget::OpenDmx { port: p2, .. }) => {
                p1 == p2
            }
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputConfig {
    pub target: OutputTarget,
    pub rate_hz: f32,
    /// Number of slots sent, 1..=512.
    pub slots: u16,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputStatus {
    pub rate: RateSnapshot,
    pub destination: String,
    pub error: Option<String>,
    /// Another output window sends to the same universe or port.
    pub conflict: bool,
    pub device: Option<EnttecInfo>,
}

/// Sine waves the output generates itself on some addresses, so that they
/// keep a steady pace whatever the window that started them is doing.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Waves {
    /// Value at the start of each cycle.
    pub low: u8,
    /// Value half a cycle later.
    pub high: u8,
    /// Length of one cycle, in seconds.
    pub period_s: f32,
    /// (1-based address, seconds since its wave started) pairs.
    pub channels: Vec<(u16, f64)>,
}

/// Shortest and longest sine period, in seconds.
pub const WAVE_PERIOD_RANGE: (f32, f32) = (0.1, 3600.0);

/// Value of a sine wave `elapsed` seconds after it started: `low` at the
/// start of each cycle, `high` half a cycle later.
pub fn sine_value(low: u8, high: u8, period_s: f32, elapsed: f64) -> u8 {
    let period = if period_s.is_finite() {
        period_s.clamp(WAVE_PERIOD_RANGE.0, WAVE_PERIOD_RANGE.1)
    } else {
        1.0
    } as f64;
    let phase = (elapsed / period).rem_euclid(1.0);
    let t = (1.0 - (std::f64::consts::TAU * phase).cos()) / 2.0;
    let value = low as f64 + (high as f64 - low as f64) * t;
    value.round().clamp(0.0, 255.0) as u8
}

/// `Waves` with start times on this computer's clock.
#[derive(Default)]
struct WaveState {
    low: u8,
    high: u8,
    period_s: f32,
    /// (0-based slot, start) pairs.
    starts: Vec<(usize, Instant)>,
}

impl WaveState {
    fn new(waves: &Waves) -> Self {
        let now = Instant::now();
        let starts = waves
            .channels
            .iter()
            .filter(|(address, _)| (1..=UNIVERSE_SIZE as u16).contains(address))
            .map(|&(address, age)| {
                let age = Duration::try_from_secs_f64(age.max(0.0)).unwrap_or_default();
                (address as usize - 1, now.checked_sub(age).unwrap_or(now))
            })
            .collect();
        WaveState {
            low: waves.low,
            high: waves.high,
            period_s: waves.period_s,
            starts,
        }
    }

    /// Writes the current value of every wave into `buffer`.
    fn apply(&self, buffer: &mut [u8; UNIVERSE_SIZE], now: Instant) {
        for &(slot, start) in &self.starts {
            let elapsed = now.saturating_duration_since(start).as_secs_f64();
            buffer[slot] = sine_value(self.low, self.high, self.period_s, elapsed);
        }
    }
}

struct Shared {
    running: AtomicBool,
    /// Values set by the window. Waves are added on top when a frame is made.
    buffer: Mutex<[u8; UNIVERSE_SIZE]>,
    waves: Mutex<WaveState>,
    /// The last frame handed to the destination, waves included.
    frame: Mutex<[u8; UNIVERSE_SIZE]>,
    config: Mutex<OutputConfig>,
    stats: Mutex<FrameStats>,
    error: Mutex<Option<String>>,
    device: Mutex<Option<EnttecInfo>>,
}

enum Tx {
    Sacn {
        socket: UdpSocket,
        destination: SocketAddr,
        cid: [u8; 16],
        sequence: u8,
    },
    ArtNet {
        socket: Arc<UdpSocket>,
        destination: SocketAddr,
        sequence: u8,
    },
    Enttec {
        claim: OutputClaim,
        applied: Option<(u8, u8, u8)>,
        last: Vec<u8>,
        last_push: Option<Instant>,
    },
    OpenDmx {
        port: OpenDmxPort,
    },
}

impl Tx {
    fn open(hub: &Hub, target: &OutputTarget) -> Result<(Tx, String)> {
        match target {
            OutputTarget::Sacn {
                universe,
                nic,
                destination,
                ..
            } => {
                if !(1..=sacn::MAX_UNIVERSE).contains(universe) {
                    return Err(Error::msg("sACN universes go from 1 to 63999"));
                }
                let socket = net::sender(*nic)?;
                let ip = destination.unwrap_or_else(|| sacn::multicast_addr(*universe));
                let destination = SocketAddr::from((ip, hub.sacn_port()));
                let label = destination.to_string();
                Ok((
                    Tx::Sacn {
                        socket,
                        destination,
                        cid: *uuid::Uuid::new_v4().as_bytes(),
                        sequence: 0,
                    },
                    label,
                ))
            }
            OutputTarget::ArtNet {
                port_address,
                nic,
                destination,
            } => {
                if *port_address > artnet::MAX_PORT_ADDRESS {
                    return Err(Error::msg("Art-Net Port-Addresses go from 0 to 32767"));
                }
                // Leaving from port 6454 is what the specification asks; fall
                // back to any port if another application holds it.
                let socket = match hub.artnet_socket() {
                    Ok(socket) => socket,
                    Err(_) => Arc::new(net::sender(*nic)?),
                };
                let ip = destination.unwrap_or_else(|| net::broadcast_for(*nic));
                let destination = SocketAddr::from((ip, hub.artnet_port()));
                let label = destination.to_string();
                Ok((
                    Tx::ArtNet {
                        socket,
                        destination,
                        sequence: 0,
                    },
                    label,
                ))
            }
            OutputTarget::Enttec { port, dmx_port, .. } => {
                let claim = hub.enttec(port)?.claim_output(*dmx_port)?;
                let label = port.clone();
                Ok((
                    Tx::Enttec {
                        claim,
                        applied: None,
                        last: Vec::new(),
                        last_push: None,
                    },
                    label,
                ))
            }
            OutputTarget::OpenDmx { port, .. } => Ok((
                Tx::OpenDmx {
                    port: OpenDmxPort::open(port)?,
                },
                port.clone(),
            )),
        }
    }

    /// Sends one frame. Returns whether something actually went out.
    fn send(&mut self, config: &OutputConfig, slots: &[u8], shared: &Shared) -> Result<bool> {
        match (self, &config.target) {
            (
                Tx::Sacn {
                    socket,
                    destination,
                    cid,
                    sequence,
                },
                OutputTarget::Sacn {
                    universe,
                    priority,
                    source_name,
                    preview,
                    ..
                },
            ) => {
                let packet = sacn::encode(&sacn::DataPacket {
                    cid: *cid,
                    source_name: source_name.clone(),
                    priority: (*priority).min(sacn::MAX_PRIORITY),
                    sync_address: 0,
                    sequence: *sequence,
                    preview: *preview,
                    terminated: false,
                    force_sync: false,
                    universe: *universe,
                    start_code: 0,
                    slots: slots.to_vec(),
                });
                *sequence = sequence.wrapping_add(1);
                socket.send_to(&packet, *destination)?;
                Ok(true)
            }
            (
                Tx::ArtNet {
                    socket,
                    destination,
                    sequence,
                },
                OutputTarget::ArtNet { port_address, .. },
            ) => {
                // Art-Net sequence numbers run 1..=255; 0 would disable them.
                *sequence = if *sequence == 255 { 1 } else { *sequence + 1 };
                let packet = artnet::encode(&artnet::ArtDmx {
                    sequence: *sequence,
                    physical: 0,
                    port_address: *port_address,
                    data: slots.to_vec(),
                });
                socket.send_to(&packet, *destination)?;
                Ok(true)
            }
            (
                Tx::Enttec {
                    claim,
                    applied,
                    last,
                    last_push,
                },
                OutputTarget::Enttec {
                    break_time,
                    mab_time,
                    ..
                },
            ) => {
                // The widget generates the DMX frames itself at the rate it is
                // told; the computer only hands it new values.
                let rate = (config.rate_hz.round() as u8).clamp(RATE_RANGE.0, RATE_RANGE.1);
                let wanted = (*break_time, *mab_time, rate);
                if *applied != Some(wanted) {
                    claim
                        .device()
                        .set_params(claim.port(), wanted.0, wanted.1, wanted.2)?;
                    *applied = Some(wanted);
                    *shared.device.lock().unwrap() = Some(claim.device().info());
                    *last_push = None;
                }
                let refresh = last_push.is_none_or(|t| t.elapsed() > Duration::from_secs(1));
                if !refresh && last.as_slice() == slots {
                    return Ok(false);
                }
                claim.send(0, slots)?;
                *last = slots.to_vec();
                *last_push = Some(Instant::now());
                Ok(true)
            }
            (
                Tx::OpenDmx { port },
                OutputTarget::OpenDmx {
                    break_us, mab_us, ..
                },
            ) => {
                // The computer makes every frame; this returns once it is out.
                port.send_frame(0, slots, *break_us, *mab_us, &shared.running)?;
                Ok(true)
            }
            _ => Err(Error::msg(
                "output configuration does not match its destination",
            )),
        }
    }

    fn finish(&mut self, config: &OutputConfig) {
        if let (
            Tx::Sacn {
                socket,
                destination,
                cid,
                sequence,
            },
            OutputTarget::Sacn {
                universe,
                priority,
                source_name,
                ..
            },
        ) = (self, &config.target)
        {
            // Tell receivers the stream ends, rather than letting them time out.
            for _ in 0..3 {
                let packet = sacn::encode(&sacn::DataPacket {
                    cid: *cid,
                    source_name: source_name.clone(),
                    priority: *priority,
                    sync_address: 0,
                    sequence: *sequence,
                    preview: false,
                    terminated: true,
                    force_sync: false,
                    universe: *universe,
                    start_code: 0,
                    slots: Vec::new(),
                });
                *sequence = sequence.wrapping_add(1);
                let _ = socket.send_to(&packet, *destination);
            }
        }
        // An Enttec claim stops the widget's output when it is dropped.
    }
}

fn period_of(config: &OutputConfig) -> Duration {
    let (min, max) = match config.target {
        OutputTarget::Enttec { .. } | OutputTarget::OpenDmx { .. } => {
            (RATE_RANGE.0 as f32, RATE_RANGE.1 as f32)
        }
        _ => NET_RATE_RANGE,
    };
    let rate = if config.rate_hz.is_finite() {
        config.rate_hz
    } else {
        max
    };
    Duration::from_secs_f32(1.0 / rate.clamp(min, max))
}

fn run(shared: Arc<Shared>, mut tx: Tx) {
    timing::boost_current_thread();
    let mut clock = timing::Clock::default();
    let mut next = Instant::now();
    while shared.running.load(Ordering::Relaxed) {
        let config = shared.config.lock().unwrap().clone();
        let mut buffer = *shared.buffer.lock().unwrap();
        shared
            .waves
            .lock()
            .unwrap()
            .apply(&mut buffer, Instant::now());
        let slots = (config.slots as usize).clamp(1, UNIVERSE_SIZE);
        match tx.send(&config, &buffer[..slots], &shared) {
            Ok(sent) => {
                *shared.frame.lock().unwrap() = buffer;
                if sent {
                    shared.stats.lock().unwrap().record(Instant::now());
                }
                *shared.error.lock().unwrap() = None;
            }
            Err(e) => *shared.error.lock().unwrap() = Some(e.to_string()),
        }

        // Absolute deadlines keep the rate from drifting.
        next += period_of(&config);
        let now = Instant::now();
        if next < now {
            next = now;
        }
        clock.sleep_until(next, &shared.running);
    }
    let config = shared.config.lock().unwrap().clone();
    tx.finish(&config);
}

pub struct OutputSession {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    registration: OutputRegistration,
    hub: Hub,
    destination: String,
}

impl OutputSession {
    pub fn open(hub: &Hub, config: OutputConfig, values: &[u8]) -> Result<Self> {
        Self::open_with_waves(hub, config, values, &Waves::default())
    }

    /// Like `open`, with sine waves running from the first frame.
    pub fn open_with_waves(
        hub: &Hub,
        config: OutputConfig,
        values: &[u8],
        waves: &Waves,
    ) -> Result<Self> {
        let (tx, destination) = Tx::open(hub, &config.target)?;
        let mut buffer = [0u8; UNIVERSE_SIZE];
        let n = values.len().min(UNIVERSE_SIZE);
        buffer[..n].copy_from_slice(&values[..n]);

        let registration = hub.register_output(config.target.key());
        let shared = Arc::new(Shared {
            running: AtomicBool::new(true),
            buffer: Mutex::new(buffer),
            waves: Mutex::new(WaveState::new(waves)),
            frame: Mutex::new([0; UNIVERSE_SIZE]),
            config: Mutex::new(config),
            stats: Mutex::new(FrameStats::default()),
            error: Mutex::new(None),
            device: Mutex::new(None),
        });
        let thread = {
            let shared = shared.clone();
            std::thread::Builder::new()
                .name("dmx-output".into())
                .spawn(move || run(shared, tx))?
        };
        Ok(OutputSession {
            shared,
            thread: Some(thread),
            registration,
            hub: hub.clone(),
            destination,
        })
    }

    pub fn config(&self) -> OutputConfig {
        self.shared.config.lock().unwrap().clone()
    }

    /// Applies a new configuration without interrupting the stream. Returns
    /// false when the destination changed and the session must be reopened.
    pub fn try_update(&self, config: &OutputConfig) -> bool {
        let mut current = self.shared.config.lock().unwrap();
        if !current.target.same_route(&config.target) {
            return false;
        }
        *current = config.clone();
        true
    }

    /// Sets individual slots; `updates` holds (1-based address, value) pairs.
    pub fn set(&self, updates: &[(u16, u8)]) {
        let mut buffer = self.shared.buffer.lock().unwrap();
        for &(address, value) in updates {
            if (1..=UNIVERSE_SIZE as u16).contains(&address) {
                buffer[address as usize - 1] = value;
            }
        }
    }

    /// Replaces the sine waves. Their addresses show the waves' values
    /// instead of those given to `set`, until they are taken out.
    pub fn set_waves(&self, waves: &Waves) {
        *self.shared.waves.lock().unwrap() = WaveState::new(waves);
    }

    /// Values of the last frame sent, waves included (all 0 before the
    /// first one). Slots past the configured count were not sent.
    pub fn frame(&self) -> [u8; UNIVERSE_SIZE] {
        *self.shared.frame.lock().unwrap()
    }

    pub fn status(&self) -> OutputStatus {
        OutputStatus {
            rate: self.shared.stats.lock().unwrap().snapshot(Instant::now()),
            destination: self.destination.clone(),
            error: self.shared.error.lock().unwrap().clone(),
            conflict: self.hub.output_count(self.registration.key()) > 1,
            device: self.shared.device.lock().unwrap().clone(),
        }
    }
}

impl Drop for OutputSession {
    fn drop(&mut self) {
        self.shared.running.store(false, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sine_starts_low_and_peaks_half_a_cycle_later() {
        assert_eq!(sine_value(10, 200, 2.0, 0.0), 10);
        assert_eq!(sine_value(10, 200, 2.0, 0.5), 105);
        assert_eq!(sine_value(10, 200, 2.0, 1.0), 200);
        assert_eq!(sine_value(10, 200, 2.0, 2.0), 10);
        assert_eq!(sine_value(10, 200, 2.0, 7.0), 200);
        // Low above high runs the other way round.
        assert_eq!(sine_value(255, 0, 1.0, 0.0), 255);
        assert_eq!(sine_value(255, 0, 1.0, 0.5), 0);
    }

    #[test]
    fn waves_replace_the_values_set_on_their_addresses() {
        let state = WaveState::new(&Waves {
            low: 0,
            high: 100,
            period_s: 4.0,
            channels: vec![(1, 2.0), (3, 0.0), (0, 1.0), (513, 1.0)],
        });
        let mut buffer = [50u8; UNIVERSE_SIZE];
        state.apply(&mut buffer, Instant::now());
        assert_eq!(&buffer[..4], &[100, 50, 0, 50]);
        assert!(buffer[4..].iter().all(|&v| v == 50));
    }
}
