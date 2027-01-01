/** Branch, last commit and address. */
import { ExternalLink, Folder, GitBranch, Globe, Link } from "lucide-react";
import { tildePath, timeAgo } from "../format";
import type { Project } from "../types";

/** Branch, folder, last commit and the web address, if one is set. */
export function ProjectFacts({
  project,
  address,
  addressUp,
  onOpenUrl,
}: {
  project: Project;
  address: string | null;
  addressUp: boolean;
  onOpenUrl: (url: string) => void;
}) {
  const commit = project.git.last_commit;
  return (
    <dl className="facts">
      <dt>
        <GitBranch size={17} aria-hidden /> Branch
      </dt>
      <dd>
        {project.git.state === "known" ? (
          <>
            {project.git.branch ?? "detached"}
            {project.git.dirty && <span className="tag warn">uncommitted changes</span>}
          </>
        ) : project.git.state === "not-repository" ? (
          "Not a Git repository"
        ) : (
          "Unknown"
        )}
      </dd>
      <dd />
      <dt>
        <Folder size={17} aria-hidden /> Path
      </dt>
      <dd className="mono">{tildePath(project.root)}</dd>
      <dd />
      <dt>
        <Link size={17} aria-hidden /> Last Commit
      </dt>
      <dd className="mono">{commit?.subject ?? "None"}</dd>
      <dd className="muted">{commit ? timeAgo(commit.time) : ""}</dd>
      {address && (
        <>
          <dt>
            <Globe size={17} aria-hidden /> Address
          </dt>
          <dd className="mono">{address}</dd>
          <dd>
            {addressUp && (
              <button type="button" className="text-button" onClick={() => onOpenUrl(address)}>
                Open <ExternalLink size={13} />
              </button>
            )}
          </dd>
        </>
      )}
    </dl>
  );
}
