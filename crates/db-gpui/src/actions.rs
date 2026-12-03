//! One registry supplies keyboard bindings, menus, help and command actions.
use gpui_kit::*;

actions!(
    workbench,
    [
        ExecuteQuery,
        SelectNextOccurrence,
        CancelQuery,
        NewQuery,
        CloseQuery,
        SaveQuery,
        SaveQueryAs,
        OpenQuery,
        NewConnection,
        EditConnection,
        Connect,
        Disconnect,
        ShowCommands,
        ShowSettings,
        ShowDrivers,
        ToggleTheme,
        NextQuery,
        PreviousQuery,
        FocusNext,
        Commit,
        Rollback,
        FetchNext,
        CopyResult,
        CopyGridSelection,
        EditTableCell,
        Quit,
    ]
);

pub struct ActionInfo {
    pub name: &'static str,
    pub mac: &'static str,
    pub windows: &'static str,
    pub action: fn() -> Box<dyn Action>,
}
impl ActionInfo {
    pub fn shortcut(&self) -> &'static str {
        if cfg!(target_os = "macos") {
            self.mac
        } else {
            self.windows
        }
    }
}

pub fn registry() -> Vec<ActionInfo> {
    vec![
        ActionInfo {
            name: "Add selection for next occurrence",
            mac: "ctrl-g",
            windows: "alt-j",
            action: || Box::new(SelectNextOccurrence),
        },
        ActionInfo {
            name: "Manage JDBC drivers",
            mac: "",
            windows: "",
            action: || Box::new(ShowDrivers),
        },
        ActionInfo {
            name: "Execute selected SQL / statement",
            mac: "cmd-enter",
            windows: "ctrl-enter",
            action: || Box::new(ExecuteQuery),
        },
        ActionInfo {
            name: "Cancel running query",
            mac: "cmd-f2",
            windows: "ctrl-f2",
            action: || Box::new(CancelQuery),
        },
        ActionInfo {
            name: "Find action",
            mac: "cmd-shift-a",
            windows: "ctrl-shift-a",
            action: || Box::new(ShowCommands),
        },
        ActionInfo {
            name: "Save SQL file",
            mac: "cmd-s",
            windows: "ctrl-s",
            action: || Box::new(SaveQuery),
        },
        ActionInfo {
            name: "Save SQL file as",
            mac: "cmd-shift-s",
            windows: "ctrl-shift-s",
            action: || Box::new(SaveQueryAs),
        },
        ActionInfo {
            name: "Open SQL file",
            mac: "cmd-o",
            windows: "ctrl-o",
            action: || Box::new(OpenQuery),
        },
        ActionInfo {
            name: "New SQL tab",
            mac: "cmd-t",
            windows: "ctrl-t",
            action: || Box::new(NewQuery),
        },
        ActionInfo {
            name: "Close SQL tab",
            mac: "cmd-w",
            windows: "ctrl-w",
            action: || Box::new(CloseQuery),
        },
        ActionInfo {
            name: "Next SQL tab",
            mac: "cmd-shift-]",
            windows: "alt-right",
            action: || Box::new(NextQuery),
        },
        ActionInfo {
            name: "Previous SQL tab",
            mac: "cmd-shift-[",
            windows: "alt-left",
            action: || Box::new(PreviousQuery),
        },
        ActionInfo {
            name: "Settings",
            mac: "cmd-,",
            windows: "ctrl-alt-s",
            action: || Box::new(ShowSettings),
        },
        ActionInfo {
            name: "Focus next pane",
            mac: "f6",
            windows: "f6",
            action: || Box::new(FocusNext),
        },
        ActionInfo {
            name: "Copy selected result",
            mac: "cmd-shift-c",
            windows: "ctrl-shift-c",
            action: || Box::new(CopyResult),
        },
        ActionInfo {
            name: "New connection",
            mac: "",
            windows: "",
            action: || Box::new(NewConnection),
        },
        ActionInfo {
            name: "Edit selected connection",
            mac: "",
            windows: "",
            action: || Box::new(EditConnection),
        },
        ActionInfo {
            name: "Connect current tab",
            mac: "",
            windows: "",
            action: || Box::new(Connect),
        },
        ActionInfo {
            name: "Disconnect current tab",
            mac: "",
            windows: "",
            action: || Box::new(Disconnect),
        },
        ActionInfo {
            name: "Commit transaction",
            mac: "",
            windows: "",
            action: || Box::new(Commit),
        },
        ActionInfo {
            name: "Roll back transaction",
            mac: "",
            windows: "",
            action: || Box::new(Rollback),
        },
        ActionInfo {
            name: "Fetch next result page",
            mac: "",
            windows: "",
            action: || Box::new(FetchNext),
        },
        ActionInfo {
            name: "Toggle light / dark theme",
            mac: "",
            windows: "",
            action: || Box::new(ToggleTheme),
        },
        ActionInfo {
            name: "Quit DB Workbench",
            mac: "cmd-q",
            windows: "alt-f4",
            action: || Box::new(Quit),
        },
    ]
}

pub fn init(overrides: &std::collections::BTreeMap<String, String>, cx: &mut App) {
    cx.bind_keys([KeyBinding::new("f2", EditTableCell, Some("ResultGrid"))]);
    cx.bind_keys([KeyBinding::new(
        "ctrl-c",
        CopyGridSelection,
        Some("ResultGrid"),
    )]);
    #[cfg(target_os = "macos")]
    cx.bind_keys([KeyBinding::new(
        "cmd-c",
        CopyGridSelection,
        Some("ResultGrid"),
    )]);
    for entry in registry() {
        let shortcut = overrides
            .get(entry.name)
            .map(String::as_str)
            .unwrap_or(entry.shortcut());
        if !shortcut.is_empty() {
            let context =
                KeyBindingContextPredicate::parse("Workbench").expect("static key context");
            if let Ok(binding) = KeyBinding::load(
                shortcut,
                (entry.action)(),
                Some(std::rc::Rc::new(context)),
                false,
                None,
                cx,
            ) {
                cx.bind_keys([binding]);
            }
        }
    }
}
