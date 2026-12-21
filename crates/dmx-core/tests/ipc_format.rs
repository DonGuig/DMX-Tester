//! The JSON exchanged with the windows. These strings are what the Svelte
//! side really sends and expects (see gui/src/lib/ipc.ts).

use dmx_core::hub::Hub;
use dmx_core::input::{InputSession, InputSource};
use dmx_core::output::{OutputConfig, OutputTarget, Waves};

#[test]
fn input_sources_sent_by_the_ui_are_understood() {
    let sacn: InputSource =
        serde_json::from_str(r#"{"type":"sacn","universe":1,"nic":null}"#).unwrap();
    assert_eq!(
        sacn,
        InputSource::Sacn {
            universe: 1,
            nic: None
        }
    );
    let sacn: InputSource =
        serde_json::from_str(r#"{"type":"sacn","universe":12,"nic":"192.168.1.20"}"#).unwrap();
    assert_eq!(
        sacn,
        InputSource::Sacn {
            universe: 12,
            nic: Some([192, 168, 1, 20].into())
        }
    );
    let artnet: InputSource =
        serde_json::from_str(r#"{"type":"artNet","portAddress":291}"#).unwrap();
    assert_eq!(artnet, InputSource::ArtNet { port_address: 291 });
    let enttec: InputSource =
        serde_json::from_str(r#"{"type":"enttec","port":"/dev/cu.usbserial-EN1","dmxPort":0}"#)
            .unwrap();
    assert_eq!(
        enttec,
        InputSource::Enttec {
            port: "/dev/cu.usbserial-EN1".into(),
            dmx_port: 0
        }
    );
}

#[test]
fn output_configs_sent_by_the_ui_are_understood() {
    let config: OutputConfig = serde_json::from_str(
        r#"{"target":{"type":"sacn","universe":1,"nic":null,"destination":null,"priority":100,"sourceName":"DMX Tester","preview":false},"rateHz":40,"slots":512}"#,
    )
    .unwrap();
    assert_eq!(config.rate_hz, 40.0);
    assert!(matches!(
        config.target,
        OutputTarget::Sacn { priority: 100, .. }
    ));

    let config: OutputConfig = serde_json::from_str(
        r#"{"target":{"type":"artNet","portAddress":3,"nic":"10.0.0.2","destination":"10.0.0.50"},"rateHz":25.5,"slots":24}"#,
    )
    .unwrap();
    assert!(matches!(
        config.target,
        OutputTarget::ArtNet {
            port_address: 3,
            ..
        }
    ));

    let config: OutputConfig = serde_json::from_str(
        r#"{"target":{"type":"enttec","port":"COM3","dmxPort":0,"breakTime":17,"mabTime":2},"rateHz":40,"slots":512}"#,
    )
    .unwrap();
    assert!(matches!(
        config.target,
        OutputTarget::Enttec {
            break_time: 17,
            mab_time: 2,
            ..
        }
    ));

    // (address, value) pairs of `output_set`.
    let updates: Vec<(u16, u8)> = serde_json::from_str("[[84,90],[512,255]]").unwrap();
    assert_eq!(updates, vec![(84, 90), (512, 255)]);

    // Sine waves of `output_open` and `output_waves`.
    let waves: Waves =
        serde_json::from_str(r#"{"low":0,"high":255,"periodS":2,"channels":[[1,0.5],[12,0]]}"#)
            .unwrap();
    assert_eq!(waves.period_s, 2.0);
    assert_eq!(waves.channels, vec![(1, 0.5), (12, 0.0)]);
}

#[test]
fn snapshots_use_the_field_names_the_ui_reads() {
    let hub = Hub::with_ports(45572, 46458);
    let input = InputSession::open(&hub, InputSource::ArtNet { port_address: 1 }).unwrap();
    let json = serde_json::to_value(input.snapshot()).unwrap();
    for key in [
        "values",
        "slotCount",
        "active",
        "now",
        "sources",
        "selected",
        "rate",
        "sequenceErrors",
        "startCode",
        "alternateStartCodes",
        "details",
        "history",
        "watchGeneration",
        "error",
    ] {
        assert!(json.get(key).is_some(), "missing {key}");
    }
    for key in [
        "frames",
        "fps",
        "fpsAvg",
        "periodMs",
        "periodMinMs",
        "periodMaxMs",
        "jitterMs",
        "lastFrameAgeMs",
    ] {
        assert!(json["rate"].get(key).is_some(), "missing rate.{key}");
    }
    assert_eq!(json["values"].as_array().unwrap().len(), 512);
}
