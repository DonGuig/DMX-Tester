//! Tauri layer: window management and the commands the windows call. All DMX
//! work happens in `dmx-core`; sessions are keyed by the window that owns them.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use dmx_core::enttec::{self, SerialDevice};
use dmx_core::hub::Hub;
use dmx_core::input::{InputSession, InputSnapshot, InputSource};
use dmx_core::net::{self, NetInterface};
use dmx_core::output::{OutputConfig, OutputSession, OutputStatus};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State, WebviewUrl, WebviewWindowBuilder, Window, WindowEvent};

/// How often a window is sent fresh input data, at most.
const PUMP_INTERVAL: Duration = Duration::from_millis(16);
/// How often it is refreshed when nothing changes (keeps "time since last
/// frame" and signal-loss detection alive).
const IDLE_REFRESH: Duration = Duration::from_millis(200);

struct InputEntry {
    session: Arc<InputSession>,
    stop: Arc<AtomicBool>,
    pump: Option<JoinHandle<()>>,
}

impl Drop for InputEntry {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(pump) = self.pump.take() {
            let _ = pump.join();
        }
    }
}

#[derive(Default)]
struct AppState {
    hub: Hub,
    inputs: Mutex<HashMap<String, InputEntry>>,
    outputs: Mutex<HashMap<String, OutputSession>>,
    input_windows: AtomicU32,
    output_windows: AtomicU32,
}

impl AppState {
    fn close_window_sessions(&self, label: &str) {
        let input = self.inputs.lock().unwrap().remove(label);
        let output = self.outputs.lock().unwrap().remove(label);
        // Dropped outside the locks: stopping a session can take a moment.
        drop(input);
        drop(output);
    }
}

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[tauri::command]
async fn open_window(app: AppHandle, state: State<'_, AppState>, kind: String) -> Result<(), String> {
    let (counter, name, size) = match kind.as_str() {
        "input" => (&state.input_windows, "Input", (1180.0, 760.0)),
        "output" => (&state.output_windows, "Output", (1080.0, 760.0)),
        _ => return Err(format!("unknown window kind {kind}")),
    };
    let n = counter.fetch_add(1, Ordering::Relaxed) + 1;
    WebviewWindowBuilder::new(&app, format!("{kind}-{n}"), WebviewUrl::App(kind.clone().into()))
        .title(format!("DMX {name} {n}"))
        .inner_size(size.0, size.1)
        .min_inner_size(720.0, 480.0)
        .build()
        .map_err(text)?;
    Ok(())
}

#[tauri::command(async)]
fn list_serial_ports() -> Vec<SerialDevice> {
    enttec::list_ports()
}

#[tauri::command(async)]
fn list_interfaces() -> Vec<NetInterface> {
    net::interfaces()
}

#[tauri::command(async)]
fn input_open(
    window: Window,
    state: State<'_, AppState>,
    source: InputSource,
    channel: Channel<InputSnapshot>,
) -> Result<(), String> {
    let label = window.label().to_string();
    // Release the previous source first, so a USB interface can be reopened.
    let previous = state.inputs.lock().unwrap().remove(&label);
    drop(previous);

    let session = Arc::new(InputSession::open(&state.hub, source).map_err(text)?);
    let stop = Arc::new(AtomicBool::new(false));
    let pump = {
        let (session, stop) = (session.clone(), stop.clone());
        std::thread::Builder::new()
            .name(format!("pump-{label}"))
            .spawn(move || {
                let mut last_sent: Option<Instant> = None;
                while !stop.load(Ordering::Relaxed) {
                    let due = last_sent.is_none_or(|t| t.elapsed() >= IDLE_REFRESH);
                    if due || session.is_dirty() {
                        if channel.send(session.snapshot()).is_err() {
                            break;
                        }
                        last_sent = Some(Instant::now());
                    }
                    std::thread::sleep(PUMP_INTERVAL);
                }
            })
            .map_err(text)?
    };
    state.inputs.lock().unwrap().insert(
        label,
        InputEntry {
            session,
            stop,
            pump: Some(pump),
        },
    );
    Ok(())
}

