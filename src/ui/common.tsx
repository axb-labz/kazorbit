/** Dialogs, notices and the small pieces every screen uses. */
import {
  KeyboardEvent as ReactKeyboardEvent,
  ReactNode,
  createContext,
  useContext,
  useEffect,
  useRef,
  useState,
} from "react";
import { CircleAlert, CircleCheck, CircleDashed, CircleX, LucideIcon, TriangleAlert, X } from "lucide-react";
import { errorText } from "./api";
import { initials } from "./format";
import { openToolkit } from "./toolkit/store";

export { Logo } from "./Logo";

export const Tile = ({ name, large = false }: { name: string; large?: boolean }) => (
  <span className={large ? "tile tile-large" : "tile"} aria-hidden>
    {initials(name)}
  </span>
);

export type Tone = "good" | "warn" | "bad" | "idle" | "busy";
export const Dot = ({ tone }: { tone: Tone }) => <span className={`dot dot-${tone}`} aria-hidden />;

export function StateIcon({ tone, size = 20 }: { tone: Tone; size?: number }) {
  const Icon = {
    good: CircleCheck,
    warn: TriangleAlert,
    bad: CircleX,
    idle: CircleDashed,
    busy: CircleAlert,
  }[tone];
  return <Icon size={size} className={`tone-${tone}`} aria-hidden />;
}

const openModals: object[] = [];

export function Modal({
  title,
  onClose,
  children,
  wide = false,
  flush = false,
  sticky = false,
}: {
  title: string;
  onClose: () => void;
  children: ReactNode;
  wide?: boolean;
  /** The content fills the dialog and scrolls by itself. */
  flush?: boolean;
  /** A click beside the dialog does not close it. */
  sticky?: boolean;
}) {
  const panel = useRef<HTMLDivElement>(null);
  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    // Focus must move into the dialog even when it has nothing to fill in.
    (
      panel.current?.querySelector<HTMLElement>("input, select, textarea, .modal-body button") ??
      panel.current?.querySelector<HTMLElement>("header button")
    )?.focus();
    const layer = {};
    openModals.push(layer);
    const onKey = (event: KeyboardEvent) => {
      if (openModals[openModals.length - 1] !== layer) return;
      if (event.key === "Escape") {
        event.preventDefault();
        close.current();
      }
      if (event.key !== "Tab" || !panel.current) return;
      const items = [
        ...panel.current.querySelectorAll<HTMLElement>(
          "button, input, select, textarea, a[href], [tabindex='0']",
        ),
      ].filter((item) => !item.hasAttribute("disabled"));
      const first = items[0];
      const last = items[items.length - 1];
      if (event.shiftKey && document.activeElement === first) {
        event.preventDefault();
        last?.focus();
      } else if (!event.shiftKey && document.activeElement === last) {
        event.preventDefault();
        first?.focus();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => {
      openModals.splice(openModals.indexOf(layer), 1);
      window.removeEventListener("keydown", onKey);
      before?.focus();
    };
  }, []);
  return (
    <div className="backdrop" onMouseDown={(e) => !sticky && e.target === e.currentTarget && close.current()}>
      <div
        ref={panel}
        className={wide ? "modal modal-wide" : "modal"}
        data-flush={flush || undefined}
        role="dialog"
        aria-modal="true"
        aria-label={title}
      >
        <header>
          <h2>{title}</h2>
          <button type="button" className="icon-button" onClick={onClose} aria-label="Close">
            <X size={16} />
          </button>
        </header>
        <div className="modal-body">{children}</div>
      </div>
    </div>
  );
}

/** A page that could not read what it shows says so where it would show it. */
export function ReadError({ what, error, retry }: { what: string; error: string; retry: () => void }) {
  return (
    <div className="notice bad read-error" role="alert">
      <span>
        {what}. {error}
      </span>
      <button type="button" className="button small" onClick={retry}>
        Try again
      </button>
    </div>
  );
}

