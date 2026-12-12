//! Enttec DMX USB Pro, and widgets that speak its protocol (DMXking ultraDMX
//! range and other "Pro compatible" interfaces), over their virtual serial port.
//!
//! One [`EnttecDevice`] owns the serial port. Windows never open the port
//! themselves: they claim a DMX port of the device for output or subscribe to
//! it for input, and the device enforces what the hardware can do.

use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::Serialize;
use serialport::{SerialPort, SerialPortType};

use crate::hub::{FrameSink, RxFrame, SourceMeta};
use crate::{Error, Result};

const SOM: u8 = 0x7e;
const EOM: u8 = 0xe7;
const MAX_DATA: usize = 600;

const LABEL_GET_SERIAL: u8 = 10;
/// "USB Pro extensions" understood by DMXking and other makers' widgets (as
/// used by the Open Lighting Architecture to tell widgets apart). Replies
/// carry a 16-bit id, least significant byte first, then a name.
const LABEL_GET_MANUFACTURER: u8 = 77;
const LABEL_GET_DEVICE: u8 = 78;
/// Answered by the Pro Mk2 only, with one byte.
const LABEL_GET_HARDWARE_VERSION: u8 = 14;
const MK2_HARDWARE_VERSIONS: [u8; 2] = [2, 3];

const ENTTEC_ESTA_ID: u16 = 0x454e;
const DMXKING_ESTA_ID: u16 = 0x6a6b;
const DMXKING_ULTRA_PRO_ID: u16 = 2;

/// Break and mark-after-break times are expressed in units of 10.67 µs.
pub const TIME_UNIT_US: f32 = 10.67;
pub const BREAK_RANGE: (u8, u8) = (9, 127);
pub const MAB_RANGE: (u8, u8) = (1, 127);
pub const RATE_RANGE: (u8, u8) = (1, 40);

const FTDI_VID: u16 = 0x0403;

/// Message labels of one DMX port of a widget.
#[derive(Debug, Clone, Copy)]
pub struct PortLabels {
    pub get_params: u8,
    pub set_params: u8,
    /// `None` on ports that cannot receive.
    pub rx_dmx: Option<u8>,
    pub tx_dmx: u8,
    pub rx_on_change: Option<u8>,
}

/// Labels of the DMX USB Pro, and of port 1 of the Pro Mk2.
pub const PORT1_LABELS: PortLabels = PortLabels {
    get_params: 3,
    set_params: 4,
    rx_dmx: Some(5),
    tx_dmx: 6,
    rx_on_change: Some(8),
};

/// DMXking ultraDMX Pro, output port A. Input keeps the standard labels;
/// label 6 would send to both outputs at once.
pub const ULTRA_PORT_A_LABELS: PortLabels = PortLabels {
    tx_dmx: 100,
    ..PORT1_LABELS
};

/// DMXking ultraDMX Pro, output port B (output only).
pub const ULTRA_PORT_B_LABELS: PortLabels = PortLabels {
    tx_dmx: 101,
    rx_dmx: None,
    rx_on_change: None,
    ..PORT1_LABELS
};

pub fn frame(label: u8, data: &[u8]) -> Vec<u8> {
    let mut b = Vec::with_capacity(data.len() + 5);
    b.push(SOM);
    b.push(label);
    b.extend_from_slice(&(data.len() as u16).to_le_bytes());
    b.extend_from_slice(data);
    b.push(EOM);
    b
}

/// Reassembles widget messages from the serial byte stream.
#[derive(Default)]
pub struct Parser {
    buf: Vec<u8>,
}