#[tauri::command(async)]
fn input_close(window: Window, state: State<'_, AppState>) {
    let entry = state.inputs.lock().unwrap().remove(window.label());
    drop(entry);
}

fn with_input<T>(
    window: &Window,
    state: &AppState,
    f: impl FnOnce(&InputSession) -> T,
) -> Option<T> {
    let session = state
        .inputs
        .lock()
        .unwrap()
        .get(window.label())
        .map(|entry| entry.session.clone());
    session.map(|s| f(&s))
}

/// Sets the addresses recorded for the history view. Returns the generation
/// number that the matching samples will carry.
#[tauri::command]
fn input_set_watch(window: Window, state: State<'_, AppState>, addresses: Vec<u16>) -> Option<u32> {
    with_input(&window, &state, |s| s.set_watch(addresses))
}

#[tauri::command]
fn input_select_source(window: Window, state: State<'_, AppState>, id: Option<String>) {
    with_input(&window, &state, |s| s.select_source(id));
}

#[tauri::command]
fn input_reset_stats(window: Window, state: State<'_, AppState>) {
    with_input(&window, &state, |s| s.reset_stats());
}

/// Starts sending, or applies a changed configuration. Rate and similar
/// settings are applied without interrupting the stream.
#[tauri::command(async)]
fn output_open(
    window: Window,
    state: State<'_, AppState>,
    config: OutputConfig,
    values: Vec<u8>,
) -> Result<(), String> {
    let label = window.label().to_string();
    let previous = {
        let mut outputs = state.outputs.lock().unwrap();
        if let Some(session) = outputs.get(&label) {
            if session.try_update(&config) {
                return Ok(());
            }
        }
        outputs.remove(&label)
    };
    // Stop the old stream before starting the new one.
    drop(previous);
    let session = OutputSession::open(&state.hub, config, &values).map_err(text)?;
    state.outputs.lock().unwrap().insert(label, session);
    Ok(())
}

#[tauri::command(async)]
fn output_close(window: Window, state: State<'_, AppState>) {
    let session = state.outputs.lock().unwrap().remove(window.label());
    drop(session);
}

/// Sets slot values; `updates` holds (1-based address, value) pairs.
#[tauri::command]
fn output_set(window: Window, state: State<'_, AppState>, updates: Vec<(u16, u8)>) {
    if let Some(session) = state.outputs.lock().unwrap().get(window.label()) {
        session.set(&updates);
    }
}

#[tauri::command]
fn output_status(window: Window, state: State<'_, AppState>) -> Option<OutputStatus> {
    state
        .outputs
        .lock()
        .unwrap()
        .get(window.label())
        .map(|s| s.status())
}

/// Test hook, debug builds only: when `DMX_TESTER_AUTOMATION` names a file,
/// each line appended to it (`<window label><TAB><JavaScript>`) is run in
/// that window. Lets the real app be driven without mouse access.
#[cfg(debug_assertions)]
fn start_automation(app: AppHandle) {
    let Ok(path) = std::env::var("DMX_TESTER_AUTOMATION") else {
        return;
    };
    std::thread::spawn(move || {
        let mut done = 0;
        loop {
            std::thread::sleep(Duration::from_millis(100));
            let Ok(script) = std::fs::read_to_string(&path) else {
                continue;
            };
            let lines: Vec<&str> = script.lines().collect();
            for line in lines.iter().skip(done) {
                if let Some((label, js)) = line.split_once('\t') {
                    if let Some(window) = app.get_webview_window(label) {
                        let _ = window.eval(js);
                    }
                }
            }
            done = lines.len();
        }
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(AppState::default())
        .setup(|_app| {
            #[cfg(debug_assertions)]
            start_automation(_app.handle().clone());
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::Destroyed = event {
                window
                    .state::<AppState>()
                    .close_window_sessions(window.label());
            }
        })
        .invoke_handler(tauri::generate_handler![
            open_window,
            list_serial_ports,
            list_interfaces,
            input_open,
            input_close,
            input_set_watch,
            input_select_source,
            input_reset_stats,
            output_open,
            output_close,
            output_set,
            output_status,
        ])
        .run(tauri::generate_context!())
        .expect("error while running DMX Tester");
}
