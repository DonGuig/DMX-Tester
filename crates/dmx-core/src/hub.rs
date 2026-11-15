//! The hub owns what windows have to share: one receive socket per network
//! protocol, multicast group memberships, and the USB interfaces.

use std::collections::HashMap;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Instant;

use crate::enttec::EnttecDevice;
use crate::{artnet, net, sacn, Error, Result};

/// One received DMX frame, whatever it came in on.
#[derive(Debug, Clone)]
pub struct RxFrame {
    pub at: Instant,
    pub start_code: u8,
    pub slots: Vec<u8>,
    pub source: SourceMeta,
}

#[derive(Debug, Clone)]
pub enum SourceMeta {
    Sacn {
        addr: SocketAddr,
        cid: [u8; 16],
        name: String,
        priority: u8,
        sequence: u8,
        preview: bool,
        terminated: bool,
        sync_address: u16,
    },
    ArtNet {
        addr: SocketAddr,
        sequence: u8,
        physical: u8,
    },
    Enttec {
        overflow: bool,
        overrun: bool,
    },
}

/// Something that consumes received frames (an input session).
pub trait FrameSink: Send + Sync {
    fn ingest(&self, frame: RxFrame);
    fn fail(&self, message: String);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NetKey {
    Sacn(u16),
    ArtNet(u16),
}

struct Sub {
    id: u64,
    key: NetKey,
    sink: Arc<dyn FrameSink>,
}

type Subs = Arc<Mutex<Vec<Sub>>>;

struct Inner {
    sacn_port: u16,
    artnet_port: u16,
    subs: Subs,
    next_id: AtomicU64,
    sacn_socket: Mutex<Option<Arc<UdpSocket>>>,
    artnet_socket: Mutex<Option<Arc<UdpSocket>>>,
    /// Reference counts of (group, interface) multicast memberships.
    joins: Mutex<HashMap<(Ipv4Addr, Ipv4Addr), usize>>,
    enttec: Mutex<HashMap<String, Weak<EnttecDevice>>>,
    /// How many output sessions currently send to each destination.
    outputs: Mutex<HashMap<String, usize>>,
}

#[derive(Clone)]
pub struct Hub(Arc<Inner>);

impl Default for Hub {
    fn default() -> Self {
        Hub::new()
    }
}

impl Hub {
    pub fn new() -> Self {
        Hub::with_ports(sacn::PORT, artnet::PORT)
    }

    /// Non-standard ports, for tests that must not touch real show traffic.
    pub fn with_ports(sacn_port: u16, artnet_port: u16) -> Self {
        Hub(Arc::new(Inner {
            sacn_port,
            artnet_port,
            subs: Arc::new(Mutex::new(Vec::new())),
            next_id: AtomicU64::new(1),
            sacn_socket: Mutex::new(None),
            artnet_socket: Mutex::new(None),
            joins: Mutex::new(HashMap::new()),
            enttec: Mutex::new(HashMap::new()),
            outputs: Mutex::new(HashMap::new()),
        }))
    }

    pub fn sacn_port(&self) -> u16 {
        self.0.sacn_port
    }

    pub fn artnet_port(&self) -> u16 {
        self.0.artnet_port
    }

    fn sacn_socket(&self) -> io::Result<Arc<UdpSocket>> {
        let mut slot = self.0.sacn_socket.lock().unwrap();
        if let Some(socket) = &*slot {
            return Ok(socket.clone());
        }
        let socket = Arc::new(net::bind_shared(self.0.sacn_port)?);
        let (rx, subs) = (socket.clone(), self.0.subs.clone());
        std::thread::Builder::new()
            .name("sacn-rx".into())
            .spawn(move || sacn_rx_loop(rx, subs))?;
        *slot = Some(socket.clone());
        Ok(socket)
    }

    /// The shared Art-Net socket. Outputs send from it too, so their packets
    /// leave from port 6454 as the specification asks.
    pub fn artnet_socket(&self) -> io::Result<Arc<UdpSocket>> {
        let mut slot = self.0.artnet_socket.lock().unwrap();
        if let Some(socket) = &*slot {
            return Ok(socket.clone());
        }
        let socket = Arc::new(net::bind_shared(self.0.artnet_port)?);
        let (rx, subs) = (socket.clone(), self.0.subs.clone());
        std::thread::Builder::new()
            .name("artnet-rx".into())
            .spawn(move || artnet_rx_loop(rx, subs))?;
        *slot = Some(socket.clone());
        Ok(socket)
    }

    /// Starts delivering frames of one universe to `sink`, until the returned
    /// subscription is dropped. `nic` only matters for sACN multicast.
    pub fn subscribe(
        &self,
        key: NetKey,
        nic: Option<Ipv4Addr>,
        sink: Arc<dyn FrameSink>,
    ) -> Result<NetSubscription> {
        let mut joined = Vec::new();
        match key {
            NetKey::Sacn(universe) => {
                let socket = self
                    .sacn_socket()
                    .map_err(|e| bind_error("sACN", self.0.sacn_port, e))?;
                let group = sacn::multicast_addr(universe);
                let ifaces: Vec<Ipv4Addr> = match nic {
                    Some(ip) => vec![ip],
                    None => net::interfaces().into_iter().map(|i| i.ip).collect(),
                };
                let mut joins = self.0.joins.lock().unwrap();
                let mut last_error = None;
                for iface in ifaces {
                    let count = joins.entry((group, iface)).or_insert(0);
                    if *count == 0 {
                        if let Err(e) = socket.join_multicast_v4(&group, &iface) {
                            joins.remove(&(group, iface));
                            last_error = Some(e);
                            continue;
                        }
                    }
                    *joins.entry((group, iface)).or_insert(0) += 1;
                    joined.push((group, iface));
                }
                if joined.is_empty() {
                    if let (Some(ip), Some(e)) = (nic, last_error) {
                        return Err(Error::msg(format!(
                            "Cannot join the sACN multicast group on {ip}: {e}"
                        )));
                    }
                    // No usable interface: unicast sACN can still come in.
                }
            }
            NetKey::ArtNet(_) => {
                self.artnet_socket()
                    .map_err(|e| bind_error("Art-Net", self.0.artnet_port, e))?;
            }
        }
        let id = self.0.next_id.fetch_add(1, Ordering::Relaxed);
        self.0.subs.lock().unwrap().push(Sub { id, key, sink });
        Ok(NetSubscription {
            hub: self.clone(),
            id,
            joined,
        })
    }

