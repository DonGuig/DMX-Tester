//! End-to-end checks over the loopback interface: an output session feeding
//! an input session, on ports that real show traffic never uses.

use std::net::Ipv4Addr;
use std::time::Duration;

use dmx_core::hub::Hub;
use dmx_core::input::{InputSession, InputSource};
use dmx_core::output::{OutputConfig, OutputSession, OutputTarget, Waves};

fn ramp() -> Vec<u8> {
    (0..512).map(|i| (i % 256) as u8).collect()
}

fn sacn_target(universe: u16, priority: u8, name: &str) -> OutputTarget {
    OutputTarget::Sacn {
        universe,
        nic: None,
        destination: Some(Ipv4Addr::LOCALHOST),
        priority,
        source_name: name.into(),
        preview: false,
    }
}

#[test]
fn sacn_loopback_carries_values_and_rate() {
    let hub = Hub::with_ports(45568, 46454);
    let input = InputSession::open(
        &hub,
        InputSource::Sacn {
            universe: 7,
            nic: None,
        },
    )
    .unwrap();
    let output = OutputSession::open(
        &hub,
        OutputConfig {
            target: sacn_target(7, 100, "loopback test"),
            rate_hz: 40.0,
            slots: 512,
        },
        &ramp(),
    )
    .unwrap();

    std::thread::sleep(Duration::from_millis(1500));
    let snap = input.snapshot();
    assert!(snap.active);
    assert_eq!(snap.values, ramp());
    assert_eq!(snap.slot_count, 512);
    assert_eq!(snap.sequence_errors, 0);
    assert!(
        (snap.rate.fps - 40.0).abs() < 3.0,
        "measured {} Hz",
        snap.rate.fps
    );
    assert!(snap.details.iter().any(|d| d.value == "loopback test"));
    assert!((output.status().rate.fps - 40.0).abs() < 3.0);

    // Values changed on the fly reach the input.
    output.set(&[(1, 200), (512, 17)]);
    std::thread::sleep(Duration::from_millis(200));
    let snap = input.snapshot();
    assert_eq!(snap.values[0], 200);
    assert_eq!(snap.values[511], 17);

    // Closing the output ends the stream at once (stream-terminated packets).
    drop(output);
    std::thread::sleep(Duration::from_millis(200));
    let snap = input.snapshot();
    assert!(!snap.active);
    assert!(snap.sources.is_empty());
}

#[test]
fn two_outputs_run_at_their_own_rates() {
    let hub = Hub::with_ports(45569, 46455);
    let slow_in = InputSession::open(
        &hub,
        InputSource::Sacn {
            universe: 1,
            nic: None,
        },
    )
    .unwrap();
    let fast_in = InputSession::open(
        &hub,
        InputSource::Sacn {
            universe: 2,
            nic: None,
        },
    )
    .unwrap();
    let _slow = OutputSession::open(
        &hub,
        OutputConfig {
            target: sacn_target(1, 100, "slow"),
            rate_hz: 10.0,
            slots: 512,
        },
        &[],
    )
    .unwrap();
    let _fast = OutputSession::open(
        &hub,
        OutputConfig {
            target: sacn_target(2, 100, "fast"),
            rate_hz: 44.0,
            slots: 512,
        },
        &[],
    )
    .unwrap();

    std::thread::sleep(Duration::from_millis(2000));
    let slow = slow_in.snapshot().rate.fps;
    let fast = fast_in.snapshot().rate.fps;
    assert!(
        (slow - 10.0).abs() < 1.5,
        "slow output measured at {slow} Hz"
    );
    assert!(
        (fast - 44.0).abs() < 3.0,
        "fast output measured at {fast} Hz"
    );
}

