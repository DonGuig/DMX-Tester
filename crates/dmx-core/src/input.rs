//! Input sessions: one per input window. A session listens to one universe
//! (or one USB interface port), tracks every source seen on it and produces
//! snapshots for the UI.

use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::enttec::{EnttecInfo, InputClaim, TIME_UNIT_US};
use crate::hub::{FrameSink, Hub, NetKey, NetSubscription, RxFrame, SourceMeta};
use crate::stats::{FrameStats, RateSnapshot};
use crate::{artnet, sacn, Result, UNIVERSE_SIZE};

/// A source that stays silent this long is considered gone (E1.31 network
/// data loss timeout).
const SOURCE_TIMEOUT: Duration = Duration::from_millis(2500);
/// Upper bound on history samples waiting to be collected by the UI.
const MAX_PENDING_HISTORY: usize = 4000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum InputSource {
    #[serde(rename_all = "camelCase")]
    Sacn {
        universe: u16,
        nic: Option<Ipv4Addr>,
    },
    #[serde(rename_all = "camelCase")]
    ArtNet { port_address: u16 },
    #[serde(rename_all = "camelCase")]
    Enttec { port: String, dmx_port: u8 },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceInfo {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Detail {
    pub label: String,
    pub value: String,
}

fn detail(label: &str, value: impl Into<String>) -> Detail {
    Detail {
        label: label.to_string(),
        value: value.into(),
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct HistorySample {
    /// Seconds since the session was opened.
    pub t: f64,
    /// Values of the watched addresses, in watch-list order.
    pub v: Vec<u8>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InputSnapshot {
    pub values: Vec<u8>,
    pub slot_count: u16,
    /// Whether the displayed source is currently sending.
    pub active: bool,
    /// Seconds since the session was opened.
    pub now: f64,
    pub sources: Vec<SourceInfo>,
    /// Source whose values are shown.
    pub selected: Option<String>,
    pub rate: RateSnapshot,
    pub sequence_errors: u64,
    pub start_code: u8,
    /// Packets received with a non-zero start code.
    pub alternate_start_codes: u64,
    pub details: Vec<Detail>,
    pub history: Vec<HistorySample>,
    /// Bumped each time the watch list changes, so stale samples can be told apart.
    pub watch_generation: u32,
    pub error: Option<String>,
}

struct Source {
    meta: SourceMeta,
    first_seen: Instant,
    last_seen: Instant,
    values: [u8; UNIVERSE_SIZE],
    slot_count: u16,
    stats: FrameStats,
    last_sequence: Option<u8>,
    sequence_errors: u64,
    alternate_start_codes: u64,
    last_alternate_start_code: Option<u8>,
    overflows: u64,
    overruns: u64,
}

impl Source {
    fn priority(&self) -> u8 {
        match &self.meta {
            SourceMeta::Sacn { priority, .. } => *priority,
            _ => 0,
        }
    }

    fn label(&self) -> String {
        match &self.meta {
            SourceMeta::Sacn {
                addr,
                name,
                priority,
                ..
            } => {
                format!("{name} ({}, priority {priority})", addr.ip())
            }
            SourceMeta::ArtNet { addr, .. } => addr.ip().to_string(),
            SourceMeta::Enttec { .. } => "DMX input".to_string(),
        }
    }
}

fn source_id(meta: &SourceMeta) -> String {
    match meta {
        SourceMeta::Sacn { cid, .. } => sacn::cid_to_string(cid),
        SourceMeta::ArtNet { addr, .. } => addr.ip().to_string(),
        SourceMeta::Enttec { .. } => "enttec".to_string(),
    }
}

struct State {
    sources: HashMap<String, Source>,
    /// Source chosen by the user; `None` picks one automatically.
    wanted: Option<String>,
    held: [u8; UNIVERSE_SIZE],
    held_slots: u16,
    watch: Vec<u16>,
    watch_generation: u32,
    history: Vec<HistorySample>,
    dirty: bool,
    error: Option<String>,
}

impl State {
    /// The source to display: the user's choice if it is alive, otherwise the
    /// highest priority one, the oldest winning ties.
    fn displayed(&self) -> Option<&String> {
        if let Some(id) = &self.wanted {
            if let Some((key, _)) = self.sources.get_key_value(id) {
                return Some(key);
            }
        }
        self.sources
            .iter()
            .max_by(|(_, a), (_, b)| {
                a.priority()
                    .cmp(&b.priority())
                    .then(b.first_seen.cmp(&a.first_seen))
            })
            .map(|(id, _)| id)
    }

    fn expire(&mut self, now: Instant) {
        let before = self.sources.len();
        self.sources
            .retain(|_, s| now.saturating_duration_since(s.last_seen) < SOURCE_TIMEOUT);
        if self.sources.len() != before {
            self.dirty = true;
        }
    }
}

struct Shared {
    opened: Instant,
    state: Mutex<State>,
}

impl FrameSink for Shared {
    fn ingest(&self, frame: RxFrame) {
        let mut state = self.state.lock().unwrap();
        let state = &mut *state;
        state.expire(frame.at);
        state.dirty = true;
        let id = source_id(&frame.source);

        if let SourceMeta::Sacn {
            terminated: true, ..
        } = frame.source
        {
            state.sources.remove(&id);
            return;
        }

        let source = state.sources.entry(id.clone()).or_insert_with(|| Source {
            meta: frame.source.clone(),
            first_seen: frame.at,
            last_seen: frame.at,
            values: [0; UNIVERSE_SIZE],
            slot_count: 0,
            stats: FrameStats::default(),
            last_sequence: None,
            sequence_errors: 0,
            alternate_start_codes: 0,
            last_alternate_start_code: None,
            overflows: 0,
            overruns: 0,
        });
        source.last_seen = frame.at;

        // Sequence tracking.
        let sequence = match &frame.source {
            SourceMeta::Sacn { sequence, .. } => Some(*sequence),
            // Art-Net uses 1..=255; 0 means the sender does not sequence.
            SourceMeta::ArtNet { sequence, .. } if *sequence != 0 => Some(*sequence),
            _ => None,
        };
        if let (Some(seq), Some(last)) = (sequence, source.last_sequence) {
            let expected = match &frame.source {
                SourceMeta::ArtNet { .. } if last == 255 => 1,
                _ => last.wrapping_add(1),
            };
            if seq != expected {
                source.sequence_errors += 1;
            }
        }
        source.last_sequence = sequence;
        if let SourceMeta::Enttec { overflow, overrun } = frame.source {
            source.overflows += overflow as u64;
            source.overruns += overrun as u64;
        }
        source.meta = frame.source;

        if frame.start_code != 0 {
            source.alternate_start_codes += 1;
            source.last_alternate_start_code = Some(frame.start_code);
            return;
        }

        let n = frame.slots.len().min(UNIVERSE_SIZE);
        source.values[..n].copy_from_slice(&frame.slots[..n]);
        source.values[n..].fill(0);
        source.slot_count = n as u16;
        source.stats.record(frame.at);

        if state.displayed() == Some(&id) {
            let source = &state.sources[&id];
            state.held = source.values;
            state.held_slots = source.slot_count;
            if !state.watch.is_empty() && state.history.len() < MAX_PENDING_HISTORY {
                let sample = HistorySample {
                    t: frame
                        .at
                        .saturating_duration_since(self.opened)
                        .as_secs_f64(),
                    v: state
                        .watch
                        .iter()
                        .map(|&a| state.held[(a as usize).clamp(1, UNIVERSE_SIZE) - 1])
                        .collect(),
                };
                state.history.push(sample);
            }
        }
    }

    fn fail(&self, message: String) {
        let mut state = self.state.lock().unwrap();
        state.error = Some(message);
        state.dirty = true;
    }
}

enum Feed {
    Net(#[allow(dead_code)] NetSubscription),
    Enttec(InputClaim),
}

pub struct InputSession {
    source: InputSource,
    shared: Arc<Shared>,
    feed: Feed,
}

impl InputSession {
    pub fn open(hub: &Hub, source: InputSource) -> Result<Self> {
        let shared = Arc::new(Shared {
            opened: Instant::now(),
            state: Mutex::new(State {
                sources: HashMap::new(),
                wanted: None,
                held: [0; UNIVERSE_SIZE],
                held_slots: 0,
                watch: Vec::new(),
                watch_generation: 0,
                history: Vec::new(),
                dirty: true,
                error: None,
            }),
        });
        let sink: Arc<dyn FrameSink> = shared.clone();
        let feed = match &source {
            InputSource::Sacn { universe, nic } => {
                Feed::Net(hub.subscribe(NetKey::Sacn(*universe), *nic, sink)?)
            }
            InputSource::ArtNet { port_address } => {
                Feed::Net(hub.subscribe(NetKey::ArtNet(*port_address), None, sink)?)
            }
            InputSource::Enttec { port, dmx_port } => {
                Feed::Enttec(hub.enttec(port)?.claim_input(*dmx_port, sink)?)
            }
        };
        Ok(InputSession {
            source,
            shared,
            feed,
        })
    }

    pub fn source(&self) -> &InputSource {
        &self.source
    }

    /// Chooses which source to display when several send to the universe.
    pub fn select_source(&self, id: Option<String>) {
        let mut state = self.shared.state.lock().unwrap();
        state.wanted = id;
        state.dirty = true;
    }

    /// Sets the addresses (1-based) recorded for the history view.
    pub fn set_watch(&self, addresses: Vec<u16>) -> u32 {
        let mut state = self.shared.state.lock().unwrap();
        state.watch = addresses
            .into_iter()
            .filter(|a| (1..=UNIVERSE_SIZE as u16).contains(a))
            .collect();
        state.history.clear();
        state.watch_generation += 1;
        state.dirty = true;
        state.watch_generation
    }

    pub fn reset_stats(&self) {
        let mut state = self.shared.state.lock().unwrap();
        for source in state.sources.values_mut() {
            source.stats.reset();
            source.sequence_errors = 0;
            source.alternate_start_codes = 0;
            source.overflows = 0;
            source.overruns = 0;
        }
        state.dirty = true;
    }

    /// True if something changed since the last snapshot.
    pub fn is_dirty(&self) -> bool {
        self.shared.state.lock().unwrap().dirty
    }

    pub fn snapshot(&self) -> InputSnapshot {
        let now = Instant::now();
        let device: Option<EnttecInfo> = match &self.feed {
            Feed::Enttec(claim) => Some(claim.device().info()),
            Feed::Net(_) => None,
        };

        let mut state = self.shared.state.lock().unwrap();
        state.expire(now);
        state.dirty = false;
        let selected = state.displayed().cloned();
        let history = std::mem::take(&mut state.history);

        let mut sources: Vec<(Instant, SourceInfo)> = state
            .sources
            .iter()
            .map(|(id, s)| {
                (
                    s.first_seen,
                    SourceInfo {
                        id: id.clone(),
                        label: s.label(),
                    },
                )
            })
            .collect();
        sources.sort_by_key(|(first_seen, _)| *first_seen);

        let mut details = Vec::new();
        match &self.source {
            InputSource::Sacn { universe, .. } => {
                details.push(detail("Protocol", "sACN (E1.31)"));
                details.push(detail("Universe", universe.to_string()));
                details.push(detail(
                    "Multicast group",
                    sacn::multicast_addr(*universe).to_string(),
                ));
            }
            InputSource::ArtNet { port_address } => {
                let (net, sub, uni) = artnet::split_port_address(*port_address);
                details.push(detail("Protocol", "Art-Net"));
                details.push(detail("Port-Address", port_address.to_string()));
                details.push(detail("Net / Sub / Uni", format!("{net} / {sub} / {uni}")));
            }
            InputSource::Enttec { dmx_port, .. } => {
                details.push(detail("Protocol", "DMX512 (USB interface)"));
                if let Some(info) = &device {
                    details.push(detail("Port", info.port.clone()));
                    details.push(detail(
                        "Model",
                        if info.untested {
                            format!("{} (untested)", info.model)
                        } else {
                            info.model.clone()
                        },
                    ));
                    if info.dmx_ports > 1 {
                        details.push(detail("DMX port", (dmx_port + 1).to_string()));
                    }
                    details.push(detail("Serial number", info.serial.clone()));
                    details.push(detail("Firmware", info.firmware.clone()));
                }
            }
        }

        let source = selected.as_ref().and_then(|id| state.sources.get(id));
        let (rate, sequence_errors, start_code, alternate) = match source {
            Some(s) => {
                match &s.meta {
                    SourceMeta::Sacn {
                        addr,
                        cid,
                        name,
                        priority,
                        sequence,
                        preview,
                        sync_address,
                        ..
                    } => {
                        details.push(detail("Source name", name.clone()));
                        details.push(detail("Source address", addr.ip().to_string()));
                        details.push(detail("Source port", addr.port().to_string()));
                        details.push(detail("CID", sacn::cid_to_string(cid)));
                        details.push(detail("Priority", priority.to_string()));
                        details.push(detail("Sequence number", sequence.to_string()));
                        details.push(detail(
                            "Synchronisation",
                            if *sync_address == 0 {
                                "none".to_string()
                            } else {
                                format!("universe {sync_address}")
                            },
                        ));
                        details.push(detail("Preview data", if *preview { "yes" } else { "no" }));
                    }
                    SourceMeta::ArtNet {
                        addr,
                        sequence,
                        physical,
                    } => {
                        details.push(detail("Source address", addr.ip().to_string()));
                        details.push(detail("Source port", addr.port().to_string()));
                        details.push(detail(
                            "Sequence number",
                            if *sequence == 0 {
                                "disabled".to_string()
                            } else {
                                sequence.to_string()
                            },
                        ));
                        details.push(detail("Physical port", physical.to_string()));
                    }
                    SourceMeta::Enttec { .. } => {
                        details.push(detail("Receive queue overflows", s.overflows.to_string()));
                        details.push(detail("Receive overruns", s.overruns.to_string()));
                        details.push(detail(
                            "Timing",
                            "measured on the computer (USB adds jitter)",
                        ));
                    }
                }
                if let Some(code) = s.last_alternate_start_code {
                    details.push(detail("Last alternate start code", format!("{code:#04x}")));
                }
                (
                    s.stats.snapshot(now),
                    s.sequence_errors,
                    0,
                    s.alternate_start_codes,
                )
            }
            None => (RateSnapshot::default(), 0, 0, 0),
        };
        if state.sources.len() > 1 {
            details.push(detail(
                "Sources on this universe",
                state.sources.len().to_string(),
            ));
        }
        if let (Some(info), None) = (&device, source) {
            // Widget timing settings are still worth showing without a signal.
            details.push(detail(
                "Interface break / MAB setting",
                format!(
                    "{:.0} µs / {:.0} µs",
                    info.break_time as f32 * TIME_UNIT_US,
                    info.mab_time as f32 * TIME_UNIT_US
                ),
            ));
        }

        InputSnapshot {
            values: state.held.to_vec(),
            slot_count: state.held_slots,
            active: source.is_some(),
            now: now
                .saturating_duration_since(self.shared.opened)
                .as_secs_f64(),
            sources: sources.into_iter().map(|(_, info)| info).collect(),
            selected,
            rate,
            sequence_errors,
            start_code,
            alternate_start_codes: alternate,
            details,
            history,
            watch_generation: state.watch_generation,
            error: state.error.clone(),
        }
    }
}
