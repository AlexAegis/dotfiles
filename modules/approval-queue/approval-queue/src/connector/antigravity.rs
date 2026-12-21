use std::path::Path;

use command_center_api::{Field, FieldValue};
use serde_json::{Map, Value};

use super::is_bound_host_command;
use crate::{
    judge_deadlines::TimedDecline,
    review_policy::{ApprovalScope, ReviewPolicy},
};

pub(super) fn policy(
    mode: &str,
    tool: &str,
    input: &Map<String, Value>,
    folder: &str,
) -> ReviewPolicy {
    let approval = if mode == "safe-once" && bound_shell(tool, input, folder) {
        ApprovalScope::Once
    } else {
        ApprovalScope::ManualWhenListOpen
    };
    ReviewPolicy {
        approval,
        decline: TimedDecline::Dangerous,
        ..ReviewPolicy::MANUAL
    }
}

pub(super) fn summary(tool: &str, input: &Map<String, Value>) -> Option<String> {
    if tool == "run_command"
        && let Some(command) = input.get("CommandLine").and_then(Value::as_str)
    {
        return Some(if is_outside_sandbox(input) {
            format!("Run outside sandbox: {command}")
        } else {
            command.to_owned()
        });
    }
    ["CommandLine", "Path", "TargetFile", "AbsolutePath"]
        .into_iter()
        .find_map(|name| input.get(name).and_then(Value::as_str))
        .map(str::to_owned)
}

pub(super) fn fields(tool: &str, input: &Map<String, Value>) -> Vec<Field> {
    let text = |name: &str| input.get(name).and_then(Value::as_str);
    let has_change = input.contains_key("change");
    let edit_single = tool == "edit_file"
        && !has_change
        && text("Target").is_some()
        && text("Replacement").is_some();
    let replace_single = tool == "replace_file_content"
        && !has_change
        && text("TargetContent").is_some()
        && text("ReplacementContent").is_some();
    let mut fields = Vec::new();
    if tool == "run_command" {
        prepend_command_fields(input, &mut fields);
    }
    for (name, value) in input {
        match (tool, name.as_str(), value) {
            ("run_command", "CommandLine", Value::String(_)) => {}
            ("write_file", "Content", Value::String(content)) => {
                push_file_field(&mut fields, name, text("Path"), content);
            }
            ("write_to_file", "CodeContent", Value::String(content)) => {
                push_file_field(&mut fields, name, text("TargetFile"), content);
            }
            ("edit_file", "Target", Value::String(before)) if edit_single => {
                push_single_edit(&mut fields, before, text("Replacement"));
            }
            ("edit_file", "Replacement", _) if edit_single => {}
            ("edit_file", "Edits", Value::Array(items)) if !has_change => {
                push_edit_list(
                    &mut fields,
                    name,
                    value,
                    items,
                    "Target",
                    "Replacement",
                    false,
                );
            }
            ("replace_file_content", "TargetContent", Value::String(before)) if replace_single => {
                push_single_edit(&mut fields, before, text("ReplacementContent"));
            }
            ("replace_file_content", "ReplacementContent", _) if replace_single => {}
            ("multi_replace_file_content", "ReplacementChunks", Value::Array(items))
                if !has_change =>
            {
                push_edit_list(
                    &mut fields,
                    name,
                    value,
                    items,
                    "TargetContent",
                    "ReplacementContent",
                    true,
                );
            }
            (_, _, Value::String(text)) => fields.push(Field {
                name: name.clone(),
                value: FieldValue::Text(text.clone()),
            }),
            _ => fields.push(Field {
                name: name.clone(),
                value: FieldValue::Structured(value.to_string()),
            }),
        }
    }
    fields
}

fn prepend_command_fields(input: &Map<String, Value>, fields: &mut Vec<Field>) {
    if is_outside_sandbox(input) {
        fields.push(Field {
            name: "sandbox".into(),
            value: FieldValue::Text("Run outside sandbox".into()),
        });
    }
    if let Some(command) = input.get("CommandLine").and_then(Value::as_str) {
        fields.push(Field {
            name: "CommandLine".into(),
            value: FieldValue::Command(command.into()),
        });
    }
}

fn push_file_field(fields: &mut Vec<Field>, name: &str, path: Option<&str>, content: &str) {
    fields.push(Field {
        name: name.to_owned(),
        value: FieldValue::File {
            path: path.unwrap_or_default().into(),
            content: content.to_owned(),
        },
    });
}