#[test]
fn sacn_highest_priority_source_is_displayed() {
    let hub = Hub::with_ports(45570, 46456);
    let input = InputSession::open(
        &hub,
        InputSource::Sacn {
            universe: 3,
            nic: None,
        },
    )
    .unwrap();
    let _low = OutputSession::open(
        &hub,
        OutputConfig {
            target: sacn_target(3, 50, "low"),
            rate_hz: 30.0,
            slots: 512,
        },
        &[10; 512],
    )
    .unwrap();
    let _high = OutputSession::open(
        &hub,
        OutputConfig {
            target: sacn_target(3, 150, "high"),
            rate_hz: 30.0,
            slots: 512,
        },
        &[20; 512],
    )
    .unwrap();

    std::thread::sleep(Duration::from_millis(500));
    let snap = input.snapshot();
    assert_eq!(snap.sources.len(), 2);
    assert_eq!(snap.values[0], 20);
    assert!(_low.status().conflict && _high.status().conflict);

    // The user can still pick the other one.
    let low_id = snap
        .sources
        .iter()
        .find(|s| s.label.starts_with("low"))
        .unwrap()
        .id
        .clone();
    input.select_source(Some(low_id));
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(input.snapshot().values[0], 10);
}

#[test]
fn artnet_loopback_and_history() {
    let hub = Hub::with_ports(45571, 46457);
    let input = InputSession::open(
        &hub,
        InputSource::ArtNet {
            port_address: 0x0123,
        },
    )
    .unwrap();
    let other = InputSession::open(
        &hub,
        InputSource::ArtNet {
            port_address: 0x0124,
        },
    )
    .unwrap();
    input.set_watch(vec![2, 512]);
    let output = OutputSession::open(
        &hub,
        OutputConfig {
            target: OutputTarget::ArtNet {
                port_address: 0x0123,
                nic: None,
                destination: Some(Ipv4Addr::LOCALHOST),
            },
            rate_hz: 25.0,
            slots: 512,
        },
        &ramp(),
    )
    .unwrap();

    std::thread::sleep(Duration::from_millis(1500));
    let snap = input.snapshot();
    assert!(snap.active);
    assert_eq!(snap.values, ramp());
    assert_eq!(snap.sequence_errors, 0);
    assert!(
        (snap.rate.fps - 25.0).abs() < 2.5,
        "measured {} Hz",
        snap.rate.fps
    );
    assert!(snap.history.len() > 20);
    assert_eq!(snap.history[0].v, vec![1, 255]);
    // A different universe sees nothing.
    assert!(!other.snapshot().active);

    // Live rate change, without reopening.
    let mut config = output.config();
    config.rate_hz = 5.0;
    assert!(output.try_update(&config));
    std::thread::sleep(Duration::from_millis(2500));
    let fps = input.snapshot().rate.fps;
    assert!(
        (fps - 5.0).abs() < 1.0,
        "measured {fps} Hz after the change"
    );
}

#[test]
fn sine_waves_reach_the_input() {
    let hub = Hub::with_ports(45574, 46460);
    let input = InputSession::open(
        &hub,
        InputSource::Sacn {
            universe: 9,
            nic: None,
        },
    )
    .unwrap();
    let output = OutputSession::open(
        &hub,
        OutputConfig {
            target: sacn_target(9, 100, "waves"),
            rate_hz: 40.0,
            slots: 512,
        },
        &[],
    )
    .unwrap();
    output.set_waves(&Waves {
        low: 0,
        high: 255,
        period_s: 1.0,
        channels: vec![(5, 0.0)],
    });

    // Sampled over one period, the address sweeps most of the range.
    let mut seen = Vec::new();
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(50));
        seen.push(input.snapshot().values[4]);
    }
    let (min, max) = (*seen.iter().min().unwrap(), *seen.iter().max().unwrap());
    assert!(min < 30 && max > 225, "address 5 went through {seen:?}");
    assert!(input.snapshot().values[5] == 0);

    // The session reports the frames it sends, waves included.
    let mut reported = Vec::new();
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(50));
        reported.push(output.frame()[4]);
    }
    let (min, max) = (
        *reported.iter().min().unwrap(),
        *reported.iter().max().unwrap(),
    );
    assert!(min < 30 && max > 225, "frames reported {reported:?}");
}
