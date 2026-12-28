//! Every GitHub Actions workflow file must parse as YAML and have `on` and `jobs`: GitHub
//! silently runs nothing for a workflow it cannot load, so a parse error turns CI off unseen.

use std::fs;
use std::path::{Path, PathBuf};
use yaml_rust2::{Yaml, YamlLoader};

fn repo_root() -> PathBuf {
    let mut d = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    while !d.join(".git").exists() {
        assert!(d.pop(), "no repository root above the policy crate");
    }
    d
}

/// Why a workflow file cannot be loaded by GitHub: a parse error or a missing top-level key.
fn workflow_problems(p: &Path) -> Vec<String> {
    let text = fs::read_to_string(p).expect("read workflow");
    let docs = match YamlLoader::load_from_str(&text) {
        Err(err) => return vec![format!("{}: {err}", p.display())],
        Ok(docs) => docs,
    };
    let doc = docs.first().cloned().unwrap_or(Yaml::Null);
    ["on", "jobs"]
        .into_iter()
        .filter(|key| doc[*key].is_badvalue())
        .map(|key| format!("{}: no top-level `{key}`", p.display()))
        .collect()
}

// TRLC-LINKS: REQ-FW-030
#[test]
fn workflow_files_parse() {
    let dir = repo_root().join(".github/workflows");
    let mut seen = 0;
    let mut bad = Vec::new();
    for e in fs::read_dir(&dir).expect("read .github/workflows") {
        let p = e.expect("directory entry").path();
        let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("");
        if ext != "yml" && ext != "yaml" {
            continue;
        }
        seen += 1;
        bad.extend(workflow_problems(&p));
    }
    assert!(seen > 0, "no workflow files in {}", dir.display());
    assert!(
        bad.is_empty(),
        "workflow files GitHub cannot load: {bad:#?}"
    );
}