fn push_single_edit(fields: &mut Vec<Field>, before: &str, after: Option<&str>) {
    if let Some(after) = after {
        fields.push(Field {
            name: "change".into(),
            value: FieldValue::Edit {
                before: before.to_owned(),
                after: after.into(),
            },
        });
    }
}

fn push_edit_list(
    fields: &mut Vec<Field>,
    name: &str,
    raw: &Value,
    items: &[Value],
    before_key: &str,
    after_key: &str,
    with_chunk_meta: bool,
) {
    if let Some(edits) = edit_fields(items, before_key, after_key, with_chunk_meta) {
        fields.extend(edits);
    } else {
        fields.push(Field {
            name: name.to_owned(),
            value: FieldValue::Structured(raw.to_string()),
        });
    }
}

fn is_outside_sandbox(input: &Map<String, Value>) -> bool {
    match input.get("BypassSandbox") {
        Some(Value::Bool(true)) => true,
        Some(Value::String(s)) if s == "true" => true,
        _ => {
            input
                .get("execution")
                .and_then(|value| value.get("mode"))
                .and_then(Value::as_str)
                == Some("host")
        }
    }
}

fn is_absolute_without_nul(path: &str) -> bool {
    !path.contains('\0') && Path::new(path).is_absolute()
}

fn bound_shell(tool: &str, input: &Map<String, Value>, folder: &str) -> bool {
    if tool != "run_command" {
        return false;
    }
    let Some(command) = input.get("CommandLine").and_then(Value::as_str) else {
        return false;
    };
    if command.trim().is_empty() || command.contains('\0') || !is_absolute_without_nul(folder) {
        return false;
    }
    if let Some(cwd) = input.get("Cwd")
        && !cwd.as_str().is_some_and(is_absolute_without_nul)
    {
        return false;
    }
    let bypass = match input.get("BypassSandbox") {
        None => false,
        Some(Value::Bool(flag)) => *flag,
        Some(_) => return false,
    };
    let Some(execution) = input.get("execution").and_then(Value::as_object) else {
        return false;
    };
    match execution.get("mode").and_then(Value::as_str) {
        Some("sandbox") => {
            !bypass && matches!(execution.get("bound_host"), None | Some(Value::Bool(false)))
        }
        Some("host") => {
            execution.get("bound_host") == Some(&Value::Bool(true))
                && is_bound_host_command(command)
        }
        _ => false,
    }
}

fn edit_fields(
    items: &[Value],
    before_key: &str,
    after_key: &str,
    with_chunk_meta: bool,
) -> Option<Vec<Field>> {
    if items.is_empty() {
        return None;
    }
    let mut result = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let obj = item.as_object()?;
        let allowed_keys = if with_chunk_meta {
            obj.keys().all(|key| {
                matches!(
                    key.as_str(),
                    "TargetContent"
                        | "ReplacementContent"
                        | "StartLine"
                        | "EndLine"
                        | "AllowMultiple"
                )
            })
        } else {
            obj.len() == 2
        };
        if !allowed_keys {
            return None;
        }
        let before = obj.get(before_key)?.as_str()?;
        let after = obj.get(after_key)?.as_str()?;
        let base = if items.len() == 1 {
            "change".to_owned()
        } else {
            format!("change {}", index + 1)
        };
        let name = if with_chunk_meta {
            chunk_label(base, obj)?
        } else {
            base
        };
        result.push(Field {
            name,
            value: FieldValue::Edit {
                before: before.into(),
                after: after.into(),
            },
        });
    }
    Some(result)
}

fn chunk_label(base: String, obj: &Map<String, Value>) -> Option<String> {
    let mut tags = Vec::new();
    let start = match obj.get("StartLine") {
        None => None,
        Some(value) => Some(value.as_u64()?),
    };
    let end = match obj.get("EndLine") {
        None => None,
        Some(value) => Some(value.as_u64()?),
    };
    match (start, end) {
        (Some(start), Some(end)) => tags.push(format!("L{start}-L{end}")),
        (Some(start), None) => tags.push(format!("L{start}..")),
        (None, Some(end)) => tags.push(format!("..L{end}")),
        (None, None) => {}
    }
    match obj.get("AllowMultiple") {
        None | Some(Value::Bool(false)) => {}
        Some(Value::Bool(true)) => tags.push("allow multiple".to_owned()),
        Some(_) => return None,
    }
    if tags.is_empty() {
        Some(base)
    } else {
        Some(format!("{base} ({})", tags.join(", ")))
    }
}
