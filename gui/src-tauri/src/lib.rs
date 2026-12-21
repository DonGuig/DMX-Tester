//! Tauri layer: window management and the commands the windows call. All DMX
//! work happens in `dmx-core`; sessions are keyed by the window that owns them.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use dmx_core::drivers::{self, DriverIssue};
use dmx_core::enttec::{self, EnttecInfo, SerialDevice};
use dmx_core::hub::Hub;
use dmx_core::input::{InputSession, InputSnapshot, InputSource};
use dmx_core::net::{self, NetInterface};
use dmx_core::output::{OutputConfig, OutputSession, OutputStatus, Waves};
use tauri::ipc::Channel;
use tauri::{
    AppHandle, Manager, RunEvent, State, WebviewUrl, WebviewWindowBuilder, Window, WindowEvent,
};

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
    /// Label of the window destroyed most recently.
    last_closed: Mutex<String>,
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
async fn open_window(
    app: AppHandle,
    window: Window,
    state: State<'_, AppState>,
    kind: String,
) -> Result<(), String> {
    let (counter, name, size) = match kind.as_str() {
        "input" => (&state.input_windows, "Input", (1180.0, 760.0)),
        "output" => (&state.output_windows, "Output", (1080.0, 760.0)),
        _ => return Err(format!("unknown window kind {kind}")),
    };
    let n = counter.fetch_add(1, Ordering::Relaxed) + 1;
    WebviewWindowBuilder::new(
        &app,
        format!("{kind}-{n}"),
        WebviewUrl::App(kind.clone().into()),
    )
    .title(format!("DMX {name} {n}"))
    .inner_size(size.0, size.1)
    .min_inner_size(720.0, 480.0)
    .build()
    .map_err(text)?;
    // The launcher has done its job once a first window is open. New windows
    // can then be opened from the menu in any window's top strip.
    if window.label() == LAUNCHER {
        window.close().map_err(text)?;
    }
    Ok(())
}

/// Opens the Third-Party Licenses window, or brings it forward if it is open.
#[tauri::command]
fn open_licenses(app: AppHandle) -> Result<(), String> {
    show_licenses(&app).map_err(text)
}

const LICENSES: &str = "licenses";

fn show_licenses(app: &AppHandle) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window(LICENSES) {
        return window.set_focus();
    }
    WebviewWindowBuilder::new(app, LICENSES, WebviewUrl::App(LICENSES.into()))
        .title("Third-Party Licenses")
        .inner_size(760.0, 720.0)
        .min_inner_size(480.0, 360.0)
        .build()?;
    Ok(())
}

/// The standard menu, plus a Third-Party Licenses item under About in the app
/// menu. macOS only: on Windows and Linux a menu would add a menu bar to every
/// window, so the item is only in the menu of each window's top strip.
#[cfg(target_os = "macos")]
fn app_menu(app: &AppHandle) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{Menu, MenuItem, MenuItemKind};
    let menu = Menu::default(app)?;
    if let Some(MenuItemKind::Submenu(app_submenu)) = menu.items()?.into_iter().next() {
        let item = MenuItem::with_id(app, LICENSES, "Third-Party Licenses…", true, None::<&str>)?;
        app_submenu.insert(&item, 1)?;
    }
    Ok(menu)
}

#[tauri::command(async)]
fn list_serial_ports() -> Vec<SerialDevice> {
    enttec::list_ports()
}

/// USB DMX interfaces that are plugged in but missing from the port list
/// because of their driver (Windows only).
#[tauri::command(async)]
fn usb_driver_issues() -> Vec<DriverIssue> {
    drivers::driver_issues()
}

/// Identifies the DMX USB Pro (or compatible) on `port`: model and number of
/// DMX ports. Leaves an interface that another window uses undisturbed.
#[tauri::command(async)]
fn usb_device_info(state: State<'_, AppState>, port: String) -> Result<EnttecInfo, String> {
    state
        .hub
        .enttec(&port)
        .map(|device| device.info())
        .map_err(text)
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
    waves: Option<Waves>,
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
    let waves = waves.unwrap_or_default();
    let session =
        OutputSession::open_with_waves(&state.hub, config, &values, &waves).map_err(text)?;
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

/// Replaces the sine waves the output generates.
#[tauri::command]
fn output_waves(window: Window, state: State<'_, AppState>, waves: Waves) {
    if let Some(session) = state.outputs.lock().unwrap().get(window.label()) {
        session.set_waves(&waves);
    }
}

/// Values of the last frame the window's output sent.
#[tauri::command]
fn output_frame(window: Window, state: State<'_, AppState>) -> Option<Vec<u8>> {
    state
        .outputs
        .lock()
        .unwrap()
        .get(window.label())
        .map(|s| s.frame().to_vec())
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
    let builder = tauri::Builder::default();
    #[cfg(target_os = "macos")]
    let builder = builder.menu(app_menu).on_menu_event(|app, event| {
        if event.id() == LICENSES {
            if let Err(e) = show_licenses(app) {
                eprintln!("cannot open the licenses window: {e}");
            }
        }
    });
    builder
        .manage(AppState::default())
        .setup(|_app| {
            #[cfg(debug_assertions)]
            start_automation(_app.handle().clone());
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::Destroyed = event {
                let state = window.state::<AppState>();
                *state.last_closed.lock().unwrap() = window.label().to_string();
                state.close_window_sessions(window.label());
            }
        })
        .invoke_handler(tauri::generate_handler![
            open_window,
            open_licenses,
            list_serial_ports,
            usb_driver_issues,
            usb_device_info,
            list_interfaces,
            input_open,
            input_close,
            input_set_watch,
            input_select_source,
            input_reset_stats,
            output_open,
            output_close,
            output_set,
            output_waves,
            output_frame,
            output_status,
        ])
        .build(tauri::generate_context!())
        .expect("error while building DMX Tester")
        .run(|app, event| {
            // Sent without an exit code only when the last window has closed;
            // quitting from the menu (Cmd+Q) does not go through here.
            if let RunEvent::ExitRequested {
                code: None, api, ..
            } = event
            {
                // Closing the launcher itself still quits, otherwise there would
                // be no way out on Windows and Linux.
                if *app.state::<AppState>().last_closed.lock().unwrap() != LAUNCHER {
                    api.prevent_exit();
                    open_launcher(app);
                }
            }
        });
}

const LAUNCHER: &str = "main";

/// Shows the launcher again, as configured in tauri.conf.json.
fn open_launcher(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(LAUNCHER) {
        let _ = window.set_focus();
        return;
    }
    let Some(config) = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == LAUNCHER)
    else {
        return;
    };
    if let Err(e) = WebviewWindowBuilder::from_config(app, config).and_then(|b| b.build()) {
        eprintln!("cannot reopen the launcher: {e}");
    }
}
