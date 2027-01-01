//! Answering requests for the projects the person shared.

use super::*;

impl Server {
    pub(super) fn serve(mut self) -> Result<(), String> {
        let stdin = io::stdin();
        let mut stdout = io::BufWriter::new(io::stdout().lock());
        // Reaching end of input ends the loop and the process.
        for line in stdin.lock().split(b'\n') {
            let line = line.map_err(|error| format!("stdin read failed: {error}"))?;
            if line.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            let request = match serde_json::from_slice::<Value>(&line) {
                Ok(value) => value,
                Err(error) => {
                    write_response(
                        &mut stdout,
                        json_rpc_error(
                            Value::Null,
                            RequestError::parse_error(format!("invalid JSON: {error}")),
                        ),
                    )?;
                    continue;
                }
            };
            let (response, close) = self.handle(request);
            if let Some(response) = response {
                write_response(&mut stdout, response)?;
            }
            if close {
                break;
            }
        }
        stdout
            .flush()
            .map_err(|error| format!("stdout flush failed: {error}"))
    }

    fn handle(&mut self, request: Value) -> (Option<Value>, bool) {
        let Some(object) = request.as_object() else {
            return (
                Some(json_rpc_error(
                    Value::Null,
                    RequestError::invalid_request("request must be a JSON object"),
                )),
                false,
            );
        };
        if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return (
                Some(json_rpc_error(
                    object.get("id").cloned().unwrap_or(Value::Null),
                    RequestError::invalid_request("jsonrpc must be '2.0'"),
                )),
                false,
            );
        }
        let method = object.get("method").and_then(Value::as_str);
        let id = object.get("id").cloned();
        let Some(method) = method else {
            // A reply from the client needs no answer.
            if object.contains_key("result") || object.contains_key("error") {
                return (None, false);
            }
            return (
                Some(json_rpc_error(
                    id.unwrap_or(Value::Null),
                    RequestError::invalid_request("method is required"),
                )),
                false,
            );
        };
        if id.is_none() {
            // A notification gets no answer, and none of them changes anything.
            return (None, false);
        }
        let id = id.unwrap();
        match method {
            "initialize" => {
                self.initialized = true;
                if let Some(name) = object
                    .get("params")
                    .and_then(|params| params.get("clientInfo"))
                    .and_then(|info| info.get("name"))
                    .and_then(Value::as_str)
                    .filter(|name| !name.trim().is_empty())
                {
                    self.client = name.chars().take(100).collect();
                }
                (
                    Some(json!({
                        "jsonrpc":"2.0",
                        "id":id,
                        "result": {
                            "protocolVersion": PROTOCOL_VERSION,
                            "capabilities": {"tools": {}},
                            "serverInfo": {"name":"kazorbit-local-readonly", "version":"1"},
                            "instructions": INSTRUCTIONS
                        }
                    })),
                    false,
                )
            }
            "tools/list" => {
                if !self.initialized {
                    (
                        Some(json_rpc_error(
                            id,
                            RequestError::invalid_params("initialize must complete first"),
                        )),
                        false,
                    )
                } else {
                    (
                        Some(json_rpc_result(id, json!({"tools": tool_definitions()}))),
                        false,
                    )
                }
            }
            "tools/call" => {
                let result = if !self.initialized {
                    Err(RequestError::invalid_params(
                        "initialize must complete first",
                    ))
                } else {
                    self.call_tool(object.get("params"))
                };
                (
                    Some(match result {
                        Ok(value) => json_rpc_result(id, value),
                        Err(error) => json_rpc_error(id, error),
                    }),
                    false,
                )
            }
            "shutdown" => (Some(json_rpc_result(id, json!({}))), true),
            "ping" => (Some(json_rpc_result(id, json!({}))), false),
            _ => (
                Some(json_rpc_error(
                    id,
                    RequestError::method_not_found(format!("method '{method}' is not available")),
                )),
                false,
            ),
        }
    }

    fn call_tool(&self, params: Option<&Value>) -> Result<Value, RequestError> {
        let params = params
            .and_then(Value::as_object)
            .ok_or_else(|| RequestError::invalid_params("tools/call params must be an object"))?;
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| RequestError::invalid_params("tools/call requires a tool name"))?;
        let arguments = match params.get("arguments") {
            None | Some(Value::Null) => Map::new(),
            Some(Value::Object(arguments)) => arguments.clone(),
            Some(_) => {
                return Err(RequestError::invalid_params(
                    "tool arguments must be an object",
                ))
            }
        };
        if !TOOLS.iter().any(|(tool, _)| *tool == name) {
            return Err(RequestError::invalid_params(format!(
                "tool '{name}' is not allowlisted"
            )));
        }
        let (answer, outcome) = match self.answer(name, &arguments) {
            Ok(result) => (result, "ok"),
            Err(error) => (
                json!({
                    "content": [{"type":"text", "text": error.message}],
                    "isError": true,
                }),
                if error.code == REFUSED {
                    "refused"
                } else {
                    "error"
                },
            ),
        };
        // A record that cannot be written must not stop the answer.
        let _ = crate::record_agent_call(
            &self.catalog_path,
            &self.client,
            name,
            self.asked_about(name, &arguments).as_deref(),
            outcome,
        );
        Ok(answer)
    }

    fn answer(&self, name: &str, arguments: &Map<String, Value>) -> Result<Value, RequestError> {
        // Read on every call, so a change on the Agents page takes effect at once.
        let access = self.catalog.agent_access()?;
        if !access.enabled {
            return Err(RequestError::refused(
                "Agent access is turned off in Kazorbit. The person can turn it on from the Agents page.",
            ));
        }
        if let Some(what) = withheld(name, &access) {
            return Err(RequestError::refused(format!(
                "Kazorbit does not let agents read {what}. The person can allow it on the Agents page."
            )));
        }
        self.run_tool(name, arguments, &access)
    }

    /// The project a call was about, for the person's record. Only ids from
    /// their own library are kept, never whatever text was sent.
    fn asked_about(&self, name: &str, arguments: &Map<String, Value>) -> Option<String> {
        if name == "list_projects" {
            return None;
        }
        match arguments.get("project_id") {
            Some(id) => self
                .catalog
                .get_project(id.as_str()?)
                .ok()
                .flatten()
                .map(|detail| detail.project.id),
            None => match self.shared().ok()?.as_slice() {
                [only] => Some(only.id.clone()),
                _ => None,
            },
        }
    }

    fn run_tool(
        &self,
        name: &str,
        arguments: &Map<String, Value>,
        access: &AgentAccess,
    ) -> Result<Value, RequestError> {
        let data = match name {
            "list_projects" => {
                accept_only(name, arguments, &["query"])?;
                json!(self.list_shared(arguments)?)
            }
            "get_recent_logs" => {
                accept_only(name, arguments, &["project_id", "limit"])?;
                let limit = log_limit(arguments)?;
                let project = self.target(arguments)?;
                json!(self.recent_logs(&project, limit, access)?)
            }
            _ => {
                accept_only(name, arguments, &["project_id"])?;
                let project = self.target(arguments)?;
                match name {
                    "get_project" => json!(self.detail(&project)?),
                    "get_project_health" => {
                        json!(project_health(&project, &self.hidden_inside(&project)?)?)
                    }
                    "list_profiles" => json!(self.detail(&project)?.profiles),
                    "get_service_status" => json!(self.service_status(&project, access)?),
                    "get_release_readiness" => {
                        json!(release_readiness(&project, &self.hidden_inside(&project)?)?)
                    }
                    "get_cleanup_preview" => {
                        json!(cleanup_preview(&project, &self.hidden_inside(&project)?)?)
                    }
                    _ => unreachable!("tool names are checked by the caller"),
                }
            }
        };
        // Everything an agent reads goes through here, whichever tool made it.
        let mut data = data;
        crate::redact_value(&mut data);
        let structured = json!({
            "schema_version": SCHEMA_VERSION,
            "tool": name,
            "data": data,
        });
        Ok(json!({
            "content": [{"type":"text", "text": serde_json::to_string(&structured).map_err(|error| RequestError::internal(error.to_string()))?}],
            "structuredContent": structured,
            "isError": false,
        }))
    }

    /// The projects this connection may answer about.
    fn shared(&self) -> Result<Vec<Project>, RequestError> {
        let ids: HashSet<String> = self.catalog.agent_projects()?.into_iter().collect();
        Ok(self
            .catalog
            .list_projects(None, None, SortOrder::Name)?
            .into_iter()
            .filter(|project| {
                ids.contains(&project.id)
                    && self.only.as_ref().is_none_or(|only| *only == project.id)
            })
            .collect())
    }

    /// Library projects this connection may not see that sit inside one it
    /// may. Nothing about them is given out along with the folder around them.
    fn hidden_inside(&self, project: &Project) -> Result<Vec<PathBuf>, RequestError> {
        let reach: HashSet<String> = self.shared()?.into_iter().map(|p| p.id).collect();
        let around = Path::new(&project.root);
        Ok(self
            .catalog
            .list_projects(None, None, SortOrder::Name)?
            .into_iter()
            .filter(|other| !reach.contains(&other.id))
            .map(|other| PathBuf::from(other.root))
            .filter(|root| root != around && root.starts_with(around))
            .collect())
    }

    /// The shared project a call is about. One that is not shared reads exactly
    /// like one that does not exist.
    fn target(&self, arguments: &Map<String, Value>) -> Result<Project, RequestError> {
        let mut shared = self.shared()?;
        if shared.is_empty() {
            return Err(RequestError::refused(
                "No project is shared with this connection. The person can choose what to share on the Agents page in Kazorbit.",
            ));
        }
        match arguments.get("project_id") {
            Some(id) => {
                let id = id
                    .as_str()
                    .ok_or_else(|| RequestError::invalid_params("project_id must be a string"))?;
                shared
                    .into_iter()
                    .find(|project| project.id == id)
                    .ok_or_else(|| {
                        RequestError::refused(
                            "No shared project has that id. Call list_projects to see what is shared.",
                        )
                    })
            }
            None if shared.len() == 1 => Ok(shared.remove(0)),
            None => Err(RequestError::invalid_params(
                "Several projects are shared, so pass project_id. list_projects shows the ids.",
            )),
        }
    }

    fn list_shared(&self, arguments: &Map<String, Value>) -> Result<Vec<Value>, RequestError> {
        let query = match arguments.get("query") {
            None | Some(Value::Null) => String::new(),
            Some(value) => value
                .as_str()
                .ok_or_else(|| RequestError::invalid_params("query must be a string"))?
                .trim()
                .to_lowercase(),
        };
        let workspaces = self.catalog.list_collections()?;
        Ok(self
            .shared()?
            .into_iter()
            .filter_map(|project| {
                let groups: Vec<&str> = workspaces
                    .iter()
                    .filter(|group| group.project_ids.contains(&project.id))
                    .map(|group| group.name.as_str())
                    .collect();
                let matches = query.is_empty()
                    || [project.name.as_str(), project.root.as_str()]
                        .into_iter()
                        .chain(project.stacks.iter().map(String::as_str))
                        .chain(project.tags.iter().map(String::as_str))
                        .chain(groups.iter().copied())
                        .any(|text| text.to_lowercase().contains(&query));
                matches.then(|| {
                    json!({
                        "id": project.id,
                        "name": project.name,
                        "root": project.root,
                        "stacks": project.stacks,
                        "lifecycle": project.lifecycle,
                        "tags": project.tags,
                        "workspaces": groups,
                    })
                })
            })
            .collect())
    }

    fn detail(&self, project: &Project) -> Result<ProjectDetail, RequestError> {
        let mut detail = self
            .catalog
            .get_project(&project.id)?
            .ok_or_else(|| RequestError::invalid_params("that project is no longer available"))?;
        detail.project.git = not_checked_git_status();
        let hidden = self.hidden_inside(project)?;
        detail
            .components
            .retain(|component| !within(&hidden, &component.root));
        detail
            .profiles
            .retain(|profile| !works_in(&hidden, &profile.cwd, &profile.executable, &profile.args));
        Ok(detail)
    }

    fn service_status(
        &self,
        project: &Project,
        access: &AgentAccess,
    ) -> Result<SupervisionStatus, RequestError> {
        let hidden = self.hidden_inside(project)?;
        let mut status = self
            .catalog
            .service_status_snapshot_without(&project.id, |service| {
                works_in(&hidden, &service.cwd, &service.executable, &service.args)
            })?;
        if !access.logs {
            status
                .services
                .iter_mut()
                .for_each(|service| service.logs.clear());
        }
        Ok(status)
    }

    fn recent_logs(
        &self,
        project: &Project,
        limit: usize,
        access: &AgentAccess,
    ) -> Result<Vec<Value>, RequestError> {
        let status = self.service_status(project, access)?;
        let mut output = Vec::new();
        for service in status.services {
            let lines = redact_and_bound_logs(&service.logs, limit);
            if !lines.is_empty() {
                output.push(json!({"service_id": service.id, "lines": lines}));
            }
        }
        Ok(output)
    }
}
