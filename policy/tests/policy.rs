// ENGMODEL-OWNER-UNIT: FU-FW-POLICY
//! Repository policy tests (see the crate README).

use repo_policy::{fnv1a, repo_root, tracked_files, without_notice};
use std::collections::BTreeSet;
use std::fs;

const LICENCE: &str = "GPL-3.0-or-later";

/// Sibling repositories checked out next to this one (CI and the local workspace).
const SIBLINGS: &[&str] = &[
    "open-helixlt-sim",
    "open-sharc-toolchain",
    "open-helixlt-sdk",
    "open-helixlt-sounds",
    "open-helixlt-firmware",
];

/// Hashes of vendor and vendor-product names, exact case (FNV-1a 64 of the name).
const VENDOR_HASHES: &[u64] = &[
    0xe881f8063fb32e49,
    0x695e3e6014116e69,
    0x787c15b5462dcb23,
    0x8c9476c0a9893a43,
    0x7999fc7a8c006fb6,
    0xf5df852869b720d6,
    0x28b8e4eece31a676,
    0x8113b1128068068c,
    0x478e087bf59703ac,
    0x0b7bc596b2df93ff,
    0xfda1bca6851457fb,
    0x397df863b4bb579b,
    0xd314bb9a83a5971b,
    0xca93255d13dd08eb,
    0xead17086492da759,
    0x6d36b717fe4d62f9,
    0xe57ff0846630b2b4,
    0x030ce9044a2b14d4,
];

// TRLC-LINKS: REQ-FW-030
#[test]
fn licence_fields() {
    let root = repo_root();
    let lic = fs::read_to_string(root.join("LICENSE")).unwrap_or_default();
    assert!(
        lic.contains("GNU GENERAL PUBLIC LICENSE") && lic.contains("Version 3"),
        "LICENSE must be the GPL version 3 text"
    );
    let bad: Vec<String> = tracked_files()
        .into_iter()
        .filter(|f| f.ends_with("Cargo.toml") && !licensed(&root.join(f)))
        .collect();
    assert!(bad.is_empty(), "packages not under {LICENCE}: {bad:?}");
}

/// A manifest without a package, or whose package is under the repository's licence.
fn licensed(manifest: &std::path::Path) -> bool {
    let t = fs::read_to_string(manifest).unwrap();
    !t.contains("[package]")
        || t.contains("license.workspace = true")
        || t.contains(&format!("license = \"{LICENCE}\""))
}

/// The own files under another licence than the repository's, each with its licence. Each one is named in
/// the README with its reason (ADR-FW-ONE-LICENCE).
const OTHER_LICENCES: &[(&str, &str)] = &[("dsp/engine/hw_crt0.s", "MIT")];

/// The licence that a file states for itself in its first lines: `SPDX-License-Identifier: X` in any
/// comment, Faust's `declare license "X";`, or the sentence that some files had instead.
// TRLC-LINKS: REQ-FW-030
fn stated_licence(text: &str) -> Option<&str> {
    let keys = ["SPDX-License-Identifier:", "declare license \""];
    let stated = |line| keys.iter().find_map(|k| Some(str::split_once(line, k)?.1));
    text.lines().take(15).find_map(|line| match stated(line) {
        Some(rest) => rest.trim_start().split([' ', '"']).next(),
        None => line.contains("MIT licence.").then_some("MIT"),
    })
}

// TRLC-LINKS: REQ-FW-030
#[test]
fn a_stated_licence_is_found_in_each_kind_of_comment() {
    for (text, licence) in [
        ("#!/bin/sh\n# SPDX-License-Identifier: MIT\n", Some("MIT")),
        ("/* SPDX-License-Identifier: ISC */", Some("ISC")),
        (
            "declare name \"a\";\ndeclare license \"Zlib\";",
            Some("Zlib"),
        ),
        ("/* Our own design. MIT licence. */", Some("MIT")),
        ("// no word about it", None),
    ] {
        assert_eq!(stated_licence(text), licence, "{text}");
    }
}

/// Every file that states a licence states the repository's, but for the exceptions, and each exception
/// is there and is named in the README.
// TRLC-LINKS: REQ-FW-030
#[test]
fn files_state_one_licence() {
    let root = repo_root();
    let (mut stated, mut bad) = (0, Vec::new());
    for f in tracked_files() {
        let text = fs::read_to_string(root.join(&f)).unwrap_or_default();
        let Some(found) = stated_licence(&text) else {
            continue;
        };
        stated += 1;
        let due = OTHER_LICENCES.iter().find(|(file, _)| *file == f);
        if found != due.map_or(LICENCE, |(_, licence)| *licence) {
            bad.push(format!("{f}: {found}"));
        }
    }
    assert!(stated > 50, "only {stated} files state a licence");
    assert!(bad.is_empty(), "files under another licence: {bad:?}");
    let readme = fs::read_to_string(root.join("README.md")).unwrap();
    for (file, licence) in OTHER_LICENCES {
        assert!(
            root.join(file).is_file() && readme.contains(file) && readme.contains(licence),
            "{file} ({licence}) must exist and be named in README.md"
        );
    }
}