export type Ask = {
  title: string;
  body?: string;
  confirm: string;
  danger?: boolean;
  /** With `options`, the answer is picked from them instead of typed. */
  input?: { label: string; value?: string; options?: string[] };
};

type Ui = {
  notify: (text: string) => void;
  fail: (reason: unknown, fallback: string) => void;
  /** Resolves with the typed text (or "" without an input) on confirm, and null on cancel. */
  ask: (question: Ask) => Promise<string | null>;
  /** Runs an action and reports its failure. Resolves true when it worked. */
  attempt: (action: () => Promise<unknown>, fallback: string, success?: string) => Promise<boolean>;
};

export const TOAST_EVENT = "kazorbit:problem";
export const report = (text: string) => window.dispatchEvent(new CustomEvent(TOAST_EVENT, { detail: text }));

const UiContext = createContext<Ui | null>(null);
export const useUi = () => useContext(UiContext)!;

type Toast = { id: number; text: string; bad: boolean };

export function UiProvider({ children }: { children: ReactNode }) {
  const [toasts, setToasts] = useState<Toast[]>([]);
  const [questions, setQuestions] = useState<(Ask & { id: number; done: (v: string | null) => void })[]>([]);
  const question = questions[0];
  /** What has been typed for the question on screen; nothing until it is. */
  const [typed, setTyped] = useState<string | null>(null);
  const value = typed ?? question?.input?.value ?? "";
  const next = useRef(0);

  const dismiss = (id: number) => setToasts((all) => all.filter((t) => t.id !== id));
  const push = (text: string, bad: boolean) => {
    const id = ++next.current;
    // The same words twice are one message.
    setToasts((all) => [...all.filter((t) => t.text !== text).slice(-3), { id, text, bad }]);
    if (!bad) window.setTimeout(() => dismiss(id), 5000);
  };

  const asked = useRef(0);

  // Stable identity, so effects that depend on these do not rerun on every toast.
  const [ui] = useState<Ui>(() => {
    const notify = (text: string) => push(text, false);
    const fail = (reason: unknown, fallback: string) => {
      const said = errorText(reason, fallback);
      // Says what failed as well as why.
      push(said === fallback ? fallback : `${fallback}. ${said}`, true);
    };
    return {
      notify,
      fail,
      ask: (next) =>
        new Promise((done) => {
          const id = ++asked.current;
          setQuestions((all) => [...all, { ...next, id, done }]);
        }),
      attempt: async (action, fallback, success) => {
        try {
          await action();
          if (success) notify(success);
          return true;
        } catch (reason) {
          fail(reason, fallback);
          return false;
        }
      },
    };
  });

  // Work that runs outside any screen reports its failures here.
  useEffect(() => {
    const show = (event: Event) => push((event as CustomEvent<string>).detail, true);
    window.addEventListener(TOAST_EVENT, show);
    return () => window.removeEventListener(TOAST_EVENT, show);
  }, []);

  const answer = (result: string | null) => {
    question?.done(result);
    setTyped(null);
    setQuestions((all) => all.slice(1));
  };

  return (
    <UiContext.Provider value={ui}>
      {children}
      {question && (
        <Modal key={question.id} title={question.title} onClose={() => answer(null)}>
          <form
            onSubmit={(event) => {
              event.preventDefault();
              if (question.input && !value.trim()) return;
              answer(question.input ? value.trim() : "");
            }}
          >
            {question.body && <p className="muted dialog-body">{question.body}</p>}
            {question.input && (
              <label className="field">
                {question.input.label}
                {question.input.options ? (
                  <select value={value} onChange={(e) => setTyped(e.target.value)}>
                    {question.input.options.map((option) => (
                      <option key={option}>{option}</option>
                    ))}
                  </select>
                ) : (
                  <input value={value} onChange={(e) => setTyped(e.target.value)} />
                )}
              </label>
            )}
            <div className="actions end">
              <button type="button" className="button" onClick={() => answer(null)}>
                Cancel
              </button>
              <button type="submit" className={question.danger ? "button danger" : "button primary"}>
                {question.confirm}
              </button>
            </div>
          </form>
        </Modal>
      )}
      <div className="toasts" aria-live="polite">
        {toasts.map((toast) => (
          <div
            key={toast.id}
            className={toast.bad ? "toast toast-bad" : "toast"}
            role={toast.bad ? "alert" : "status"}
          >
            <span>{toast.text}</span>
            {/port \d+ is already in use/i.test(toast.text) && (
              <button
                type="button"
                className="button small"
                onClick={() => {
                  dismiss(toast.id);
                  openToolkit("diagnose", "ports");
                }}
              >
                See ports
              </button>
            )}
            <button
              type="button"
              className="icon-button"
              onClick={() => dismiss(toast.id)}
              aria-label="Dismiss"
            >
              <X size={14} />
            </button>
          </div>
        ))}
      </div>
    </UiContext.Provider>
  );
}

