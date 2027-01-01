/** A report shown to read, copy or save. */
import { useEffect, useState } from "react";
import { Copy, Download } from "lucide-react";
import { call, errorText, pickSaveFile } from "./api";
import { Modal, useUi } from "./common";

/** Text made to leave Kazorbit, shown in full before it is copied or saved. */
export function TextDialog({
  title,
  intro,
  load,
  saveAs,
  onClose,
}: {
  title: string;
  intro: string;
  load: () => Promise<string>;
  /** The suggested file, when it can also be saved. */
  saveAs?: string;
  onClose: () => void;
}) {
  const { attempt } = useUi();
  const [text, setText] = useState<string | null>(null);
  const [error, setError] = useState("");
  useEffect(() => {
    load()
      .then(setText)
      .catch((e) => setError(errorText(e, "That could not be put together")));
    // Put together once, when it opens.
  }, []);

  const save = async () => {
    const path = await pickSaveFile(title, saveAs!);
    if (path)
      await attempt(() => call("save_text_file", { path, content: text }), "Could not save it", "Saved");
  };

  return (
    <Modal title={title} onClose={onClose} wide>
      <p className="muted">{intro}</p>
      {error && (
        <p className="notice bad" role="alert">
          {error}
        </p>
      )}
      {text === null && !error && <p role="status">Putting it together</p>}
      {text !== null && (
        <pre className="report" tabIndex={0}>
          {text}
        </pre>
      )}
      <div className="actions end">
        <button type="button" className="button" onClick={onClose}>
          Close
        </button>
        {saveAs && (
          <button type="button" className="button" disabled={text === null} onClick={() => void save()}>
            <Download size={15} /> Save to a file
          </button>
        )}
        <button
          type="button"
          className="button primary"
          disabled={text === null}
          onClick={() =>
            void attempt(() => navigator.clipboard.writeText(text!), "Could not copy it", "Copied")
          }
        >
          <Copy size={15} /> Copy
        </button>
      </div>
    </Modal>
  );
}
