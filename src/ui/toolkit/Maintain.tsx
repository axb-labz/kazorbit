/** Cleanup, dependencies, Git and archiving across projects. */
import { Archive } from "./maintain/Archive";
import { CleanUp } from "./maintain/CleanUp";
import { Dependencies } from "./maintain/Dependencies";
import { Git } from "./maintain/Git";
import type { ListProps } from "./parts";

export function Maintain({ tab, onChanged, ...props }: ListProps & { tab: string; onChanged: () => void }) {
  if (tab === "dependencies") return <Dependencies {...props} />;
  if (tab === "git") return <Git {...props} />;
  if (tab === "archive") return <Archive {...props} onChanged={onChanged} />;
  return <CleanUp {...props} />;
}
