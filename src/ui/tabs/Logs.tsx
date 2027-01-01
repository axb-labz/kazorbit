/** A project's output. */
import { useEffect, useRef, useState } from "react";
import { Copy } from "lucide-react";
import { useUi } from "../common";
import { serviceName } from "../format";
import { serviceTone } from "../status";
import { openToolkit } from "../toolkit/store";
import type { Run } from "../types";

/** One service's output, following the newest line unless the reader scrolls up. */
export function LogView({ label, lines, filter = "" }: { label: string; lines: string[]; filter?: string }) {
  const needle = filter.trim().toLowerCase();
  const shown = needle ? lines.filter((line) => line.toLowerCase().includes(needle)) : lines;
  const text = shown.join("\n");
  const view = useRef<HTMLPreElement>(null);
  const stick = useRef(true);
  useEffect(() => {
    if (stick.current && view.current) view.current.scrollTop = view.current.scrollHeight;
  }, [text]);
  return (
    <pre
      ref={view}
      className="log"
      tabIndex={0}
      aria-label={`${label} output`}
      onScroll={(e) => {
        const el = e.currentTarget;
        stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
      }}
    >
      {text || (needle ? "No line contains that." : "No output yet.")}
    </pre>
  );
}

export function CopyLog({ lines }: { lines: string[] }) {
  const { attempt } = useUi();
  return (
    <button
      type="button"
      className="button small"
      disabled={!lines.length}
      onClick={() =>
        void attempt(() => navigator.clipboard.writeText(lines.join("\n")), "Could not copy", "Log copied")
      }
    >
      <Copy size={14} /> Copy
    </button>
  );
}

export function LogsTab({
  runs,
  chosen: controlled,
  onChoose,
}: {
  runs: Run[];
  chosen?: string;
  onChoose?: (key: string) => void;
}) {
  const sources = runs.flatMap((run) =>
    run.services.map((service) => ({
      key: `${run.kind}:${service.id}`,
      label: run.kind === "script" ? run.name : serviceName(service.id),
      logs: service.logs,
      failed: serviceTone(service) === "bad",
    })),
  );
  const [own, setOwn] = useState("");
  const chosen = controlled ?? own;
  const setChosen = onChoose ?? setOwn;
  // Whatever failed is what the reader came for.
  const source = sources.find((s) => s.key === chosen) ?? sources.find((s) => s.failed) ?? sources[0];

  if (!source) return <p className="muted">Output appears here once something is running.</p>;
  return (
    <>
      <div className="section-title">
        <div className="chips">
          {sources.map((s) => (
            <button
              key={s.key}
              type="button"
              className={s.key === source.key ? "chip chosen" : "chip"}
              aria-pressed={s.key === source.key}
              onClick={() => setChosen(s.key)}
            >
              {s.label}
            </button>
          ))}
        </div>
        {source.logs.some((line) => /EADDRINUSE|address already in use/i.test(line)) && (
          <button type="button" className="button small" onClick={() => openToolkit("diagnose", "ports")}>
            See what holds the port
          </button>
        )}
        <CopyLog lines={source.logs} />
      </div>
      <LogView key={source.key} label={source.label} lines={source.logs} />
    </>
  );
}
