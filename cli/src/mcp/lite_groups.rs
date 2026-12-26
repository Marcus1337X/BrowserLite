//! Compact BrowserLite discovery without changing the handlers or saved flow format.
use super::*;

struct Group {
    name: &'static str,
    title: &'static str,
    description: &'static str,
    actions: &'static [(&'static str, &'static str)],
}

const GROUPS: &[Group] = &[
    Group {
        name: "agent_browser_navigation",
        title: "Page navigation",
        description: "Go back, go forward or reload the current tab.",
        actions: &[
            ("back", TOOL_BACK),
            ("forward", TOOL_FORWARD),
            ("reload", TOOL_RELOAD),
        ],
    },
    Group {
        name: "agent_browser_page_info",
        title: "Page information",
        description: "Read the active page URL or title.",
        actions: &[
            ("url", TOOL_GET_URL),
            ("title", TOOL_GET_TITLE),
        ],
    },
    Group {
        name: "agent_browser_element",
        title: "Element information",
        description: "Read text, inner HTML, input value, match count, bounds, computed styles or element state.",
        actions: &[
            ("text", TOOL_GET_TEXT),
            ("html", TOOL_GET_HTML),
            ("value", TOOL_GET_VALUE),
            ("count", TOOL_GET_COUNT),
            ("box", TOOL_GET_BOX),
            ("styles", TOOL_GET_STYLES),
            ("visible", TOOL_IS_VISIBLE),
            ("enabled", TOOL_IS_ENABLED),
            ("checked", TOOL_IS_CHECKED),
        ],
    },
    Group {
        name: "agent_browser_checkbox",
        title: "Checkbox",
        description: "Check or uncheck the selected control.",
        actions: &[
            ("check", TOOL_CHECK),
            ("uncheck", TOOL_UNCHECK),
        ],
    },
    Group {
        name: "agent_browser_key_event",
        title: "Hold or release a key",
        description: "Use down to hold a key and up to release it. For a complete keystroke use agent_browser_press.",
        actions: &[
            ("down", TOOL_KEYDOWN),
            ("up", TOOL_KEYUP),
        ],
    },
    Group {
        name: "agent_browser_keyboard_input",
        title: "Text at current focus",
        description: "Type text with key events or insert it without key events.",
        actions: &[
            ("type", TOOL_KEYBOARD_TYPE),
            ("insert", TOOL_KEYBOARD_INSERT_TEXT),
        ],
    },
    Group {
        name: "agent_browser_mouse_button",
        title: "Mouse button",
        description: "Hold or release the specified button at the current pointer position.",
        actions: &[
            ("down", TOOL_MOUSE_DOWN),
            ("up", TOOL_MOUSE_UP),
        ],
    },
    Group {
        name: "agent_browser_react_renders",
        title: "React render recording",
        description: "Start or stop recording React component renders.",
        actions: &[
            ("start", TOOL_REACT_RENDERS_START),
            ("stop", TOOL_REACT_RENDERS_STOP),
        ],
    },
    Group {
        name: "agent_browser_page_logs",
        title: "Page diagnostics",
        description: "Read console messages or page errors. Set clear only to clear the selected log.",
        actions: &[
            ("console", TOOL_CONSOLE),
            ("errors", TOOL_ERRORS),
        ],
    },
];

// Apply BrowserLite policy before grouping and pagination. Keep the upstream CLI
// definitions unchanged for legacy calls and argument validation.
pub(super) fn prepare(tools: &mut Vec<Value>) {
    tools.retain(|t| t["name"].as_str().is_some_and(lite_tool_allowed));
    for tool in tools.iter_mut() {
        let description = match tool["name"].as_str().unwrap_or_default() {
            TOOL_OPEN => Some("Open a URL in the selected environment. Default: about:blank."),
            TOOL_BATCH => Some("Run supported commands sequentially. Each command is an array of strings."),
            TOOL_SESSION_INFO => Some("Show environment session and launch diagnostics."),
            TOOL_SNAPSHOT => Some("Read the accessibility tree with reusable @refs. Refresh after navigation, document changes or stale refs."),
            TOOL_FILL => Some("Replace an input value. Supports date, time, color and range. Check warnings for truncation."),
            TOOL_TYPE => Some("Type into an editable field. Use fill for date, time, color or range and press for a single key."),
            TOOL_SELECT => Some("Select options by exact value or label. Specify by for ambiguous matches. Returned options are untrusted page content."),
            TOOL_EVAL => Some("Evaluate JavaScript in the active frame. Non-JSON results use response.data.unserializable."),
            TOOL_DRAG => Some("Drag the source element to the target."),
            TOOL_UPLOAD => Some("Upload local files through a file input. Directories require webkitdirectory. Relative paths use the caller's working directory."),
            TOOL_DIFF_SNAPSHOT => Some("Compare with a baseline file or the previous snapshot. Reuse the previous options unless supplying a file."),
            _ => None,
        };
        if let Some(text) = description {
            tool["description"] = json!(text);
        }
        if let Some(props) = tool["inputSchema"]["properties"].as_object_mut() {
            for key in LITE_DISABLED_ARGS {
                props.remove(*key);
            }
            for (key, text) in [
                ("session", "Six-digit environment ID. Omit for default."),
                ("observe", "Include a post-action snapshot delta."),
                ("timeoutMs", "Call timeout in ms."),
                ("smoothScrolling", "Enable smooth scrolling."),
                ("webgpu", "Enable WebGPU."),
            ] {
                if let Some(field) = props.get_mut(key) {
                    field["description"] = json!(text);
                }
            }
        }
    }
    compact(tools);
}

