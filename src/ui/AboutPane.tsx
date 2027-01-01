/** Version, licence and third-party notices. */
import { useState } from "react";
import { Copy, FileText } from "lucide-react";
import licence from "../../LICENSE?raw";
import { Modal, useUi } from "./common";
import { Logo } from "./Logo";

const SOURCE = "https://github.com/axb-labz/kazorbit";

const BUILT_WITH = [
  ["Tauri", "MIT or Apache-2.0"],
  ["React", "MIT"],
  ["SQLite", "Public domain"],
  ["Lucide icons", "ISC"],
  ["Simple Icons", "CC0-1.0, some marks under their own terms"],
  ["Noto Sans", "OFL-1.1"],
];

export function AboutPane({ version }: { version: string }) {
  const { attempt } = useUi();
  const [reading, setReading] = useState(false);
  const [notices, setNotices] = useState<string | null>(null);
  // Long, so it is only loaded when asked for.
  const readNotices = () =>
    attempt(async () => {
      const file = await import("../../THIRD-PARTY-NOTICES.txt?raw");
      setNotices(file.default);
    }, "Could not open the notices");
  return (
    <div className="about">
      <div className="about-mark">
        <Logo size={132} />
        <div>
          <strong>Kazorbit</strong>
          <span>Your projects orbit</span>
          <small>Version {version || "unknown"} · beta</small>
        </div>
      </div>
      <p>
        One place on your own computer for your software projects: find them, start what they need, check
        their health and back them up.
      </p>
      <p className="muted">No account and no telemetry. Your library stays on this computer.</p>

      <dl className="about-facts">
        <dt>Made by</dt>
        <dd>AXB LABZ</dd>
        <dt>Copyright</dt>
        <dd>© 2026 AXB LABZ</dd>
        <dt>Licence</dt>
        <dd>GNU Affero General Public License, version 3 only. No warranty.</dd>
        <dt>Source and bug reports</dt>
        <dd className="mono">{SOURCE}</dd>
        <dt>App ID</dt>
        <dd className="mono">com.abubunamay.kazorbit</dd>
      </dl>
      <div className="actions">
        <button type="button" className="button" onClick={() => setReading(true)}>
          <FileText size={15} /> Read the licence
        </button>
        <button
          type="button"
          className="button"
          onClick={() =>
            void attempt(
              () => navigator.clipboard.writeText(`Kazorbit ${version} · ${navigator.userAgent}`),
              "Could not copy it",
              "Copied",
            )
          }
        >
          <Copy size={15} /> Copy version details
        </button>
        <button
          type="button"
          className="button"
          onClick={() =>
            void attempt(() => navigator.clipboard.writeText(SOURCE), "Could not copy it", "Link copied")
          }
        >
          <Copy size={15} /> Copy source link
        </button>
      </div>

      <h3>Built with</h3>
      <ul className="built-with">
        {BUILT_WITH.map(([name, terms]) => (
          <li key={name}>
            {name} <span>{terms}</span>
          </li>
        ))}
      </ul>
      <p className="muted">
        Product names and logos belong to their owners. Kazorbit is not affiliated with them.
      </p>
      <button type="button" className="text-button" onClick={() => void readNotices()}>
        Read the third-party notices
      </button>

      {reading && (
        <Modal title="Licence" onClose={() => setReading(false)} wide>
          <pre className="licence">{licence}</pre>
        </Modal>
      )}
      {notices !== null && (
        <Modal title="Third-party notices" onClose={() => setNotices(null)} wide>
          <pre className="licence">{notices}</pre>
        </Modal>
      )}
    </div>
  );
}