impl Parser {
    pub fn push(&mut self, bytes: &[u8]) -> Vec<(u8, Vec<u8>)> {
        self.buf.extend_from_slice(bytes);
        let mut out = Vec::new();
        let mut pos = 0;
        loop {
            match self.buf[pos..].iter().position(|&b| b == SOM) {
                Some(i) => pos += i,
                None => {
                    pos = self.buf.len();
                    break;
                }
            }
            if self.buf.len() - pos < 4 {
                break;
            }
            let len = self.buf[pos + 2] as usize | (self.buf[pos + 3] as usize) << 8;
            if len > MAX_DATA {
                pos += 1;
                continue;
            }
            if self.buf.len() - pos < len + 5 {
                break;
            }
            if self.buf[pos + 4 + len] != EOM {
                pos += 1;
                continue;
            }
            out.push((self.buf[pos + 1], self.buf[pos + 4..pos + 4 + len].to_vec()));
            pos += len + 5;
        }
        self.buf.drain(..pos);
        out
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SerialDevice {
    pub port: String,
    pub label: String,
    pub likely_enttec: bool,
}

/// USB serial ports, the ones that look like an Enttec widget first.
pub fn list_ports() -> Vec<SerialDevice> {
    let mut list: Vec<SerialDevice> = serialport::available_ports()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| {
            // macOS lists every port twice; the cu.* one is the right one to open.
            if p.port_name.starts_with("/dev/tty.") {
                return None;
            }
            let SerialPortType::UsbPort(usb) = p.port_type else {
                return None;
            };
            let product = usb.product.clone().unwrap_or_else(|| "USB serial".into());
            let maker = usb.manufacturer.clone().unwrap_or_default();
            let likely_enttec = usb.vid == FTDI_VID
                || format!("{maker} {product}")
                    .to_lowercase()
                    .contains("enttec")
                || product.to_lowercase().contains("dmx");
            let label = match &usb.serial_number {
                Some(sn) => format!("{product} [{sn}]"),
                None => product,
            };
            Some(SerialDevice {
                port: p.port_name,
                label,
                likely_enttec,
            })
        })
        .collect();
    list.sort_by(|a, b| (!a.likely_enttec, &a.port).cmp(&(!b.likely_enttec, &b.port)));
    list
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnttecInfo {
    pub port: String,
    /// Model name, as far as the widget tells it.
    pub model: String,
    /// The model has not been tried with DMX Tester.
    pub untested: bool,
    pub firmware: String,
    pub serial: String,
    pub break_time: u8,
    pub mab_time: u8,
    pub rate: u8,
    pub dmx_ports: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Direction {
    Idle,
    Output,
    Input,
}

struct PortState {
    labels: PortLabels,
    direction: Direction,
    sinks: Vec<(u64, Arc<dyn FrameSink>)>,
}

struct State {
    ports: Vec<PortState>,
    /// Outputs are stopped by sending zeros rather than by switching the
    /// widget to receive (dual-output widgets).
    stop_with_zeros: bool,
    next_sink: u64,
    failed: Option<String>,
}

struct Shared {
    alive: AtomicBool,
    state: Mutex<State>,
}

impl Shared {
    fn dispatch(&self, label: u8, data: Vec<u8>, at: Instant, replies: &Sender<(u8, Vec<u8>)>) {
        let sinks: Option<Vec<Arc<dyn FrameSink>>> = {
            let state = self.state.lock().unwrap();
            state
                .ports
                .iter()
                .find(|p| p.labels.rx_dmx == Some(label))
                .map(|p| p.sinks.iter().map(|(_, s)| s.clone()).collect())
        };
        match sinks {
            Some(sinks) => {
                // Status byte, start code, then the slots.
                if data.len() < 2 {
                    return;
                }
                for sink in sinks {
                    sink.ingest(RxFrame {
                        at,
                        start_code: data[1],
                        slots: data[2..].to_vec(),
                        source: SourceMeta::Enttec {
                            overflow: data[0] & 0x01 != 0,
                            overrun: data[0] & 0x02 != 0,
                        },
                    });
                }
            }
            None => {
                let _ = replies.send((label, data));
            }
        }
    }

    fn fail(&self, message: String) {
        let sinks: Vec<Arc<dyn FrameSink>> = {
            let mut state = self.state.lock().unwrap();
            state.failed = Some(message.clone());
            state
                .ports
                .iter()
                .flat_map(|p| p.sinks.iter().map(|(_, s)| s.clone()))
                .collect()
        };
        for sink in sinks {
            sink.fail(message.clone());
        }
    }
}

fn reader(mut port: Box<dyn SerialPort>, shared: Arc<Shared>, replies: Sender<(u8, Vec<u8>)>) {
    let mut parser = Parser::default();
    let mut buf = [0u8; 1024];
    while shared.alive.load(Ordering::Relaxed) {
        match port.read(&mut buf) {
            Ok(0) => std::thread::sleep(Duration::from_millis(5)),
            Ok(n) => {
                let at = Instant::now();
                for (label, data) in parser.push(&buf[..n]) {
                    shared.dispatch(label, data, at, &replies);
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::Interrupted
                ) => {}
            Err(e) => {
                if shared.alive.load(Ordering::Relaxed) {
                    shared.fail(format!("USB interface disconnected ({e})"));
                }
                break;
            }
        }
    }
}

pub struct EnttecDevice {
    name: String,
    writer: Mutex<Box<dyn SerialPort>>,
    replies: Mutex<Receiver<(u8, Vec<u8>)>>,
    shared: Arc<Shared>,
    info: Mutex<EnttecInfo>,
    reader: Mutex<Option<JoinHandle<()>>>,
}

impl EnttecDevice {
    pub fn open(name: &str) -> Result<Arc<Self>> {
        // The widget ignores the baud rate; the port only needs to be open.
        let port = serialport::new(name, 57_600)
            .timeout(Duration::from_millis(100))
            .open()
            .map_err(|e| Error::msg(format!("Cannot open {name}: {e}")))?;
        let reader_port = port.try_clone()?;

        let shared = Arc::new(Shared {
            alive: AtomicBool::new(true),
            state: Mutex::new(State {
                ports: vec![PortState {
                    labels: PORT1_LABELS,
                    direction: Direction::Idle,
                    sinks: Vec::new(),
                }],
                stop_with_zeros: false,
                next_sink: 0,
                failed: None,
            }),
        });
        let (tx, rx) = mpsc::channel();
        let handle = {
            let shared = shared.clone();
            std::thread::Builder::new()
                .name("enttec-reader".into())
                .spawn(move || reader(reader_port, shared, tx))?
        };

        let device = Arc::new(EnttecDevice {
            name: name.to_string(),
            writer: Mutex::new(port),
            replies: Mutex::new(rx),
            shared,
            info: Mutex::new(EnttecInfo {
                port: name.to_string(),
                dmx_ports: 1,
                ..Default::default()
            }),
            reader: Mutex::new(Some(handle)),
        });
        device.identify()?;
        Ok(device)
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn info(&self) -> EnttecInfo {
        self.info.lock().unwrap().clone()
    }

    fn write(&self, label: u8, data: &[u8]) -> Result<()> {
        if let Some(message) = self.shared.state.lock().unwrap().failed.clone() {
            return Err(Error::Msg(message));
        }
        let mut port = self.writer.lock().unwrap();
        port.write_all(&frame(label, data))?;
        port.flush()?;
        Ok(())
    }

    fn request(&self, label: u8, data: &[u8], reply_label: u8) -> Result<Vec<u8>> {
        self.request_within(label, data, reply_label, Duration::from_millis(800))
    }

    fn request_within(
        &self,
        label: u8,
        data: &[u8],
        reply_label: u8,
        timeout: Duration,
    ) -> Result<Vec<u8>> {
        let replies = self.replies.lock().unwrap();
        while replies.try_recv().is_ok() {}
        self.write(label, data)?;
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match replies.recv_timeout(left) {
                Ok((l, d)) if l == reply_label => return Ok(d),
                Ok(_) => continue,
                Err(_) => {
                    return Err(Error::msg(format!(
                        "{} did not answer. Is it a DMX USB Pro or compatible interface? (Open DMX USB interfaces are output only, with their own output type.)",
                        self.name
                    )))
                }
            }
        }
    }

    /// Reads firmware version, serial number and timing parameters.
    fn identify(&self) -> Result<()> {
        // Asking for the serial number first also stops any output left
        // running by a previous application.
        let serial = self.request(LABEL_GET_SERIAL, &[], LABEL_GET_SERIAL)?;
        let params = self.request(PORT1_LABELS.get_params, &[0, 0], PORT1_LABELS.get_params)?;
        if params.len() < 5 {
            return Err(Error::msg("Unexpected answer from the USB interface"));
        }
        let mut info = self.info.lock().unwrap();
        info.firmware = format!("{}.{}", params[1], params[0]);
        info.break_time = params[2];
        info.mab_time = params[3];
        info.rate = params[4];
        info.serial = if serial.len() >= 4 {
            // Four BCD bytes, least significant first.
            format!(
                "{:02x}{:02x}{:02x}{:02x}",
                serial[3], serial[2], serial[1], serial[0]
            )
        } else {
            String::new()
        };
        drop(info);
        self.identify_model();
        Ok(())
    }

    /// Asks for the maker and model. A genuine Enttec Pro may not answer:
    /// any widget that does not is handled as a standard Pro.
    fn identify_model(&self) {
        const WAIT: Duration = Duration::from_millis(300);
        let maker = self
            .request_within(LABEL_GET_MANUFACTURER, &[], LABEL_GET_MANUFACTURER, WAIT)
            .ok()
            .and_then(|r| parse_id(&r));
        let device = maker.as_ref().and_then(|_| {
            self.request_within(LABEL_GET_DEVICE, &[], LABEL_GET_DEVICE, WAIT)
                .ok()
                .and_then(|r| parse_id(&r))
        });
        // A widget that gives no maker is most likely an Enttec Pro; only the
        // Mk2 answers this one (the order the Open Lighting Architecture uses).
        let hardware = match maker {
            None => self
                .request_within(
                    LABEL_GET_HARDWARE_VERSION,
                    &[],
                    LABEL_GET_HARDWARE_VERSION,
                    WAIT,
                )
                .ok()
                .and_then(|r| (r.len() == 1).then(|| r[0])),
            Some(_) => None,
        };
        let model = Model::from_ids(maker, device, hardware);
        if model.dual_output {
            let mut state = self.shared.state.lock().unwrap();
            state.ports = [ULTRA_PORT_A_LABELS, ULTRA_PORT_B_LABELS]
                .into_iter()
                .map(|labels| PortState {
                    labels,
                    direction: Direction::Idle,
                    sinks: Vec::new(),
                })
                .collect();
            state.stop_with_zeros = true;
        }
        let mut info = self.info.lock().unwrap();
        info.model = model.name;
        info.untested = model.untested;
        info.dmx_ports = if model.dual_output { 2 } else { 1 };
    }

    /// Writes break time, mark-after-break time and output rate to the widget.
    pub fn set_params(&self, port: u8, break_time: u8, mab_time: u8, rate: u8) -> Result<()> {
        let labels = self.labels(port)?;
        let break_time = break_time.clamp(BREAK_RANGE.0, BREAK_RANGE.1);
        let mab_time = mab_time.clamp(MAB_RANGE.0, MAB_RANGE.1);
        let rate = rate.clamp(RATE_RANGE.0, RATE_RANGE.1);
        self.write(labels.set_params, &[0, 0, break_time, mab_time, rate])?;
        let mut info = self.info.lock().unwrap();
        info.break_time = break_time;
        info.mab_time = mab_time;
        info.rate = rate;
        Ok(())
    }

    fn labels(&self, port: u8) -> Result<PortLabels> {
        let state = self.shared.state.lock().unwrap();
        state
            .ports
            .get(port as usize)
            .map(|p| p.labels)
            .ok_or_else(|| Error::msg(format!("This interface has no DMX port {}", port + 1)))
    }

    fn busy_message(&self, port: u8, current: Direction) -> String {
        let ports = self.shared.state.lock().unwrap().ports.len();
        let what = match current {
            Direction::Output => "sending",
            _ => "receiving",
        };
        if ports == 1 {
            format!(
                "This interface is already {what} in another window. A DMX USB Pro cannot send and receive at the same time."
            )
        } else {
            format!(
                "DMX port {} of this interface is already {what} in another window.",
                port + 1
            )
        }
    }

    pub fn claim_output(self: &Arc<Self>, port: u8) -> Result<OutputClaim> {
        let labels = self.labels(port)?;
        {
            let mut state = self.shared.state.lock().unwrap();
            let current = state.ports[port as usize].direction;
            if current != Direction::Idle {
                drop(state);
                return Err(Error::Msg(self.busy_message(port, current)));
            }
            state.ports[port as usize].direction = Direction::Output;
        }
        Ok(OutputClaim {
            device: self.clone(),
            port,
            labels,
        })
    }

    pub fn claim_input(self: &Arc<Self>, port: u8, sink: Arc<dyn FrameSink>) -> Result<InputClaim> {
        let labels = self.labels(port)?;
        let Some(rx_on_change) = labels.rx_on_change else {
            return Err(Error::msg(format!(
                "DMX port {} of this interface is output only",
                port + 1
            )));
        };
        let (id, first) = {
            let mut state = self.shared.state.lock().unwrap();
            let current = state.ports[port as usize].direction;
            if current == Direction::Output {
                drop(state);
                return Err(Error::Msg(self.busy_message(port, current)));
            }
            let id = state.next_sink;
            state.next_sink += 1;
            let p = &mut state.ports[port as usize];
            p.direction = Direction::Input;
            p.sinks.push((id, sink));
            (id, p.sinks.len() == 1)
        };
        let claim = InputClaim {
            device: self.clone(),
            port,
            id,
        };
        if first {
            // Puts the port in receive mode, forwarding every frame.
            self.write(rx_on_change, &[0])?;
        }
        Ok(claim)
    }
}

impl Drop for EnttecDevice {
    fn drop(&mut self) {
        self.shared.alive.store(false, Ordering::Relaxed);
        if let Some(handle) = self.reader.lock().unwrap().take() {
            let _ = handle.join();
        }
    }
}

/// Exclusive right to send on one DMX port of a widget.
pub struct OutputClaim {
    device: Arc<EnttecDevice>,
    port: u8,
    labels: PortLabels,
}

impl OutputClaim {
    pub fn device(&self) -> &Arc<EnttecDevice> {
        &self.device
    }

    pub fn port(&self) -> u8 {
        self.port
    }

    /// Hands a frame to the widget, which repeats it at its own output rate.
    pub fn send(&self, start_code: u8, slots: &[u8]) -> Result<()> {
        // The widget wants at least 24 slots.
        let n = slots.len().clamp(24, crate::UNIVERSE_SIZE);
        let mut data = vec![0u8; n + 1];
        data[0] = start_code;
        let copied = slots.len().min(n);
        data[1..1 + copied].copy_from_slice(&slots[..copied]);
        self.device.write(self.labels.tx_dmx, &data)
    }
}

impl Drop for OutputClaim {
    fn drop(&mut self) {
        let stop_with_zeros = self.device.shared.state.lock().unwrap().stop_with_zeros;
        match self.labels.rx_on_change {
            // Any request other than "send DMX" makes a Pro stop its output.
            Some(label) if !stop_with_zeros => {
                let _ = self.device.write(label, &[0]);
            }
            // A widget with independent outputs keeps repeating its last
            // frame: leave the fixtures at zero rather than as they were.
            _ => {
                let _ = self.send(0, &[0; crate::UNIVERSE_SIZE]);
            }
        }
        let mut state = self.device.shared.state.lock().unwrap();
        state.ports[self.port as usize].direction = Direction::Idle;
    }
}

/// Subscription to the frames received on one DMX port of a widget.
pub struct InputClaim {
    device: Arc<EnttecDevice>,
    port: u8,
    id: u64,
}

impl InputClaim {
    pub fn device(&self) -> &Arc<EnttecDevice> {
        &self.device
    }
}

impl Drop for InputClaim {
    fn drop(&mut self) {
        let mut state = self.device.shared.state.lock().unwrap();
        let p = &mut state.ports[self.port as usize];
        p.sinks.retain(|(id, _)| *id != self.id);
        if p.sinks.is_empty() && p.direction == Direction::Input {
            p.direction = Direction::Idle;
        }
    }
}

/// A 16-bit id and a name, as in replies to the manufacturer and device
/// requests.
fn parse_id(reply: &[u8]) -> Option<(u16, String)> {
    if reply.len() < 2 {
        return None;
    }
    let id = u16::from_le_bytes([reply[0], reply[1]]);
    let text = &reply[2..];
    let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
    let name = String::from_utf8_lossy(&text[..end]).trim().to_string();
    Some((id, name))
}

struct Model {
    name: String,
    untested: bool,
    dual_output: bool,
}

impl Model {
    fn from_ids(
        maker: Option<(u16, String)>,
        device: Option<(u16, String)>,
        hardware_version: Option<u8>,
    ) -> Model {
        if hardware_version.is_some_and(|v| MK2_HARDWARE_VERSIONS.contains(&v)) {
            // Port 2 needs an API key from Enttec, which DMX Tester does not
            // have: only port 1 is used, with the standard Pro labels.
            return Model {
                name: "Enttec DMX USB Pro Mk2".into(),
                untested: true,
                dual_output: false,
            };
        }
        let device_name = device.as_ref().map(|(_, n)| n.as_str()).unwrap_or("");
        match (maker, &device) {
            (Some((DMXKING_ESTA_ID, _)), _) => {
                let id = device.as_ref().map(|(id, _)| *id);
                // The ultraDMX Pro (id 2) and its successors have two
                // outputs; the others are drop-in replacements for a Pro.
                let dual_output =
                    id == Some(DMXKING_ULTRA_PRO_ID) || device_name.to_lowercase().contains("pro");
                let name = if device_name.is_empty() {
                    if dual_output {
                        "ultraDMX Pro"
                    } else {
                        "USB interface"
                    }
                } else {
                    device_name
                };
                Model {
                    name: format!("DMXking {name}"),
                    untested: true,
                    dual_output,
                }
            }
            (Some((ENTTEC_ESTA_ID, _)), _) | (None, _) => Model {
                name: if device_name.is_empty() {
                    "Enttec DMX USB Pro or compatible".into()
                } else {
                    format!("Enttec {device_name}")
                },
                untested: false,
                dual_output: false,
            },
            (Some((_, maker_name)), _) => Model {
                name: format!("{maker_name} {device_name}").trim().to_string(),
                untested: true,
                dual_output: false,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_dmxking_models() {
        let maker = Some((DMXKING_ESTA_ID, "DMXking.com".to_string()));
        let pro = Model::from_ids(maker.clone(), parse_id(b"\x02\x00ultraDMX Pro\0"), None);
        assert_eq!(pro.name, "DMXking ultraDMX Pro");
        assert!(pro.dual_output && pro.untested);
        let micro = Model::from_ids(maker, parse_id(b"\x03\x00ultraDMX Micro\0"), None);
        assert_eq!(micro.name, "DMXking ultraDMX Micro");
        assert!(!micro.dual_output);
    }

    #[test]
    fn silent_widgets_are_standard_pros() {
        let model = Model::from_ids(None, None, None);
        assert!(!model.dual_output && !model.untested);
        // Version 1 is the original Pro.
        assert!(!Model::from_ids(None, None, Some(1)).untested);
    }

    #[test]
    fn recognises_the_mk2() {
        for version in MK2_HARDWARE_VERSIONS {
            let model = Model::from_ids(None, None, Some(version));
            assert_eq!(model.name, "Enttec DMX USB Pro Mk2");
            assert!(!model.dual_output && model.untested);
        }
    }

    #[test]
    fn frames_a_message() {
        assert_eq!(frame(6, &[0, 1, 2]), vec![0x7e, 6, 3, 0, 0, 1, 2, 0xe7]);
    }

    #[test]
    fn parser_handles_split_and_noisy_input() {
        let mut parser = Parser::default();
        let mut stream = vec![0x00, 0xff]; // noise before the first message
        stream.extend(frame(5, &[0, 0, 10, 20, 30]));
        stream.extend(frame(3, &[44, 1, 9, 1, 40]));
        let (a, b) = stream.split_at(6);
        assert!(parser.push(a).is_empty());
        let messages = parser.push(b);
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0], (5, vec![0, 0, 10, 20, 30]));
        assert_eq!(messages[1], (3, vec![44, 1, 9, 1, 40]));
    }

    #[test]
    fn parser_resyncs_after_a_bad_end_byte() {
        let mut parser = Parser::default();
        let mut stream = vec![0x7e, 5, 2, 0, 1, 2, 0x00]; // wrong end byte
        stream.extend(frame(5, &[0, 0, 7]));
        let messages = parser.push(&stream);
        assert_eq!(messages, vec![(5, vec![0, 0, 7])]);
    }
}
