/** Disk cleanup and quarantine across projects. */
import { useEffect, useState } from "react";
import { RotateCw } from "lucide-react";
import {
  quarantine,
  listQuarantine,
  planSize,
  previewCleanup,
  purgeQuarantine,
  restoreQuarantined,
} from "../../cleanup";
import { useUi } from "../../common";
import { bytes, timeAgo } from "../../format";
import { rescanProject } from "../../attentionStore";
import {
  Clear,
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
} from "../parts";
import { clearSelect, runBatch, useToolkit } from "../store";
import type { Project, Quarantined } from "../../types";
import type { ListProps } from "../parts";

export function CleanUp({ projects, onOpen }: ListProps) {
  const { ask, fail, notify } = useUi();
  const { place } = useToolkit();
  const list = workable(projects);
  const [only] = useState(place.select);
  useEffect(() => {
    if (only) clearSelect();
  }, [only]);
  const [version, setVersion] = useState(0);
  // A batch that ended while this tab was closed has changed what is there.
  const last = useToolkit().history.find((e) => e.title === "Clean up" || e.title === "Empty quarantine");
  const read = `${version}:${last?.at ?? 0}`;
  const plans = useEach("plans", list, (p) => previewCleanup(p.id), read, 60);
  // Archiving quarantines too, so archived projects are looked in as well.
  const present = projects.filter((p) => !p.missing);
  const kept = useEach("quarantine", present, (p) => listQuarantine(p.id), read);
  // Taken from the batches, so it holds after switching tabs and back.
  const busy = useToolkit().batches.some((b) => b.key === "Clean up" || b.key === "Empty quarantine");
  const again = () => setVersion((v) => v + 1);

  const found = list
    .filter((p) => (plans.found[p.id]?.items.length ?? 0) > 0)
    .sort((a, b) => planSize(plans.found[b.id]!) - planSize(plans.found[a.id]!));
  const { ticked, tick } = useTicked(
    found.map((p) => p.id),
    only,
  );
  const selected = found.filter((p) => ticked(p.id));
  const total = selected.reduce((sum, p) => sum + planSize(plans.found[p.id]!), 0);
  const quarantined = present.filter((p) => (kept.found[p.id]?.length ?? 0) > 0);
  const held = quarantined.reduce((sum, p) => sum + kept.found[p.id]!.reduce((s, q) => s + q.bytes, 0), 0);

  const clean = async () => {
    // A measurement is only good for a few minutes.
    if (selected.some((p) => plans.found[p.id]!.expires_at <= Date.now() / 1000)) {
      again();
      return notify("Measured again. Check the list, then clean.");
    }
    const sure = await ask({
      title: `Move ${bytes(total)} to quarantine?`,
      body: `${selected
        .map((p) => `${p.name}: ${plans.found[p.id]!.items.map((i) => i.relative_path).join(", ")}`)
        .join(
          "\n",
        )}\n\nThis does not free space yet. The folders stay in .kazorbit-trash inside each project until you delete them for good.`,
      confirm: "Quarantine",
    });
    if (sure === null) return;
    await runBatch(
      "Clean up",
      selected,
      async (project) => {
        // A long batch would outlast the first measurement.
        const agreed = new Set(plans.found[project.id]!.items.map((i) => i.path));
        const now = await previewCleanup(project.id);
        const plan = { ...now, items: now.items.filter((i) => agreed.has(i.path)) };
        if (!plan.items.length) return "nothing left to move";
        const receipt = await quarantine(project.id, plan);
        void rescanProject(project.id);
        return `moved ${bytes(receipt.quarantined_bytes)} to quarantine`;
      },
      "Clean up",
      true,
    );
    again();
  };

  const restore = async (project: Project, item: Quarantined) => {
    try {
      await restoreQuarantined(project.id, item.id);
      notify("Restored");
      void rescanProject(project.id);
    } catch (e) {
      fail(e, "Could not restore it");
    }
    again();
  };

  const purge = async () => {
    // Read again, so what is asked about is what will be deleted.
    const now = await Promise.all(
      quarantined.map(async (p) => ({
        project: p,
        items: await listQuarantine(p.id).catch(() => kept.found[p.id]!),
      })),
    );
    const size = now.reduce((sum, q) => sum + q.items.reduce((s, i) => s + i.bytes, 0), 0);
    const sure = await ask({
      title: `Delete ${bytes(size)} for good?`,
      body: `${now
        .map((q) => `${q.project.name}: ${q.items.map((i) => i.relative_path).join(", ")}`)
        .join(
          "\n",
        )}\n\nEverything in these quarantines is deleted. It can only be recreated by installing or building again.`,
      confirm: "Delete for good",
      danger: true,
    });
    if (sure === null) return;
    let freed = 0;
    const ran = await runBatch(
      "Empty quarantine",
      quarantined,
      async (project) => {
        const count = await purgeQuarantine(project.id);
        freed += count;
        void rescanProject(project.id);
        return `freed ${bytes(count)}`;
      },
      "Empty quarantine",
      true,
    );
    if (ran && !ran.failed) notify(`Freed ${bytes(freed)}`);
    again();
  };

  return (
    <>
      <Toolbar
        figures={[
          {
            label: "Can be cleaned",
            value: bytes(found.reduce((s, p) => s + planSize(plans.found[p.id]!), 0)),
          },
          { label: "Projects with output", value: found.length },
          { label: "Held in quarantine", value: bytes(held), tone: held ? "warn" : undefined },
        ]}
      >
        <button type="button" className="button" onClick={again} disabled={plans.reading || busy}>
          <RotateCw size={15} /> Measure again
        </button>
        <button
          type="button"
          className="button primary"
          onClick={() => void clean()}
          disabled={!selected.length || plans.reading || busy}
        >
          {selected.length ? `Quarantine ${bytes(total)}` : "Quarantine"}
        </button>
      </Toolbar>
      {plans.reading && <Progress label="Measured" {...plans.progress} />}
      <Results batches={["Clean up", "Empty quarantine"]} />
      <Unread count={plans.failed + kept.failed} />
      {!plans.reading && !plans.failed && found.length === 0 && (
        <Clear title="Nothing here is safe to clean">
          Looked in {plural(list.length, "project")} for build output and installed dependencies that can be
          recreated from what the project declares.
        </Clear>
      )}
      <Rows>
        {found.map((project) => (
          <Row
            key={project.id}
            project={project}
            onOpen={onOpen}
            checked={ticked(project.id)}
            onCheck={(next) => tick(project.id, next)}
            note={plans.found[project.id]!.items.map((i) => i.relative_path).join(", ")}
            actions={<strong className="figure">{bytes(planSize(plans.found[project.id]!))}</strong>}
          />
        ))}
      </Rows>
      {quarantined.length > 0 && (
        <>
          <div className="section-title">
            <h3>In quarantine · {bytes(held)}</h3>
            <button
              type="button"
              className="button small danger push-right"
              disabled={busy || kept.reading}
              onClick={() => void purge()}
            >
              Delete for good
            </button>
          </div>
          <Rows>
            {quarantined.map((project) => (
              <Row key={project.id} project={project} onOpen={onOpen}>
                <ul className="sub-list">
                  {kept.found[project.id]!.map((item) => (
                    <li key={item.id}>
                      <code>{item.relative_path}</code>
                      <span className="muted">
                        {bytes(item.bytes)} · {timeAgo(item.created_at)}
                        {item.partial && " · partly deleted"}
                      </span>
                      {!item.partial && (
                        <button
                          type="button"
                          className="text-button"
                          disabled={busy}
                          onClick={() => void restore(project, item)}
                        >
                          Restore
                        </button>
                      )}
                    </li>
                  ))}
                </ul>
              </Row>
            ))}
          </Rows>
        </>
      )}
    </>
  );
}
