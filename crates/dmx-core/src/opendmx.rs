//! Enttec Open DMX USB and its many clones: an FTDI USB serial chip wired
//! straight to a DMX line driver, with no processor of its own. The computer
//! makes every frame: it holds the line low for the break, releases it for
//! the mark after break, then sends the start code and slots at 250 kbit/s.
//!
//! Timing is only as good as the operating system and the USB link allow:
//! break and mark after break come out longer than asked (by up to about a
//! millisecond), which DMX512 permits. These interfaces cannot receive.

use std::io::Write;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use serialport::{DataBits, FlowControl, Parity, SerialPort, StopBits};

use crate::timing::Clock;
use crate::{Error, Result};

const BAUD: u32 = 250_000;
/// One slot on the wire: start bit, 8 data bits, 2 stop bits at 4 µs each.
const SLOT_TIME: Duration = Duration::from_micros(44);
/// Allowance for the last bytes still in the USB chip when the driver
/// reports the write done.
const DRAIN_MARGIN: Duration = Duration::from_millis(1);

/// Accepted break and mark-after-break times, in µs. The lower bounds are the
/// DMX512 minimums.
pub const BREAK_RANGE_US: (u16, u16) = (92, 1355);
pub const MAB_RANGE_US: (u16, u16) = (12, 1355);

pub struct OpenDmxPort {
    port: Box<dyn SerialPort>,
    clock: Clock,
}

impl OpenDmxPort {
    pub fn open(name: &str) -> Result<Self> {
        let port = serialport::new(name, BAUD)
            .data_bits(DataBits::Eight)
            .parity(Parity::None)
            .stop_bits(StopBits::Two)
            .flow_control(FlowControl::None)
            .timeout(Duration::from_millis(500))
            .open()
            .map_err(|e| Error::msg(format!("Cannot open {name}: {e}")))?;
        port.clear_break()?;
        Ok(OpenDmxPort {
            port,
            clock: Clock::default(),
        })
    }

    /// Sends one complete frame and returns once it has left the interface.
    pub fn send_frame(
        &mut self,
        start_code: u8,
        slots: &[u8],
        break_us: u16,
        mab_us: u16,
        running: &AtomicBool,
    ) -> Result<()> {
        let break_time = micros(break_us, BREAK_RANGE_US);
        let mab_time = micros(mab_us, MAB_RANGE_US);
        let mut data = Vec::with_capacity(slots.len() + 1);
        data.push(start_code);
        data.extend_from_slice(&slots[..slots.len().min(crate::UNIVERSE_SIZE)]);

        self.port.set_break()?;
        let at = Instant::now();
        self.clock.sleep_until(at + break_time, running);
        self.port.clear_break()?;
        let at = Instant::now();
        self.clock.sleep_until(at + mab_time, running);

        let at = Instant::now();
        self.port.write_all(&data)?;
        // Waits for the driver's buffer to empty, on the systems that can.
        self.port.flush()?;
        // The next break must not cut into the end of this frame, which may
        // still be in the chip: wait for the time the bytes take on the wire.
        let on_wire = SLOT_TIME * data.len() as u32 + DRAIN_MARGIN;
        self.clock.sleep_until(at + on_wire, running);
        Ok(())
    }
}

fn micros(value: u16, range: (u16, u16)) -> Duration {
    Duration::from_micros(value.clamp(range.0, range.1) as u64)
}
