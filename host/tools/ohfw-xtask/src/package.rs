// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Simulator package (spec 01): records 0/1 = our host image, 2 = our DSP boot stream (or a
//! placeholder), 3 = the panel firmware from the owner's own package, unchanged, 4–15 = hxpkg
//! placeholders. hxpkg lints placeholders as errors for a device target, so this package can
//! never be written to a unit.
use crate::build::{contains, STAND_IN_MARK};
use crate::{read, write, Ctx};
use hxpkg::archive::{parse_version, Archive, Record, RecordHead};
use hxpkg::lint;
use hxpkg::package::{Package, Stream};
use std::path::{Path, PathBuf};

/// Package version (one word for all records: the start-up check needs equal versions).
pub const VERSION: &str = "0.1.0";

/// The owner's update package, only when `OHFW_VENDOR_HXF` names it: nothing searches for one.
// TRLC-LINKS: REQ-FW-021
pub fn vendor_package() -> Option<PathBuf> {
    std::env::var_os("OHFW_VENDOR_HXF").map(PathBuf::from)
}

/// The stand-in for the panel's program is for the simulator's own option, never for a record.
// TRLC-LINKS: REQ-FW-020, REQ-FW-024
fn without_stand_in(records: &[Record]) -> Result<(), String> {
    match records.iter().find(|r| contains(&r.image, STAND_IN_MARK)) {
        Some(r) => Err(format!(
            "record {} contains the stand-in for the panel",
            r.index
        )),
        None => Ok(()),
    }
}

/// Record 3 of the owner's package (spec 06 §2.1 header + image, as stored), checked.
// TRLC-LINKS: REQ-FW-021
// ENGMODEL-LINKS: DO-FW-PARTITION
fn panel_record(p: &Path) -> Result<(Vec<u8>, u32), String> {
    let pkg = Package::parse(&read(p)?).map_err(|e| format!("{}: {e}", p.display()))?;
    let r = pkg
        .archive
        .record(3)
        .ok_or("owner package has no record 3")?;
    let problems = hxpkg::images::check_panel(&r.image);
    if !problems.is_empty() {
        return Err(format!("owner record 3: {}", problems.join("; ")));
    }
    let h = hxpkg::images::panel_header(&r.image).ok_or("record 3 header")?;
    Ok((r.image.clone(), h.version))
}

/// The package must be refused for a unit: hxpkg's device lint has to report placeholder
/// errors (records 4–15). This tool has no unit target at all; this check keeps a package it
/// writes from ever passing as unit-ready (REQ-FW-020, ADR-FW-SIMULATOR-ONLY).
// TRLC-LINKS: REQ-FW-020
// ENGMODEL-LINKS: FLOW-FW-UNIT-LOAD
pub fn simulator_only(pkg: &Package) -> Result<(), String> {
    let dev = lint::lint(
        pkg,
        &lint::Context {
            for_device: true,
            ..Default::default()
        },
    );
    let placeholders = dev
        .errors()
        .filter(|f| f.rule == lint::Rule::Placeholder)
        .count();
    if placeholders == 0 {
        return Err(String::from(
            "package has no placeholder records: refusing to write a unit-ready package \
             (this firmware is NOT INSTALLABLE: it replaces records 0/1, where the update \
             mode lives, and has no spec 08 §7 update service yet)",
        ));
    }
    Ok(())
}

/// A program for the panel's processor that does nothing: `b .` at its entry point.
// TRLC-LINKS: REQ-FW-021
fn idle_panel() -> Vec<u8> {
    const ENTRY: usize = 16 + 0xC0;
    let mut v = hxpkg::images::synth::panel_image(0);
    v[ENTRY..ENTRY + 2].copy_from_slice(&0xE7FEu16.to_le_bytes());
    hxpkg::images::fix_panel(&mut v);
    v
}

/// The panel firmware and its version, kept for the simulator in target/ (never in the
/// repository). Without an update package of the owner there is none: the panel's switches,
/// knobs and lights are dead in the simulator then, and the rest runs.
// TRLC-LINKS: REQ-FW-021
fn panel(ctx: &Ctx) -> Result<Option<(Vec<u8>, u32)>, String> {
    let _ = std::fs::remove_file(ctx.panel_image());
    let Some(p) = vendor_package() else {
        return Ok(None);
    };
    let r = panel_record(&p)?;
    write(&ctx.panel_image(), &r.0)?;
    Ok(Some(r))
}

