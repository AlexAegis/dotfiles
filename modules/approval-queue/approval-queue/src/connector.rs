use std::path::Path;

use command_center_api::{Actions, Field, FieldValue};
use serde_json::{Map, Value};

use crate::{
    entry::Entry,
    judge_deadlines::TimedDecline,
    review_policy::{ApprovalScope, ReviewPolicy},
};

const SANDBOX_SHELL: &str = "OpenCode: shell (sandbox)";
const HOST_SHELL: &str = "OpenCode: shell (host)";

impl Entry {
    pub(crate) fn review_policy(&self) -> ReviewPolicy {
        match self.host.as_str() {
            "claude-code" => claude_code(&self.mode, &self.tool, &self.input),
            "opencode" => opencode(&self.mode, &self.tool, &self.input),
            #[cfg(test)]
            "test-shell" => test_connector::policy(self),
            _ => ReviewPolicy::MANUAL,
        }
    }

    #[must_use]
    pub fn actions(&self) -> Actions {
        self.review_policy()
            .actions(self.judge.as_ref(), self.list_only)
    }

    fn nested_command(&self) -> Option<&str> {
        match (self.host.as_str(), self.tool.as_str()) {
            ("opencode", SANDBOX_SHELL | HOST_SHELL) => shell_command(&self.input),
            _ => None,
        }
    }

    pub(crate) fn summary(&self) -> serde_json::Result<String> {
        self.nested_command()
            .or_else(|| {
                ["command", "file_path"]
                    .into_iter()
                    .find_map(|name| self.input.get(name).and_then(Value::as_str))
            })
            .map_or_else(|| serde_json::to_string(&self.input), |s| Ok(s.to_owned()))
    }

    pub(crate) fn fields(&self) -> Vec<Field> {
        let text = |name: &str| self.input.get(name).and_then(Value::as_str);
        let edit = self.tool == "Edit"
            && !self.input.contains_key("change")
            && text("old_string").is_some()
            && text("new_string").is_some();
        let command = self.nested_command();
        let mut fields = Vec::new();
        if let Some(command) = command {
            fields.push(Field {
                name: "arguments.command".into(),
                value: FieldValue::Command(command.into()),
            });
        }
        fields.extend(self.input.iter().filter_map(|(name, value)| {
            let mut field = name.clone();
            let value = match (self.tool.as_str(), name.as_str(), value) {
                (_, "arguments", Value::Object(args)) if command.is_some() => {
                    let mut rest = args.clone();
                    rest.remove("command");
                    if rest.is_empty() {
                        return None;
                    }
                    FieldValue::Structured(Value::Object(rest).to_string())
                }
                ("Bash", "command", Value::String(command)) => FieldValue::Command(command.clone()),
                ("Write", "content", Value::String(content)) => FieldValue::File {
                    path: text("file_path").unwrap_or_default().into(),
                    content: content.clone(),
                },
                (_, "old_string", Value::String(before)) if edit => {
                    field = "change".into();
                    FieldValue::Edit {
                        before: before.clone(),
                        after: text("new_string")?.into(),
                    }
                }
                (_, "new_string", _) if edit => return None,
                (_, _, Value::String(text)) => FieldValue::Text(text.clone()),
                _ => FieldValue::Structured(value.to_string()),
            };
            Some(Field { name: field, value })
        }));
        fields
    }
}

fn claude_code(mode: &str, tool: &str, input: &Map<String, Value>) -> ReviewPolicy {
    let shell = tool == "Bash"
        && input
            .get("command")
            .and_then(Value::as_str)
            .is_some_and(|command| !command.trim().is_empty());
    ReviewPolicy {
        approval: if shell && mode == "auto" {
            ApprovalScope::Once
        } else {
            ApprovalScope::Manual
        },
        decline: match mode {
            "auto" | "bypassPermissions" => TimedDecline::DangerousOrSuspicious,
            _ => TimedDecline::Dangerous,
        },
        ..ReviewPolicy::MANUAL
    }
}

fn opencode(mode: &str, tool: &str, input: &Map<String, Value>) -> ReviewPolicy {
    ReviewPolicy {
        approval: if mode == "safe-once" && bound_shell(tool, input) {
            ApprovalScope::Once
        } else {
            ApprovalScope::Manual
        },
        batch_rejection: true,
        legacy_controls: mode == "default",
        ..ReviewPolicy::MANUAL
    }
}

fn shell_command(input: &Map<String, Value>) -> Option<&str> {
    input.get("arguments")?.get("command")?.as_str()
}

fn is_bound_host_command(command: &str) -> bool {
    if command.contains([';', '&', '|', '<', '>', '`', '$', '\n', '\r']) {
        return false;
    }
    let mut words = command.split_ascii_whitespace();
    matches!(
        (words.next(), words.next()),
        (Some("aegis_worktree"), Some("remove")) | (Some("git"), Some("push"))
    )
}

fn bound_shell(tool: &str, input: &Map<String, Value>) -> bool {
    let expected_mode = match tool {
        SANDBOX_SHELL => "sandbox",
        HOST_SHELL => "host",
        _ => return false,
    };
    let Some(command) = shell_command(input) else {
        return false;
    };
    if tool == HOST_SHELL && !is_bound_host_command(command) {
        return false;
    }
    let Some(execution) = input.get("execution") else {
        return false;
    };
    input.get("action").and_then(Value::as_str) == Some("aegis_hook_ask")
        && !command.trim().is_empty()
        && !command.contains('\0')
        && input
            .get("resources")
            .and_then(Value::as_array)
            .is_some_and(
                |resources| matches!(resources.as_slice(), [resource] if resource == command),
            )
        && execution["mode"] == expected_mode
        && execution["cwd"]
            .as_str()
            .is_some_and(|cwd| !cwd.contains('\0') && Path::new(cwd).is_absolute())
}

#[cfg(test)]
mod test_connector;
