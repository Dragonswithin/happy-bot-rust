//! What the tool catalog says differently on Windows.
//!
//! `catalog.json` describes every tool the way Linux needs it. `catalog-windows.json`
//! holds only the descriptions that name something Windows calls otherwise or does
//! not have. `apply` puts them in place once, when the catalog is first read.
use serde_json::Value;

/// Replace descriptions of tools and of their arguments.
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
        // Nothing but the wording may differ.
        let names = |catalog: &Value| -> Vec<_> {
            let tools = catalog.as_object().unwrap().iter();
            tools
                .map(|(name, tool)| (name.clone(), tool["risk"].clone(), tool["group"].clone()))
                .collect()
        };
        assert_eq!(names(&before), names(&after));
    }
}
