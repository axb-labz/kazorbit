//! Workspaces: the named groups projects are put in.

use super::*;

impl Catalog {
    pub(super) fn collection_name(name: &str) -> Result<&str, CatalogError> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 100 {
            return Err(invalid("collection name must contain 1–100 characters"));
        }
        Ok(name)
    }

    pub fn create_collection(&mut self, name: &str) -> Result<Collection, CatalogError> {
        let name = Self::collection_name(name)?;
        self.connection.execute(
            "INSERT INTO collections (id, name, created_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(name) DO NOTHING",
            params![
                unique_id(&format!("collection:{name}")),
                name,
                now_seconds()
            ],
        )?;
        self.list_collections()?
            .into_iter()
            .find(|collection| collection.name == name)
            .ok_or_else(|| invalid("collection could not be created"))
    }

    pub fn rename_collection(&mut self, id: &str, name: &str) -> Result<(), CatalogError> {
        let name = Self::collection_name(name)?;
        let taken: bool = self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM collections WHERE name = ?1 AND id != ?2)",
            params![name, id],
            |row| row.get(0),
        )?;
        if taken {
            return Err(invalid("a collection with this name already exists"));
        }
        let changed = self.connection.execute(
            "UPDATE collections SET name = ?1 WHERE id = ?2",
            params![name, id],
        )?;
        if changed == 0 {
            return Err(invalid("collection does not exist"));
        }
        Ok(())
    }

    /// Delete a collection. The projects in it are not affected.
    pub fn delete_collection(&mut self, id: &str) -> Result<bool, CatalogError> {
        Ok(self
            .connection
            .execute("DELETE FROM collections WHERE id = ?1", [id])?
            > 0)
    }

    pub fn add_project_to_collection(
        &mut self,
        collection_id: &str,
        project_id: &str,
    ) -> Result<(), CatalogError> {
        let valid: bool = self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM collections WHERE id = ?1)
             AND EXISTS(SELECT 1 FROM projects WHERE id = ?2)",
            params![collection_id, project_id],
            |row| row.get(0),
        )?;
        if !valid {
            return Err(invalid("collection or project does not exist"));
        }
        self.connection.execute(
            "INSERT OR IGNORE INTO collection_projects (collection_id, project_id)
             VALUES (?1, ?2)",
            params![collection_id, project_id],
        )?;
        Ok(())
    }

    pub fn remove_project_from_collection(
        &mut self,
        collection_id: &str,
        project_id: &str,
    ) -> Result<(), CatalogError> {
        self.connection.execute(
            "DELETE FROM collection_projects WHERE collection_id = ?1 AND project_id = ?2",
            params![collection_id, project_id],
        )?;
        Ok(())
    }

    pub fn list_collections(&self) -> Result<Vec<Collection>, CatalogError> {
        let mut statement = self
            .connection
            .prepare("SELECT id, name FROM collections ORDER BY name COLLATE NOCASE")?;
        let mut members = self.connection.prepare(
            "SELECT project_id FROM collection_projects WHERE collection_id = ?1 ORDER BY project_id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut collections = Vec::new();
        for row in rows {
            let (id, name) = row?;
            let project_ids = members
                .query_map([&id], |row| row.get(0))?
                .collect::<Result<Vec<String>, _>>()?;
            collections.push(Collection {
                id,
                name,
                project_ids,
            });
        }
        Ok(collections)
    }
}
