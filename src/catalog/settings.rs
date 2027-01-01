//! Settings, and what coding agents are allowed to see.

use super::*;

impl Catalog {
    pub fn settings(&self) -> Result<Settings, CatalogError> {
        let value = |key: &str| {
            self.connection
                .query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| {
                    row.get::<_, String>(0)
                })
                .optional()
        };
        Ok(Settings {
            editor: value("editor")?,
            terminal: value("terminal")?,
            stop_background_on_exit: value("stop_background_on_exit")?.as_deref() == Some("true"),
        })
    }

    pub fn save_settings(&mut self, settings: &Settings) -> Result<(), CatalogError> {
        settings.validate(&self.settings()?)?;
        let flag = |on: bool| on.then(|| "true".to_string());
        let stop_on_exit = flag(settings.stop_background_on_exit);
        for (key, value) in [
            ("editor", &settings.editor),
            ("terminal", &settings.terminal),
            ("stop_background_on_exit", &stop_on_exit),
        ] {
            self.put_setting(key, value.as_deref())?;
        }
        Ok(())
    }

    pub(super) fn put_setting(&self, key: &str, value: Option<&str>) -> Result<(), CatalogError> {
        match value.map(str::trim).filter(|v| !v.is_empty()) {
            Some(value) => self.connection.execute(
                "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
                params![key, value],
            )?,
            None => self
                .connection
                .execute("DELETE FROM settings WHERE key = ?1", [key])?,
        };
        Ok(())
    }

    pub fn agent_access(&self) -> Result<AgentAccess, CatalogError> {
        let on = |key: &str| -> Result<bool, CatalogError> {
            Ok(self
                .connection
                .query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| {
                    row.get::<_, String>(0)
                })
                .optional()?
                .as_deref()
                == Some("true"))
        };
        // Stored as what was turned off, apart from output, which is off until
        // turned on.
        Ok(AgentAccess {
            enabled: !on("agents_off")?,
            status: !on("agent_hide_status")?,
            checks: !on("agent_hide_checks")?,
            cleanup: !on("agent_hide_cleanup")?,
            logs: on("agent_logs")?,
        })
    }

    pub fn save_agent_access(&mut self, access: &AgentAccess) -> Result<(), CatalogError> {
        for (key, set) in [
            ("agents_off", !access.enabled),
            ("agent_hide_status", !access.status),
            ("agent_hide_checks", !access.checks),
            ("agent_hide_cleanup", !access.cleanup),
            ("agent_logs", access.logs),
        ] {
            self.put_setting(key, set.then_some("true"))?;
        }
        Ok(())
    }

    /// The projects agents may ask about.
    pub fn agent_projects(&self) -> Result<Vec<String>, CatalogError> {
        let mut statement = self
            .connection
            .prepare("SELECT project_id FROM agent_projects ORDER BY project_id")?;
        let ids = statement
            .query_map([], |row| row.get(0))?
            .collect::<Result<Vec<String>, _>>()?;
        Ok(ids)
    }

    /// Share projects with agents, or stop sharing them. An id that is not in
    /// the library is passed over.
    pub fn set_agent_projects(&mut self, ids: &[String], shared: bool) -> Result<(), CatalogError> {
        let statement = if shared {
            "INSERT OR IGNORE INTO agent_projects (project_id) SELECT id FROM projects WHERE id = ?1"
        } else {
            "DELETE FROM agent_projects WHERE project_id = ?1"
        };
        let transaction = self.connection.transaction()?;
        for id in ids {
            transaction.execute(statement, [id])?;
        }
        transaction.commit()?;
        Ok(())
    }
}
