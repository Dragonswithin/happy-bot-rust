//! What the tool catalog says differently on Windows.
//!
//! `catalog.json` describes every tool the way Linux needs it. `catalog-windows.json`
//! holds only the descriptions that name something Windows calls otherwise or does
//! not have, and under `without` the arguments that have no effect there. `apply`
//! puts them in place once, when the catalog is first read.
use serde_json::Value;

/// Replace descriptions of tools and of their arguments, and drop arguments.
pub(super) fn apply(catalog: &mut Value) {
    let changes: Value =
        serde_json::from_str(include_str!("catalog-windows.json")).expect("bundled tool wording");
    for (tool, change) in changes.as_object().expect("tools by name") {
        let entry = &mut catalog[tool];
        assert!(entry.is_object(), "{tool} is not in the catalog");
        if change["description"].is_string() {
            entry["description"] = change["description"].clone();
        }
        for (name, text) in change["parameters"].as_object().into_iter().flatten() {
            let argument = &mut entry["parameters"]["properties"][name];
            assert!(argument.is_object(), "{tool} has no {name}");
            argument["description"] = text.clone();
        }
        for name in change["without"].as_array().into_iter().flatten() {
            let name = name.as_str().expect("the name of an argument");
            let arguments = entry["parameters"]["properties"].as_object_mut();
            let gone = arguments.and_then(|all| all.remove(name));
            assert!(gone.is_some(), "{tool} has no {name}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_change_finds_its_place() {
        let read = || -> Value { serde_json::from_str(include_str!("catalog.json")).unwrap() };
        let (before, mut after) = (read(), read());
        apply(&mut after);
        assert_ne!(before["trash_path"], after["trash_path"]);
        assert_eq!(before["calculate"], after["calculate"]);
        let place = &after["list_trash"]["parameters"]["properties"]["mount_point"];
        assert_eq!(
            place["description"],
            r"Only what was on this drive, such as D:\"
        );
        let state = &after["set_window_state"]["parameters"]["properties"];
        assert!(state["minimized"].is_object() && state["fullscreen"].is_null());
        // No tool may require an argument that is gone.
        for (name, tool) in after.as_object().unwrap() {
            for needed in tool["parameters"]["required"]
                .as_array()
                .into_iter()
                .flatten()
            {
                let known = &tool["parameters"]["properties"][needed.as_str().unwrap()];
                assert!(known.is_object(), "{name} {needed}");
            }
        }
        // Nothing but that may differ.
        let names = |catalog: &Value| -> Vec<_> {
            let tools = catalog.as_object().unwrap().iter();
            tools
                .map(|(name, tool)| (name.clone(), tool["risk"].clone(), tool["group"].clone()))
                .collect()
        };
        assert_eq!(names(&before), names(&after));
    }
}
