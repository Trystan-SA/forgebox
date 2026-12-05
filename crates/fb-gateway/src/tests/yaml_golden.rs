//! `tests/fixtures/automation_yaml/*.yaml` were produced by the Go
//! `automationToYAML` (yaml.v3) from the `*.json` records next to them; the
//! Rust writer must reproduce them byte for byte.

use std::path::PathBuf;

use fb_sdk::AutomationRecord;

use crate::automation_yaml::automation_to_yaml;

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/automation_yaml")
}

#[test]
fn matches_go_output() {
    let mut checked = 0;
    let mut entries: Vec<_> = std::fs::read_dir(fixtures())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    entries.sort();
    let mut failures = Vec::new();
    for json_path in entries {
        let record: AutomationRecord =
            serde_json::from_str(&std::fs::read_to_string(&json_path).unwrap()).unwrap();
        let want = std::fs::read_to_string(json_path.with_extension("yaml")).unwrap();
        let got = automation_to_yaml(&record).unwrap();
        if got != want {
            let first_diff = got
                .lines()
                .zip(want.lines())
                .enumerate()
                .find(|(_, (g, w))| g != w)
                .map(|(i, (g, w))| format!("line {}: got {g:?}, want {w:?}", i + 1))
                .unwrap_or_else(|| {
                    format!(
                        "length: got {} lines, want {}",
                        got.lines().count(),
                        want.lines().count()
                    )
                });
            failures.push(format!("{}: {first_diff}", json_path.display()));
        }
        checked += 1;
    }
    assert!(checked >= 10, "fixtures missing");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn invalid_stored_json_is_an_error() {
    let record = AutomationRecord {
        nodes: "{bad".into(),
        ..AutomationRecord::default()
    };
    assert!(
        automation_to_yaml(&record)
            .unwrap_err()
            .to_string()
            .starts_with("parse nodes: ")
    );
    let record = AutomationRecord {
        edges: "{}".into(),
        ..AutomationRecord::default()
    };
    assert!(
        automation_to_yaml(&record)
            .unwrap_err()
            .to_string()
            .starts_with("parse edges: ")
    );
}