// TRLC-LINKS: REQ-FW-020, REQ-FW-021, REQ-FW-022
// ENGMODEL-LINKS: FLOW-FW-BUILD, EVT-BUILD, DO-FW-PARTITION, DO-FW-ENGINE-IMAGE
pub fn package(ctx: &Ctx, dsp: Option<String>) -> Result<(), String> {
    let v = parse_version(VERSION).map_err(|e| e.to_string())?;
    let host = read(&ctx.out.join("host.img"))?;
    let panel = panel(ctx)?;
    let (panel, version) = panel.unwrap_or_else(|| (idle_panel(), 0));
    let e = |e: hxpkg::Error| e.to_string();
    let rec = |index, kind, image| {
        let head = RecordHead {
            index,
            version: v,
            kind,
        };
        Record::new(head, image).map_err(e)
    };
    let mut recs = vec![rec(0, 2, host.clone())?, rec(1, 3, host)?];
    recs.push(match &dsp {
        Some(p) => {
            let mut d = read(&PathBuf::from(p))?;
            d.resize(d.len().div_ceil(4) * 4, 0);
            rec(2, 6, d)?
        }
        None => lint::placeholder(2, v),
    });
    recs.push(rec(3, 6, panel)?);
    recs.extend((4..16).map(|i| lint::placeholder(i, v)));
    without_stand_in(&recs)?;
    let pkg = Package::new(Archive::new(recs));
    let rep = lint::lint(
        &pkg,
        &lint::Context {
            unit_panel_version: Some(version),
            ..Default::default()
        },
    );
    if rep.has_errors() {
        for f in rep.errors() {
            eprintln!("lint: {f}");
        }
        return Err("package lint errors".into());
    }
    simulator_only(&pkg)?;
    let bytes = pkg.to_bytes(Some(Stream::Level(6))).map_err(e)?;
    write(&ctx.out.join("ohfw-sim.hxf"), &bytes)?;
    eprintln!(
        "ohfw-sim.hxf: {} bytes, panel version {version:#010x}",
        bytes.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // TRLC-LINKS: REQ-FW-021
    fn the_idle_panel_program_is_a_valid_image() {
        assert!(hxpkg::images::check_panel(&idle_panel()).is_empty());
    }

    #[test]
    // TRLC-LINKS: REQ-FW-020, REQ-FW-024
    fn no_record_holds_the_stand_in_for_the_panel() {
        let v = parse_version(VERSION).unwrap();
        let records = |image: &[u8]| {
            let head = RecordHead {
                index: 3,
                version: v,
                kind: 6,
            };
            vec![
                lint::placeholder(2, v),
                Record::new(head, image.to_vec()).unwrap(),
            ]
        };
        assert_eq!(without_stand_in(&records(&idle_panel())), Ok(()));
        let hidden = [&[0u8; 7][..], STAND_IN_MARK, &[0u8; 2]].concat();
        let refused = without_stand_in(&records(&hidden)).unwrap_err();
        assert_eq!(refused, "record 3 contains the stand-in for the panel");
    }

    // TRLC-LINKS: REQ-FW-020
    #[test]
    fn packages_are_never_unit_ready() {
        let v = parse_version(VERSION).unwrap();
        let sim = Package::new(Archive::new(
            (0..16).map(|i| lint::placeholder(i, v)).collect(),
        ));
        assert!(simulator_only(&sim).is_ok());
        let real: Vec<Record> = (0..16)
            .map(|i| {
                let kind = hxpkg::partition::for_record(i).map_or(6, |p| p.kind);
                Record::new(
                    RecordHead {
                        index: i,
                        version: v,
                        kind,
                    },
                    vec![0x5A; 64],
                )
                .unwrap()
            })
            .collect();
        assert!(simulator_only(&Package::new(Archive::new(real))).is_err());
    }
}