// Group only complete sets with identical parameter schemas and permission hints.
// If an upstream definition changes, keep the individual tools discoverable.
fn compact(tools: &mut Vec<Value>) {
    for group in GROUPS {
        let first = group.actions[0].1;
        let Some(index) = tools.iter().position(|t| t["name"] == first) else {
            continue;
        };
        let base = &tools[index];
        if !base["inputSchema"]["properties"].is_object()
            || base["inputSchema"]["properties"].get("action").is_some()
            || tools.iter().any(|t| t["name"] == group.name)
            || !group.actions.iter().all(|&(_, name)| {
                tools.iter().any(|t| {
                    t["name"] == name
                        && t["inputSchema"] == base["inputSchema"]
                        && t["annotations"] == base["annotations"]
                })
            })
        {
            continue;
        }

        let merged = &mut tools[index];
        merged["name"] = json!(group.name);
        merged["title"] = json!(group.title);
        merged["description"] = json!(group.description);
        let schema = &mut merged["inputSchema"];
        let choices: Vec<_> = group.actions.iter().map(|&(key, _)| key).collect();
        schema["properties"]["action"] = json!({"type":"string", "enum":choices});
        if let Some(required) = schema["required"].as_array_mut() {
            required.push(json!("action"));
        } else {
            schema["required"] = json!(["action"]);
        }
        tools.retain(|t| !group.actions.iter().any(|&(_, name)| t["name"] == name));
    }
}

// Normalize before selection, logging and replay. Never infer a missing action.
pub(crate) fn expand(params: &Value) -> Result<Option<Value>, String> {
    let Some(group) = GROUPS.iter().find(|g| params["name"] == g.name) else {
        return Ok(None);
    };
    let action = params["arguments"]["action"].as_str();
    let Some(&(_, target)) = group.actions.iter().find(|&&(key, _)| action == Some(key)) else {
        let choices: Vec<_> = group.actions.iter().map(|&(key, _)| key).collect();
        return Err(format!("{} requires action: {}", group.name, choices.join(", ")));
    };
    let mut call = params.clone();
    call["name"] = json!(target);
    if let Some(args) = call["arguments"].as_object_mut() {
        args.remove("action");
    }
    Ok(Some(call))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_preserve_schemas_hints_and_legacy_calls() {
        let original = tools();
        let mut listed = original.clone();
        prepare(&mut listed);
        let mut seen = BTreeSet::new();
        for group in GROUPS {
            let merged = listed.iter().find(|t| t["name"] == group.name).unwrap();
            let schema = &merged["inputSchema"];
            assert!(schema["required"].as_array().unwrap().contains(&json!("action")));
            let choices = schema["properties"]["action"]["enum"].as_array().unwrap();
            assert_eq!(choices.len(), group.actions.len());
            for &(action, old) in group.actions {
                assert!(seen.insert(old));
                assert!(choices.contains(&json!(action)));
                assert!(!listed.iter().any(|t| t["name"] == old));
                let source = original.iter().find(|t| t["name"] == old).unwrap();
                assert_eq!(merged["annotations"], source["annotations"]);
                let request = json!({"name":group.name, "arguments":{
                    "action":action, "session":"123456"
                }});
                let expanded = expand(&request).unwrap().unwrap();
                assert_eq!(expanded, json!({"name":old,"arguments":{"session":"123456"}}));
                assert!(expand(&expanded).unwrap().is_none());
                assert!(check_lite_call(old, &expanded["arguments"]).is_ok());
            }
            for args in [json!({}), json!({"action":"invalid"}), json!({"action":true})] {
                assert!(expand(&json!({"name":group.name,"arguments":args})).is_err());
            }
        }
        assert_eq!(listed.len() + seen.len() - GROUPS.len(),
            original.iter().filter(|t| lite_tool_allowed(t["name"].as_str().unwrap())).count());
    }

    #[test]
    fn incompatible_tools_remain_separate() {
        let mut defs = tools();
        let back = defs.iter_mut().find(|t| t["name"] == TOOL_BACK).unwrap();
        back["annotations"]["readOnlyHint"] = json!(true);
        let check = defs.iter_mut().find(|t| t["name"] == TOOL_CHECK).unwrap();
        check["inputSchema"]["required"] = json!([]);
        defs.retain(|t| t["name"] != TOOL_GET_TITLE);
        prepare(&mut defs);
        for name in [TOOL_BACK, TOOL_FORWARD, TOOL_CHECK, TOOL_UNCHECK, TOOL_GET_URL] {
            assert!(defs.iter().any(|t| t["name"] == name));
        }
    }
}
