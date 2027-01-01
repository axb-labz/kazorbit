/** A clean copy of a project to hand over, without secrets or what can be rebuilt. */
import { useState } from "react";
import { call, pickFolder } from "../../api";
import { useUi } from "../../common";
import { bytes } from "../../format";
import {
  folderNames,
  Progress,
  Results,
  Row,
  Rows,
  Toolbar,
  Unread,
  plural,
  useEach,
  useTicked,
  workable,
  type ListProps,
} from "../parts";
import { runBatch, useToolkit } from "../store";

type Plan = {
  files: number;
  bytes: number;
  left_out: string[];
  left_out_total: number;
  too_large: boolean;
};
const BATCH = "Export";

export function Export({ projects, onOpen }: ListProps) {
  const { ask } = useUi();
  const busy = useToolkit().batches.some((b) => b.key === BATCH);
  const list = workable(projects);
  const [version, setVersion] = useState(0);
  // One project in scope is what was asked for; several are chosen.
  const { ticked, tick } = useTicked(
    list.map((p) => p.id),
    list.length === 1 ? null : "",
  );
  const chosen = list.filter((p) => ticked(p.id));
  // Measuring reads every file, so only what was chosen is measured.
  const plans = useEach("export", chosen, (p) => call<Plan>("export_plan", { projectId: p.id }), version, 60);
  const selected = chosen.filter((p) => plans.found[p.id] && !plans.found[p.id]!.too_large);
  const size = selected.reduce((sum, p) => sum + plans.found[p.id]!.bytes, 0);

  const run = async () => {
    const parent = await pickFolder("Where should the export go?");
    if (!parent) return;
    const names = folderNames(selected, "export");
    const target = (id: string) => `${parent.replace(/\/$/, "")}/${names.get(id)}`;
    const sure = await ask({
      title: `Export ${plural(selected.length, "project")}?`,
      body: `${selected.map((p) => `${p.name} → ${target(p.id)}`).join("\n")}\n\n${bytes(size)} in all. Environment files, common key and credential files, dependencies and build output are left out. A key or token typed into source code is still copied, so check Security first. The projects are not changed.`,
      confirm: "Export",
    });
    if (sure === null) return;
    await runBatch(
      BATCH,
      selected,
      async (project) => {
        const done = await call<{ destination: string; files: number; bytes: number }>("export_project", {
          projectId: project.id,
          destination: target(project.id),
        });
        return `${plural(done.files, "file")}, ${bytes(done.bytes)} in ${done.destination}`;
      },
      BATCH,
      true,
    );
    setVersion((v) => v + 1);
  };

  return (
    <>
      <Toolbar
        figures={[
          { label: "Chosen", value: selected.length },
          { label: "Size", value: bytes(size) },
        ]}
      >
        <button
          type="button"
          className="button primary"
          disabled={!selected.length || plans.reading || busy}
          onClick={() => void run()}
        >
          Export
        </button>
      </Toolbar>
      {plans.reading && <Progress label="Measured" {...plans.progress} />}
      {chosen.length === 0 && (
        <p className="muted">Tick a project to see what its copy would hold and what is left out.</p>
      )}
      <Unread count={plans.failed} />
      <Results batches={[BATCH]} />
      <Rows>
        {list.map((project) => {
          const plan = ticked(project.id) ? plans.found[project.id] : undefined;
          return (
            <Row
              key={project.id}
              project={project}
              onOpen={onOpen}
              checked={ticked(project.id)}
              onCheck={(next) => tick(project.id, next)}
              note={
                !plan
                  ? ""
                  : plan.too_large
                    ? "Too large to export"
                    : `${plural(plan.files, "file")} · ${bytes(plan.bytes)}`
              }
            >
              {plan && plan.left_out_total > 0 && (
                <details className="result">
                  <summary>Left out ({plan.left_out_total})</summary>
                  <p className="muted">
                    Folders named build, dist, coverage or vendor beside a manifest are left out even if
                    committed.
                  </p>
                  <ul className="sub-list">
                    {plan.left_out.map((path, index) => (
                      <li key={index}>
                        <code>{path}</code>
                      </li>
                    ))}
                  </ul>
                  {plan.left_out_total > plan.left_out.length && (
                    <p className="muted">And {plan.left_out_total - plan.left_out.length} more.</p>
                  )}
                </details>
              )}
            </Row>
          );
        })}
      </Rows>
    </>
  );
}
