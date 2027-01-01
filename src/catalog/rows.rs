//! Reading database rows into records.

use super::*;

pub(super) const PROJECT_COLUMNS: &str =
    "id, root, name, stacks_json, evidence_json, lifecycle, last_opened, tags_json, \
     git_state, git_branch, git_dirty, git_commit_subject, git_commit_time";

pub(super) fn push_unique(values: &mut Vec<String>, value: &str) {
    if !values.iter().any(|existing| existing == value) {
        values.push(value.to_string());
    }
}

pub(super) fn stored_services(json: &str) -> Result<Vec<ServiceSpec>, CatalogError> {
    serde_json::from_str(json)
        .map_err(|error| invalid(format!("stored service profile is invalid: {error}")))
}

pub(super) fn row_to_project(row: &sqlite::Row<'_>) -> sqlite::Result<Project> {
    let root: String = row.get(1)?;
    let subject: Option<String> = row.get(11)?;
    let time: Option<i64> = row.get(12)?;
    Ok(Project {
        id: row.get(0)?,
        missing: !Path::new(&root).is_dir(),
        root,
        name: row.get(2)?,
        stacks: list(&row.get::<_, String>(3)?),
        evidence: list(&row.get::<_, String>(4)?),
        lifecycle: row.get(5)?,
        last_opened: row.get(6)?,
        tags: list(&row.get::<_, String>(7)?),
        git: GitStatus {
            state: row.get(8)?,
            branch: row.get(9)?,
            dirty: row.get::<_, Option<i64>>(10)?.map(|value| value != 0),
        },
        last_commit: subject
            .zip(time)
            .map(|(subject, time)| LastCommit { subject, time }),
    })
}

pub(super) fn row_to_component(row: &sqlite::Row<'_>) -> sqlite::Result<Component> {
    Ok(Component {
        id: row.get(0)?,
        project_id: row.get(1)?,
        name: row.get(2)?,
        root: row.get(3)?,
        stacks: list(&row.get::<_, String>(4)?),
        evidence: list(&row.get::<_, String>(5)?),
    })
}

pub(super) fn normalized_tags(tags: &[String]) -> Vec<String> {
    let mut result = Vec::new();
    for tag in tags {
        let tag = tag.trim();
        if !tag.is_empty() && result.len() < 20 {
            push_unique(&mut result, tag);
        }
    }
    result
}
