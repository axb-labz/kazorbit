/** The panel listing a project's services. */
import {
  Ellipsis,
  ExternalLink,
  FileSearch,
  Layers,
  Link,
  Plus,
  RotateCw,
  Share2,
  Square,
  Trash2,
  Unlink,
} from "lucide-react";
import { Dot } from "./common";
import { serviceKind, serviceName } from "./format";
import { Menu } from "./Menu";
import { SetupCard, type useSetups } from "./Setups";
import { addressOf, commandText, isUp } from "./services";
import { serviceTone } from "./status";
import type { Project, Run, ServiceProfile, ServiceSpec, ServiceState, Setup } from "./types";

export type ServiceCommand = "stop_run_service" | "restart_run_service" | "release_service";
export type Row = { spec: ServiceSpec; state: ServiceState | undefined };

type Props = {
  project: Project;
  profiles: ServiceProfile[] | null;
  profile: ServiceProfile | null;
  run: Run | undefined;
  rows: Row[];
  running: boolean;
  pending: boolean;
  setups: ReturnType<typeof useSetups>;
  onSelect: (id: string) => void;
  onEdit: (serviceId?: string) => void;
  onNew: () => void;
  onDetect: () => void;
  onUse: (setup: Setup) => void;
  onReview: (setup: Setup) => void;
  onDelete: () => void;
  onShare: () => void;
  onService: (command: ServiceCommand, serviceId: string) => void;
  onRestartAll: () => void;
  onStopAll: () => void;
  onOpenUrl: (url: string) => void;
};

/** The kind of service and its port, or the command when the name already says the kind. */
function subtitle(spec: ServiceSpec, port: number | null | undefined): string {
  const kind = serviceKind(spec);
  const text = kind.toLowerCase() === spec.id.toLowerCase() ? commandText(spec) : kind;
  return port ? `${text} · :${port}` : text;
}

/** What a project needs running, and the switches for it. */
export function ServicesPanel(props: Props) {
  const { project, profiles, profile, rows, running, pending, setups } = props;
  const stopping = rows.some((r) => r.state?.health === "stopping");
  const urls = [
    ...new Set(
      rows.flatMap(({ spec, state }) => {
        const url = addressOf(spec);
        return state?.state === "running" && url ? [url] : [];
      }),
    ),
  ];
  const best = setups.setups?.[0];
  const others = (setups.setups?.length ?? 1) - 1;

  return (
    <aside className="services" aria-label="Services">
      <div className="services-head">
        <Layers size={20} aria-hidden />
        <h2>
          Services <span aria-hidden>·</span> {project.name}
        </h2>
      </div>

      {profiles && profiles.length > 0 && (
        <div className="profile-picker">
          <select
            aria-label="Launch profile"
            value={profile?.id}
            onChange={(e) => props.onSelect(e.target.value)}
            disabled={running}
          >
            {profiles.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name}
              </option>
            ))}
          </select>
          <button type="button" className="button small" onClick={() => props.onEdit()}>
            Edit
          </button>
          <Menu
            label="Profile options"
            items={[
              { label: "Auto-detect", icon: FileSearch, run: props.onDetect },
              { label: "New profile by hand", icon: Plus, run: props.onNew },
              { label: "Save setup file to share", icon: Share2, run: props.onShare },
              { label: "Delete this profile", icon: Trash2, danger: true, run: props.onDelete },
            ]}
          >
            <Ellipsis size={17} />
          </Menu>
        </div>
      )}

      {profiles?.length === 0 && (
        <div className="services-empty">
          {setups.setups === null && <p role="status">Looking at how this project runs</p>}
          {best && (
            <>
              {best.services.length > 0 && <p>Here is how this project appears to run.</p>}
              <SetupCard
                setup={best}
                root={project.root}
                recommended={best.ready}
                use="Set it up"
                onUse={() => props.onUse(best)}
                onReview={() => props.onReview(best)}
              />
              {others > 0 && (
                <button type="button" className="text-button" onClick={props.onDetect}>
                  {others === 1 ? "1 other way to run it" : `${others} other ways to run it`}
                </button>
              )}
              <button type="button" className="text-button" onClick={props.onNew}>
                Set up by hand
              </button>
            </>
          )}
          {setups.setups?.length === 0 && (
            <>
              <p>
                {setups.error ||
                  "No way to run it was recognised. Add the commands you use once, then start them from here."}
              </p>
              <button type="button" className="button primary" onClick={props.onNew}>
                <Plus size={16} /> Set up by hand
              </button>
              <button type="button" className="text-button" onClick={() => void setups.detect()}>
                Look again
              </button>
            </>
          )}
        </div>
      )}

      {rows.length > 0 && (
        <ul className="service-list">
          {rows.map(({ spec, state }) => {
            const port = spec.port ?? spec.readiness?.port;
            const up = isUp(state);
            // A container start that failed part way may still have left something up.
            const canStop = up || (!!spec.background && state?.state === "failed");
            const stuck = state?.health === "stop-failed" && state.state === "running";
            const problem =
              state && serviceTone(state) !== "good"
                ? state.message?.replace(/^./, (c) => c.toUpperCase())
                : null;
            return (
              <li key={spec.id}>
                <Dot tone={serviceTone(state)} />
                <button
                  type="button"
                  className="service-name"
                  aria-label={`Edit ${spec.id}`}
                  title="Edit this service"
                  onClick={() => props.onEdit(spec.id)}
                >
                  <strong>{serviceName(spec.id)}</strong>
                  <span>{state?.health === "stopping" ? "Stopping" : (problem ?? subtitle(spec, port))}</span>
                </button>
                {running && (
                  <button
                    type="button"
                    className="icon-button"
                    aria-label={`Restart ${spec.id}`}
                    title="Restart"
                    disabled={stopping}
                    onClick={() => props.onService("restart_run_service", spec.id)}
                  >
                    <RotateCw size={15} />
                  </button>
                )}
                {stuck && (
                  <button
                    type="button"
                    className="icon-button"
                    aria-label={`Forget ${spec.id}`}
                    title="Stop tracking it and leave it running"
                    onClick={() => props.onService("release_service", spec.id)}
                  >
                    <Unlink size={15} />
                  </button>
                )}
                {canStop && (
                  <button
                    type="button"
                    className="icon-button"
                    aria-label={`Stop ${spec.id}`}
                    title={up ? "Stop" : "Run its stop command"}
                    disabled={stopping}
                    onClick={() => props.onService("stop_run_service", spec.id)}
                  >
                    <Square size={14} />
                  </button>
                )}
              </li>
            );
          })}
        </ul>
      )}

      {(running || pending) && (
        <div className="actions controls">
          <button
            type="button"
            className="button"
            disabled={!running || stopping}
            onClick={props.onRestartAll}
          >
            <RotateCw size={16} /> Restart all
          </button>
          <button type="button" className="button" disabled={stopping} onClick={props.onStopAll}>
            <Square size={15} /> Stop all
          </button>
        </div>
      )}

      {urls.length > 0 && (
        <section className="urls">
          <h3>Open in browser</h3>
          {urls.map((url) => (
            <button key={url} type="button" className="url" onClick={() => props.onOpenUrl(url)}>
              <Link size={17} aria-hidden />
              <span>{url}</span>
              <ExternalLink size={17} aria-hidden />
            </button>
          ))}
        </section>
      )}
    </aside>
  );
}
