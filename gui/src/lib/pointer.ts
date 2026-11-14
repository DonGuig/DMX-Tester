/**
 * Keeps a drag attached to `element` even when the pointer leaves it. Capture
 * can be refused (for instance for events that do not come from a real
 * pointer); the gesture then simply works without it.
 */
export function capture(element: Element, e: PointerEvent) {
  try {
    element.setPointerCapture(e.pointerId);
  } catch {
    // No active pointer with this id.
  }
}
