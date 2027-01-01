/** Setups found in a project, offered for review. */
import { useCallback, useEffect, useState } from "react";
import { Check, FileSearch, RotateCw } from "lucide-react";
import { call, errorText } from "./api";
import { Modal } from "./common";
import { commandText, sameServices } from "./services";
import type { ServiceProfile, Setup } from "./types";

/** What Kazorbit can tell about how a project is run. Reading only. */
export function useSetups(projectId: string) {
  const [setups, setSetups] = useState<Setup[] | null>(null);
  const [error, setError] = useState("");
  const detect = useCallback(async () => {
    setSetups(null);
    setError("");
    try {
      setSetups(await call<Setup[]>("detect_setups", { projectId }));
    } catch (e) {
      setSetups([]);
      setError(errorText(e, "Kazorbit could not look at this folder"));
    }
  }, [projectId]);
  useEffect(() => void detect(), [detect]);
  return { setups, error, detect };
}

export function SetupCard({
  setup,
  root,
  recommended = false,
  inUse = false,
  use,
  onUse,
  onReview,
}: {
  setup: Setup;
  /** The project folder, to say when a command runs somewhere inside it. */
  root: string;
  recommended?: boolean;
  inUse?: boolean;
  use: string;
  onUse: () => void;
  onReview?: () => void;
}) {
  return (
    <article className={recommended ? "setup recommended" : "setup"} aria-label={setup.title}>
      <header>
        <h3>{setup.title}</h3>
        {recommended && <span className="badge">Best match</span>}
        {inUse && (
          <span className="badge">
            <Check size={12} /> Saved
          </span>
        )}
      </header>
      <p>{setup.summary}</p>
      <ul className="commands">
        {setup.services.map((service) => (
          <li key={service.id}>
            <code>{commandText(service)}</code>
            {service.cwd.startsWith(root) && /^[\\/]/.test(service.cwd.slice(root.length)) && (
              <small>
                in <code>{service.cwd.slice(root.length + 1)}</code>
              </small>
            )}
            {service.stop && (
              <small>
                stops with <code>{commandText(service.stop)}</code>
              </small>
            )}
          </li>
        ))}
      </ul>
      {setup.notes.length > 0 && (
        <ul className="notes">
          {setup.notes.map((note) => (
            <li key={note}>{note}</li>
          ))}
        </ul>
      )}
      <p className="found">
        <FileSearch size={13} aria-hidden /> {setup.found.join(", ")}
      </p>
      {setup.services.length > 0 && (
        <div className="actions">
          <button type="button" className={recommended ? "button primary" : "button"} onClick={onUse}>
            {use}
          </button>
          {onReview && (
            <button type="button" className="button" onClick={onReview}>
              Review first
            </button>
          )}
        </div>
      )}
    </article>
  );
}

export function SetupDialog({
  state,
  root,
  profiles,
  use,
  onUse,
  onReview,
  onByHand,
  onClose,
}: {
  state: ReturnType<typeof useSetups>;
  root: string;
  profiles: ServiceProfile[];
  use: string;
  onUse: (setup: Setup) => void;
  onReview?: (setup: Setup) => void;
  onByHand?: () => void;
  onClose: () => void;
}) {
  const { setups, error, detect } = state;
  return (
    <Modal title="How this project runs" onClose={onClose} wide>
      <p className="muted">
        Found by reading the project's files. Nothing has been run, and nothing starts until you press start.
      </p>
      {setups === null && <p role="status">Looking at the project</p>}
      {error && (
        <p className="notice bad" role="alert">
          {error}
        </p>
      )}
      {setups?.length === 0 && !error && (
        <p>
          Nothing recognised here. Set up the services by hand: add the command you would type to start each
          one.
        </p>
      )}
      {setups?.map((setup, index) => (
        <SetupCard
          key={setup.id}
          setup={setup}
          root={root}
          recommended={index === 0 && setup.ready}
          inUse={profiles.some((p) => sameServices(p.services, setup.services))}
          use={use}
          onUse={() => onUse(setup)}
          onReview={onReview && (() => onReview(setup))}
        />
      ))}
      <div className="actions end">
        <button type="button" className="text-button push-left" onClick={() => void detect()}>
          <RotateCw size={14} /> Look again
        </button>
        {onByHand && (
          <button type="button" className="button" onClick={onByHand}>
            Set up by hand
          </button>
        )}
        <button type="button" className="button" onClick={onClose}>
          Close
        </button>
      </div>
    </Modal>
  );
}