/// Every package.json of our own states the repository's licence.
// TRLC-LINKS: REQ-FW-030
#[test]
fn node_packages_state_the_licence() {
    let files = tracked_files();
    let own: Vec<_> = files
        .iter()
        .filter(|f| f.ends_with("package.json"))
        .collect();
    assert!(!own.is_empty(), "no package.json was found");
    for f in own {
        let text = fs::read_to_string(repo_root().join(f)).unwrap();
        assert!(
            text.contains(&format!("\"license\": \"{LICENCE}\"")),
            "{f} does not state {LICENCE}"
        );
    }
}

/// Licences GPLv3 cannot include, and AGPL-3.0, which needs a decision of its own (ADR-FW-GPL-COMPATIBLE-CODE).
const REFUSED_LICENCES: &[&str] = &["GPL-2.0-only", "AGPL-", "CC-BY-NC", "LicenseRef-"];

/// The licence identifiers of the `allow` list in deny.toml.
// TRLC-LINKS: REQ-FW-030
fn allowed_licences(deny: &str) -> Vec<&str> {
    deny.lines()
        .skip_while(|l| !l.starts_with("allow = ["))
        .take_while(|l| !l.starts_with(']'))
        .filter_map(|l| l.trim().strip_prefix('"')?.split('"').next())
        .collect()
}

// TRLC-LINKS: REQ-FW-030
#[test]
fn licence_list_is_gpl3_compatible() {
    let deny = fs::read_to_string(repo_root().join("deny.toml")).unwrap();
    let allowed = allowed_licences(&deny);
    assert!(allowed.contains(&LICENCE), "deny.toml must allow {LICENCE}");
    let bad: Vec<_> = allowed
        .iter()
        .filter(|a| REFUSED_LICENCES.iter().any(|r| a.starts_with(r)))
        .collect();
    assert!(
        bad.is_empty(),
        "deny.toml allows licences that GPLv3 cannot include: {bad:?}"
    );
    assert!(
        !deny.contains("exceptions"),
        "a licence exception needs a decision"
    );
}

/// The crates of a Cargo.lock that come from a registry.
// TRLC-LINKS: REQ-FW-030
fn registry_crates(lock: &str) -> Vec<String> {
    let text = fs::read_to_string(repo_root().join(lock)).unwrap();
    let packages = text.split("[[package]]").filter_map(registry_crate);
    packages.map(str::to_string).collect()
}

/// This repository has no Cargo.lock at its root, but one for each workspace.
// TRLC-LINKS: REQ-FW-030
#[test]
fn dependencies_recorded() {
    let root = repo_root();
    // A crate pulled in through a sibling repository's path dependency is recorded by that sibling.
    let mut listed = fs::read_to_string(root.join("docs/third-party.md")).unwrap();
    for sib in SIBLINGS {
        listed += &fs::read_to_string(root.join("..").join(sib).join("docs/third-party.md"))
            .unwrap_or_default();
    }
    let files = tracked_files();
    let locks = files.iter().filter(|f| f.ends_with("Cargo.lock"));
    let used: BTreeSet<String> = locks.flat_map(|f| registry_crates(f)).collect();
    assert!(used.len() > 50, "only {} crates found", used.len());
    let missing: Vec<_> = used
        .iter()
        .filter(|name| !listed.contains(&format!("`{name}`")))
        .collect();
    assert!(
        missing.is_empty(),
        "registry crates missing from docs/third-party.md: {missing:?}"
    );
}

/// The name of a Cargo.lock package entry that comes from a registry.
fn registry_crate(pkg: &str) -> Option<&str> {
    let name = pkg
        .lines()
        .find_map(|l| l.strip_prefix("name = \""))
        .map(|s| s.trim_end_matches('"'))?;
    pkg.contains("source = \"registry+").then_some(name)
}

/// Whether a word, or a word with the next one (spaced or joined), is a vendor name.
fn vendor_at(words: &[&str], i: usize) -> bool {
    let mut cands = vec![words[i].to_string()];
    if i + 1 < words.len() {
        cands.push(format!("{} {}", words[i], words[i + 1]));
        cands.push(format!("{}{}", words[i], words[i + 1]));
    }
    cands.iter().any(|c| VENDOR_HASHES.contains(&fnv1a(c)))
}