export type Pane = {
  id: string;
  label: string;
  icon: LucideIcon;
  content: ReactNode;
  /** "wide" may use more of the window. */
  layout?: "wide";
};

/** Categories down the side, the chosen one's settings beside them. */
export function Panes({ label, panes }: { label: string; panes: Pane[] }) {
  const [chosen, setChosen] = useState(panes[0]!.id);
  const pane = panes.find((p) => p.id === chosen) ?? panes[0]!;
  return (
    <div className="panes">
      <nav aria-label={label}>
        {panes.map(({ id, label, icon: Icon }) => (
          <button
            key={id}
            type="button"
            className={id === pane.id ? "pane-link active" : "pane-link"}
            aria-current={id === pane.id ? "page" : undefined}
            onClick={() => setChosen(id)}
          >
            <Icon size={16} aria-hidden />
            <span>{label}</span>
          </button>
        ))}
      </nav>
      <section
        className={pane.layout ? `pane pane-${pane.layout}` : "pane"}
        aria-label={pane.label}
        key={pane.id}
      >
        <h2>{pane.label}</h2>
        {pane.content}
      </section>
    </div>
  );
}

/** A setting: what it is and why on the left, its control on the right. */
export function SettingRow({
  title,
  help,
  children,
}: {
  title: string;
  help?: ReactNode;
  children?: ReactNode;
}) {
  return (
    <div className="setting">
      <div>
        <strong>{title}</strong>
        {help && <span>{help}</span>}
      </div>
      {children && <div className="setting-control">{children}</div>}
    </div>
  );
}

export function Switch({
  checked,
  label,
  onChange,
  disabled,
}: {
  checked: boolean;
  disabled?: boolean;
  label: string;
  onChange: (next: boolean) => void;
}) {
  return (
    <button
      type="button"
      role="switch"
      disabled={disabled}
      aria-checked={checked}
      aria-label={label}
      className="switch"
      onClick={() => onChange(!checked)}
    >
      <span />
    </button>
  );
}

/** Arrow keys choose the next option of a radio group, as they do for the system's own. */
export function radioKeys(event: ReactKeyboardEvent<HTMLElement>) {
  const steps: Record<string, number> = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 };
  const step = steps[event.key];
  const options = [...event.currentTarget.querySelectorAll<HTMLButtonElement>("[role=radio]:not(:disabled)")];
  const at = options.indexOf(document.activeElement as HTMLButtonElement);
  if (!step || at < 0) return;
  event.preventDefault();
  const next = options[(at + step + options.length) % options.length]!;
  next.focus();
  next.click();
}

export function Segmented<T extends string>({
  label,
  value,
  options,
  onChange,
}: {
  label: string;
  value: T;
  options: [T, string][];
  onChange: (next: T) => void;
}) {
  return (
    <div className="segmented" role="radiogroup" aria-label={label} onKeyDown={radioKeys}>
      {options.map(([id, text]) => (
        <button key={id} type="button" role="radio" aria-checked={id === value} onClick={() => onChange(id)}>
          {text}
        </button>
      ))}
    </div>
  );
}
