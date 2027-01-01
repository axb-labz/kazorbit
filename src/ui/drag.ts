import { PointerEvent as Press, useEffect, useRef, useState } from "react";
import { isMac } from "./platform";

export const COPY_KEY = isMac ? "Alt" : "Control";

export type Dragged = { projectId: string; name: string; from: string };
/** `over` is the `data-drop` value under the pointer; `copy` means Ctrl (Option on a Mac) is held. */
export type Drag = Dragged & { x: number; y: number; over: string | null; copy: boolean };

/**
 * Dragging a row onto a `[data-drop]` element. Built on pointer events, because
 * Tauri's own file-drop handling can swallow the browser's drag and drop.
 */
export function useRowDrag(onDrop: (drag: Drag, to: string) => void) {
  const [press, setPress] = useState<(Dragged & { x: number; y: number; list: HTMLElement }) | null>(null);
  const [drag, setDrag] = useState<Drag | null>(null);
  // Set while the click that ends a drag is on its way, so the row is not also opened.
  const swallow = useRef(false);
  const drop = useRef(onDrop);
  drop.current = onDrop;

  useEffect(() => {
    if (!press) return;
    const { projectId, name, from, list } = press;
    let current: Drag | null = null;
    let cancelled = false;
    let frame = 0;
    const dropAt = (x: number, y: number) =>
      document.elementFromPoint(x, y)?.closest<HTMLElement>("[data-drop]")?.dataset.drop ?? null;
    const show = (x: number, y: number, copy: boolean) => {
      current = { projectId, name, from, x, y, copy, over: dropAt(x, y) };
      setDrag(current);
    };
    // Keeps a long list moving while the pointer rests near its top or bottom.
    const scroll = () => {
      if (current) {
        const box = list.getBoundingClientRect();
        const step = current.y < box.top + 40 ? -8 : current.y > box.bottom - 40 ? 8 : 0;
        const before = list.scrollTop;
        list.scrollTop += step;
        if (list.scrollTop !== before) show(current.x, current.y, current.copy);
      }
      frame = requestAnimationFrame(scroll);
    };
    const end = () => {
      setPress(null);
      setDrag(null);
    };
    const finish = () => {
      if (current || cancelled) {
        swallow.current = true;
        window.setTimeout(() => (swallow.current = false));
      }
      end();
    };
    const move = (event: PointerEvent) => {
      // The button was released somewhere that never told us.
      if (!(event.buttons & 1)) return end();
      if (cancelled) return;
      if (!current && Math.hypot(event.clientX - press.x, event.clientY - press.y) < 6) return;
      show(event.clientX, event.clientY, isMac ? event.altKey : event.ctrlKey);
    };
    const up = () => {
      const done = current;
      finish();
      if (done?.over) drop.current(done, done.over);
    };
    const key = (event: KeyboardEvent) => {
      if (event.key === "Escape" && current) {
        cancelled = true;
        current = null;
        setDrag(null);
      } else if (event.key === COPY_KEY && current) {
        show(current.x, current.y, event.type === "keydown");
      }
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", end);
    window.addEventListener("blur", end);
    window.addEventListener("keydown", key);
    window.addEventListener("keyup", key);
    frame = requestAnimationFrame(scroll);
    return () => {
      cancelAnimationFrame(frame);
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", end);
      window.removeEventListener("blur", end);
      window.removeEventListener("keydown", key);
      window.removeEventListener("keyup", key);
    };
  }, [press]);

  const active = drag !== null;
  useEffect(() => {
    if (!active) return;
    document.body.classList.add("dragging");
    return () => document.body.classList.remove("dragging");
  }, [active]);

  return {
    drag,
    /** Spread onto the row that can be picked up, inside the scrolling `aside`. */
    grab: (item: Dragged) => ({
      onPointerDown: (event: Press<HTMLElement>) => {
        const list = event.currentTarget.closest("aside");
        if (event.button === 0 && list) setPress({ ...item, x: event.clientX, y: event.clientY, list });
      },
    }),
    swallowsClick: () => swallow.current,
  };
}
