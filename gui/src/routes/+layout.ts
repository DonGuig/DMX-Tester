// The app runs in Tauri's webview, with no server: every route is built as a
// static shell (so /input and /output exist as files) and rendered client-side.
export const ssr = false;
export const prerender = true;