/// How many vendor names a line holds.
fn vendor_hits(line: &str) -> usize {
    let words: Vec<&str> = line
        .split(|c: char| !(c.is_alphanumeric() || c == '-'))
        .filter(|w| !w.is_empty())
        .collect();
    (0..words.len()).filter(|&i| vendor_at(&words, i)).count()
}

/// The text of a tracked file the vendor-name check reads (not binary, not huge).
fn checked_text(path: &std::path::Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    if bytes.len() > 8 << 20 || bytes.contains(&0) {
        return None;
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The notice is let through in its own file, and only word for word.
// TRLC-LINKS: REQ-FW-031
#[test]
fn only_the_notice_may_name_the_maker() {
    let readme = fs::read_to_string(repo_root().join("README.md")).expect("the README");
    let rest = without_notice("README.md", &readme);
    assert!(rest.len() < readme.len(), "the README lacks the notice");
    assert_eq!(rest.lines().count(), readme.lines().count());
    assert_eq!(without_notice("docs/ci.md", &readme), readme);
    let changed = readme.replace("not affiliated", "affiliated");
    assert_eq!(without_notice("README.md", &changed), changed);
}

// TRLC-LINKS: REQ-FW-031
#[test]
fn no_vendor_names() {
    let root = repo_root();
    let mut hits = Vec::new();
    for f in tracked_files() {
        let Some(text) = checked_text(&root.join(&f)) else {
            continue;
        };
        for (n, line) in without_notice(&f, &text).lines().enumerate() {
            let k = vendor_hits(line);
            hits.extend(std::iter::repeat_n(format!("{f}:{}", n + 1), k));
        }
    }
    assert!(hits.is_empty(), "vendor names found: {hits:?}");
}

/// The project's own data: letters and symbols of the screen, which generate.py beside them draws from a free typeface
/// (docs/third-party.md).
const FONTS: [&str; 8] = ["icons20", "icons28", "icons48", "s", "m", "l", "xl", "xxl"];

// TRLC-LINKS: REQ-FW-021, REQ-FW-031
fn is_font(file: &str) -> bool {
    let name = file.strip_prefix("host/crates/ohfw-gfx/fonts/");
    let name = name.and_then(|n| n.strip_suffix(".bin"));
    name.is_some_and(|n| FONTS.contains(&n))
}

// TRLC-LINKS: REQ-FW-021, REQ-FW-031
#[test]
fn no_firmware_or_content_files() {
    const BANNED_EXT: &[&str] = &[
        ".hxf", ".bin", ".img", ".ldr", ".dxe", ".doj", ".dlb", ".nam", ".wav", ".aif", ".aiff",
        ".flac", ".pcap", ".pcapng", ".sal", ".elf", ".hex",
    ];
    let mut bad = Vec::new();
    for f in tracked_files().into_iter().filter(|f| !is_font(f)) {
        let low = f.to_lowercase();
        let in_build_dir = low.split('/').any(|p| p == "target");
        if in_build_dir || BANNED_EXT.iter().any(|e| low.ends_with(e)) {
            bad.push(f);
        }
    }
    bad.truncate(20);
    assert!(
        bad.is_empty(),
        "firmware, content or build files are tracked: {bad:?}"
    );
}

/// Files that define or test the assembler's loop-check switch itself.
const LOOP_CHECK_DEFINITIONS: &[&str] = &[];

/// Files the loop-check rule does not read: the switch's definitions, the policy and the model.
fn loop_check_exempt(f: &str) -> bool {
    LOOP_CHECK_DEFINITIONS.contains(&f)
        || ["crates/repo-policy/", "policy/", "model/"]
            .iter()
            .any(|p| f.starts_with(p))
}

/// A line that switches the hardware-loop check off without a reviewed PGR exception.
fn disables_loop_check(line: &str) -> bool {
    let off =
        line.contains("--no-loop-check") || line.replace(' ', "").contains("no_loop_check:true");
    off && !(line.contains("PGR ") && line.contains("loop-check exception (reviewed"))
}

/// A build script, CI workflow or tool call must not switch off the hardware-loop restriction
/// check (PGR 4-54..4-74), unless the same line names the PGR exception and carries
/// `loop-check exception (reviewed`.
// TRLC-LINKS: REQ-FW-013
#[test]
fn hardware_loop_check_not_disabled() {
    let root = repo_root();
    let mut bad = Vec::new();
    for f in tracked_files()
        .into_iter()
        .filter(|f| !loop_check_exempt(f))
    {
        let Ok(text) = fs::read_to_string(root.join(&f)) else {
            continue;
        };
        bad.extend(
            text.lines()
                .enumerate()
                .filter(|(_, line)| disables_loop_check(line))
                .map(|(n, _)| format!("{f}:{}", n + 1)),
        );
    }
    assert!(
        bad.is_empty(),
        "hardware-loop check switched off without a reviewed PGR exception: {bad:?}"
    );
}
