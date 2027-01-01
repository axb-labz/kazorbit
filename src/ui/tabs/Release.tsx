/** What a project still lacks before publishing it. */
import { useState } from "react";
import { Download } from "lucide-react";
import { call, pickSaveFile } from "../api";
import { StateIcon, Tone, useUi } from "../common";
import type { Project, ReleaseReport } from "../types";

const tone = (state: string): Tone =>
  state === "present" ? "good" : state === "invalid" ? "bad" : state === "missing" ? "warn" : "idle";

// For the secret scan, "present" means it passed.
function verdict(id: string, state: string): string {
  if (id === "potential-secrets")
    return state === "present" ? "Clear" : state === "invalid" ? "Found" : "Not checked";
  return { present: "Present", missing: "Missing", invalid: "Needs work" }[state] ?? "Not checked";
}

export function ReleaseTab({ project }: { project: Project }) {
  const { attempt, fail } = useUi();
  const [report, setReport] = useState<ReleaseReport | null>(null);
  const [busy, setBusy] = useState(false);
  const [template, setTemplate] = useState({ path: "", content: "" });
  const [diff, setDiff] = useState("");

  const scan = async () => {
    setBusy(true);
    try {
      const next = await call<ReleaseReport>("release_readiness", { path: project.root });
      setReport(next);
      setTemplate(next.templates[0] ?? { path: "", content: "" });
      setDiff("");
    } catch (e) {
      fail(e, "The release scan could not run");
    }
    setBusy(false);
  };

  const exportReport = async () => {
    if (!report) return;
    const path = await pickSaveFile("Save release report", `${project.root}-release-report.txt`);
    if (!path) return;
    await attempt(
      () => call("save_text_file", { path, content: report.report_text }),
      "Could not save the report",
      "Report saved",
    );
  };

  const preview = () =>
    void attempt(
      async () =>
        setDiff(
          await call<string>("release_diff_preview", {
            path: project.root,
            relativePath: template.path,
            proposedContent: template.content,
          }),
        ),
      "Could not build the preview",
    );

  return (
    <>
      <div className="section-title">
        <h3>Release readiness</h3>
        <div className="actions">
          {report && (
            <button type="button" className="button small" onClick={() => void exportReport()}>
              <Download size={14} /> Export
            </button>
          )}
          <button type="button" className="button small" onClick={() => void scan()} disabled={busy}>
            {busy ? "Scanning" : report ? "Scan again" : "Scan"}
          </button>
        </div>
      </div>
      {!report && (
        <p className="muted">
          Checks for a README, licence, ignore rules, CI, versioning and secret-like values in example files.
        </p>
      )}
      {report && (
        <>
          <ul className="status-list">
            {report.findings.map((finding) => (
              <li key={finding.id}>
                <StateIcon tone={tone(finding.state)} size={22} />
                <div>
                  <strong>{finding.label}</strong>
                  <span>{finding.summary}</span>
                  {finding.evidence.length > 0 && <small>{finding.evidence.join(" · ")}</small>}
                </div>
                <em className={`tone-${tone(finding.state)}`}>{verdict(finding.id, finding.state)}</em>
              </li>
            ))}
          </ul>
          {report.templates.length > 0 && (
            <section>
              <div className="section-title">
                <h3>Templates</h3>
                <select
                  aria-label="Template"
                  value={template.path}
                  onChange={(e) => {
                    setTemplate(report.templates.find((t) => t.path === e.target.value)!);
                    setDiff("");
                  }}
                >
                  {report.templates.map((t) => (
                    <option key={t.path}>{t.path}</option>
                  ))}
                </select>
              </div>
              <p className="muted">A preview only. Nothing is written to your project.</p>
              <textarea
                className="mono"
                rows={8}
                aria-label={`Contents of ${template.path}`}
                value={template.content}
                spellCheck={false}
                onChange={(e) => setTemplate({ ...template, content: e.target.value })}
              />
              <div className="actions">
                <button type="button" className="button small" onClick={preview}>
                  Preview changes
                </button>
                <button
                  type="button"
                  className="button small"
                  onClick={() =>
                    void attempt(
                      () => navigator.clipboard.writeText(template.content),
                      "Could not copy it",
                      "Copied",
                    )
                  }
                >
                  Copy
                </button>
              </div>
              {diff && (
                <pre className="log" tabIndex={0}>
                  {diff}
                </pre>
              )}
            </section>
          )}
        </>
      )}
    </>
  );
}