    /// Opens a USB interface, or returns the already open one.
    pub fn enttec(&self, port: &str) -> Result<Arc<EnttecDevice>> {
        let mut devices = self.0.enttec.lock().unwrap();
        if let Some(device) = devices.get(port).and_then(Weak::upgrade) {
            return Ok(device);
        }
        let device = EnttecDevice::open(port)?;
        devices.insert(port.to_string(), Arc::downgrade(&device));
        Ok(device)
    }

    /// Records that an output sends to `key`; used to warn about two windows
    /// feeding the same universe.
    pub fn register_output(&self, key: String) -> OutputRegistration {
        *self
            .0
            .outputs
            .lock()
            .unwrap()
            .entry(key.clone())
            .or_insert(0) += 1;
        OutputRegistration {
            hub: self.clone(),
            key,
        }
    }

    pub fn output_count(&self, key: &str) -> usize {
        self.0
            .outputs
            .lock()
            .unwrap()
            .get(key)
            .copied()
            .unwrap_or(0)
    }
}

fn bind_error(protocol: &str, port: u16, e: io::Error) -> Error {
    Error::msg(format!(
        "Cannot listen for {protocol} on UDP port {port}: {e}. Another application may be using it exclusively."
    ))
}

pub struct NetSubscription {
    hub: Hub,
    id: u64,
    joined: Vec<(Ipv4Addr, Ipv4Addr)>,
}

impl Drop for NetSubscription {
    fn drop(&mut self) {
        self.hub.0.subs.lock().unwrap().retain(|s| s.id != self.id);
        if self.joined.is_empty() {
            return;
        }
        let socket = self.hub.0.sacn_socket.lock().unwrap().clone();
        let mut joins = self.hub.0.joins.lock().unwrap();
        for key in self.joined.drain(..) {
            if let Some(count) = joins.get_mut(&key) {
                *count -= 1;
                if *count == 0 {
                    joins.remove(&key);
                    if let Some(socket) = &socket {
                        let _ = socket.leave_multicast_v4(&key.0, &key.1);
                    }
                }
            }
        }
    }
}

pub struct OutputRegistration {
    hub: Hub,
    key: String,
}

impl OutputRegistration {
    pub fn key(&self) -> &str {
        &self.key
    }
}

impl Drop for OutputRegistration {
    fn drop(&mut self) {
        let mut outputs = self.hub.0.outputs.lock().unwrap();
        if let Some(count) = outputs.get_mut(&self.key) {
            *count -= 1;
            if *count == 0 {
                outputs.remove(&self.key);
            }
        }
    }
}

fn sinks_for(subs: &Subs, key: NetKey) -> Vec<Arc<dyn FrameSink>> {
    subs.lock()
        .unwrap()
        .iter()
        .filter(|s| s.key == key)
        .map(|s| s.sink.clone())
        .collect()
}

fn sacn_rx_loop(socket: Arc<UdpSocket>, subs: Subs) {
    crate::timing::boost_current_thread();
    let mut buf = [0u8; 1500];
    loop {
        let Ok((len, addr, at)) = net::recv_timestamped(&socket, &mut buf) else {
            std::thread::sleep(std::time::Duration::from_millis(10));
            continue;
        };
        let Ok(packet) = sacn::decode(&buf[..len]) else {
            continue;
        };
        let sinks = sinks_for(&subs, NetKey::Sacn(packet.universe));
        if sinks.is_empty() {
            continue;
        }
        let frame = RxFrame {
            at,
            start_code: packet.start_code,
            slots: packet.slots,
            source: SourceMeta::Sacn {
                addr,
                cid: packet.cid,
                name: packet.source_name,
                priority: packet.priority,
                sequence: packet.sequence,
                preview: packet.preview,
                terminated: packet.terminated,
                sync_address: packet.sync_address,
            },
        };
        for sink in sinks {
            sink.ingest(frame.clone());
        }
    }
}

fn artnet_rx_loop(socket: Arc<UdpSocket>, subs: Subs) {
    crate::timing::boost_current_thread();
    let mut buf = [0u8; 1500];
    loop {
        let Ok((len, addr, at)) = net::recv_timestamped(&socket, &mut buf) else {
            std::thread::sleep(std::time::Duration::from_millis(10));
            continue;
        };
        let Ok(packet) = artnet::decode(&buf[..len]) else {
            continue;
        };
        let sinks = sinks_for(&subs, NetKey::ArtNet(packet.port_address));
        if sinks.is_empty() {
            continue;
        }
        let frame = RxFrame {
            at,
            start_code: 0,
            slots: packet.data,
            source: SourceMeta::ArtNet {
                addr,
                sequence: packet.sequence,
                physical: packet.physical,
            },
        };
        for sink in sinks {
            sink.ingest(frame.clone());
        }
    }
}
