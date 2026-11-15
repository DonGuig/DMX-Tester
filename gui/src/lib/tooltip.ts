/**
 * Svelte action showing `text` in a tooltip shortly after the pointer rests
 * on the element. Unlike the system tooltip (the `title` attribute), its delay
 * is short and it is styled like the rest of the app.
 *
 *   <span use:tooltip={"Explanation"}>Name</span>
 */
const DELAY_MS = 150;
const GAP = 6;

export function tooltip(node: HTMLElement, text: string) {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let tip: HTMLDivElement | null = null;

  function show() {
    tip = document.createElement("div");
    tip.className = "tooltip";
    tip.setAttribute("role", "tooltip");
    tip.textContent = text;
    document.body.appendChild(tip);

    // Below the element, or above it if there is no room; kept on screen.
    const r = node.getBoundingClientRect();
    const t = tip.getBoundingClientRect();
    let top = r.bottom + GAP;
    if (top + t.height > window.innerHeight - GAP) top = r.top - GAP - t.height;
    const left = Math.min(Math.max(GAP, r.left), window.innerWidth - GAP - t.width);
    tip.style.top = `${Math.max(GAP, top)}px`;
    tip.style.left = `${left}px`;
  }

  function enter() {
    clearTimeout(timer);
    timer = setTimeout(show, DELAY_MS);
  }

  function leave() {
    clearTimeout(timer);
    tip?.remove();
    tip = null;
  }

  node.addEventListener("pointerenter", enter);
  node.addEventListener("pointerleave", leave);
  node.addEventListener("pointerdown", leave);

  return {
    update(next: string) {
      text = next;
      if (tip) tip.textContent = next;
    },
    destroy() {
      leave();
      node.removeEventListener("pointerenter", enter);
      node.removeEventListener("pointerleave", leave);
      node.removeEventListener("pointerdown", leave);
    },
  };
}
