/** A drop-down and right-click menu. */
import {
  KeyboardEvent as ReactKeyboardEvent,
  ReactNode,
  RefObject,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { LucideIcon } from "lucide-react";

export type MenuItem = { label: string; icon?: LucideIcon; danger?: boolean; run: () => void };

export function Menu({
  label,
  className,
  children,
  items,
}: {
  label: string;
  className?: string;
  children: ReactNode;
  items: MenuItem[];
}) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLDivElement>(null);

  // Placed against the window, so a scrolling column can never cut it off.
  useLayoutEffect(() => {
    const menu = list.current;
    const button = root.current?.firstElementChild;
    if (!open || !menu || !button) return;
    const anchor = button.getBoundingClientRect();
    const { offsetWidth: width, offsetHeight: height } = menu;
    const left = anchor.left + width > window.innerWidth - 8 ? anchor.right - width : anchor.left;
    const below = anchor.bottom + 4;
    const top = below + height > window.innerHeight - 8 ? anchor.top - height - 4 : below;
    menu.style.left = `${Math.max(8, left)}px`;
    menu.style.top = `${Math.max(8, top)}px`;
    menu.querySelector("button")?.focus();
  }, [open]);

  // Closed from the keyboard, focus returns to the button rather than being lost.
  useDismiss(open, root, () => {
    if (list.current?.contains(document.activeElement)) root.current?.querySelector("button")?.focus();
    setOpen(false);
  });

  // Focus goes back to the button first, so a dialog the item opens returns it there.
  const picked = () => {
    root.current?.querySelector("button")?.focus();
    setOpen(false);
  };

  return (
    <div
      className="menu-root"
      ref={root}
      // Tabbing past the menu closes it. A click that focuses nothing has no target.
      onBlur={(e) => {
        if (e.relatedTarget && !e.currentTarget.contains(e.relatedTarget)) setOpen(false);
      }}
    >
      <button
        type="button"
        className={className ?? "icon-button"}
        aria-label={label}
        title={label}
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        {children}
      </button>
      {open && (
        <div className="menu" role="menu" ref={list} onKeyDown={arrows}>
          <Items items={items} onPick={picked} />
        </div>
      )}
    </div>
  );
}

/** Up, Down, Home and End move between the items of a menu. */
function arrows(event: ReactKeyboardEvent<HTMLElement>) {
  const items = [...event.currentTarget.querySelectorAll("button")];
  const at = items.indexOf(document.activeElement as HTMLButtonElement);
  const next = {
    ArrowDown: (at + 1) % items.length,
    ArrowUp: (at - 1 + items.length) % items.length,
    Home: 0,
    End: items.length - 1,
  }[event.key];
  if (next === undefined) return;
  event.preventDefault();
  items[next]?.focus();
}

function Items({ items, onPick }: { items: MenuItem[]; onPick: () => void }) {
  return items.map(({ label, icon: Icon, danger, run }) => (
    <button
      key={label}
      type="button"
      role="menuitem"
      className={danger ? "menu-item danger-text" : "menu-item"}
      onClick={() => {
        onPick();
        run();
      }}
    >
      {Icon && <Icon size={15} />}
      <span>{label}</span>
    </button>
  ));
}

/** Closes a menu on a click elsewhere or Escape, which a dialog around it must not also get. */
function useDismiss(open: boolean, root: RefObject<HTMLElement | null>, close: () => void) {
  const latest = useRef(close);
  latest.current = close;
  useEffect(() => {
    if (!open) return;
    const outside = (event: Event) => {
      if (!root.current?.contains(event.target as Node)) latest.current();
    };
    const escape = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      latest.current();
    };
    const moved = () => latest.current();
    window.addEventListener("mousedown", outside);
    window.addEventListener("keydown", escape, true);
    window.addEventListener("resize", moved);
    window.addEventListener("wheel", outside);
    return () => {
      window.removeEventListener("mousedown", outside);
      window.removeEventListener("keydown", escape, true);
      window.removeEventListener("resize", moved);
      window.removeEventListener("wheel", outside);
    };
  }, [open]);
}

export type MenuAt = { x: number; y: number; items: MenuItem[] };

/** A menu opened where the pointer is, as a right click does. */
export function PointMenu({ at, onClose }: { at: MenuAt; onClose: () => void }) {
  const list = useRef<HTMLDivElement>(null);
  const before = useRef(document.activeElement);
  // Focus goes back first, so a dialog the item opens returns it there too.
  const close = () => {
    const { current: menu } = list;
    if (menu?.contains(document.activeElement) && before.current instanceof HTMLElement)
      before.current.focus();
    onClose();
  };
  useDismiss(true, list, close);
  useLayoutEffect(() => {
    const menu = list.current;
    if (!menu) return;
    menu.style.left = `${Math.max(8, Math.min(at.x, window.innerWidth - menu.offsetWidth - 8))}px`;
    menu.style.top = `${Math.max(8, Math.min(at.y, window.innerHeight - menu.offsetHeight - 8))}px`;
    menu.querySelector("button")?.focus();
  }, [at]);
  return (
    <div className="menu" role="menu" ref={list} onKeyDown={arrows}>
      <Items items={at.items} onPick={close} />
    </div>
  );
}
