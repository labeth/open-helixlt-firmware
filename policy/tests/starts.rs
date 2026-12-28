// ENGMODEL-OWNER-UNIT: FU-FW-POLICY
//! What can lock a unit is not changed without a run of all images that hang (docs/failed-starts.md).
use repo_policy::{repo_root, starts_digest};
use std::fs;

// TRLC-LINKS: REQ-FW-382
#[test]
fn the_shared_start_was_tried_with_every_image_that_hangs() {
    let root = repo_root();
    let now = starts_digest(&root).unwrap();
    let tried = fs::read_to_string(root.join("host/tests/starts.digest")).unwrap_or_default();
    assert_eq!(
        tried.trim(),
        now,
        "a part of the start that both ways share has changed: run `ohfw-xtask starts` and copy \
         target/ohfw/starts.digest to host/tests/"
    );
}

/// The document names every file of the list.
// TRLC-LINKS: REQ-FW-382
#[test]
fn the_document_names_what_is_shared() {
    let root = repo_root();
    let list = fs::read_to_string(root.join("host/tests/starts-shared.txt")).unwrap();
    let doc = fs::read_to_string(root.join("docs/failed-starts.md")).unwrap();
    let files = list.lines().filter(|l| !l.starts_with('#'));
    for path in files.filter_map(|l| l.split_whitespace().next()) {
        assert!(doc.contains(&format!("`{path}`")), "{path}");
    }
}
