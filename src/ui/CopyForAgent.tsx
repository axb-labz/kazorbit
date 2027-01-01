/** Copying a description of a failure for a coding agent. */
import { useState } from "react";
import { Bot } from "lucide-react";
import { call } from "./api";
import { TextDialog } from "./TextDialog";

/** Everything a coding agent needs about one service that went wrong. */
export function CopyForAgent({
  projectId,
  serviceId,
  kind,
}: {
  projectId: string;
  serviceId: string;
  kind: "profile" | "script";
}) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button type="button" className="button small" onClick={() => setOpen(true)}>
        <Bot size={14} /> Copy for agent
      </button>
      {open && (
        <TextDialog
          title="For your coding agent"
          intro="The command, its last output and the checks that did not pass. Secret-looking values are hidden, but read it before you paste it."
          load={() => call<string>("failure_report", { projectId, serviceId, kind })}
          onClose={() => setOpen(false)}
        />
      )}
    </>
  );
}
