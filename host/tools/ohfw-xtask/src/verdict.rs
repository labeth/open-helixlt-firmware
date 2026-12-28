// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Rules by which the simulator judges the runs of a power-cut sweep of the rescue image (`helixlt-sim
//! --verdict`, `hxupdate sweep-run`): the owner's rules for the maker's firmware (`OHFW_VENDOR_RULES`, with
//! its addresses: never in this repository) and the addresses of this build. `ohfw-xtask rescue` writes
//! them next to the package:
//!
//! - `rescue-install.rules`: the card ends with the rescue image, so its service is `normal-boot`;
//! - `rescue-way-back.rules`: the card ends with the maker's firmware.
//!
//! Both programs lie at the same addresses of the SRAM, so an address of ours can also be reached by the
//! maker's code. `maker-image` is the first instruction of the maker's image, which ours never executes; a run
//! that has reached it does not count as a start of the rescue image. No rule for the rescue
//! image ends a run: the tool's session with it comes after its start, and the tool ends the run.
use std::ops::Range;

/// What the rules need of a build.
pub struct Build<'a> {
    /// Lines that name the package and the image.
    pub hashes: &'a [String],
    /// Where its code lies.
    pub code: Range<u32>,
    /// Start of the service.
    pub service: u32,
    /// Entry of the maker's image.
    pub maker: u32,
}

const NORMAL: &str = "normal-boot";

/// The rules of the install and of the way back.
// TRLC-LINKS: REQ-FW-024
pub fn rules(base: &str, b: &Build) -> Result<[String; 2], String> {
    let (service, maker) = (b.service & !1, b.maker & !1);
    if b.code.contains(&maker) || !b.code.contains(&service) {
        return Err(format!(
            "{maker:#010x}, the entry of the maker's image, does not tell the two images apart"
        ));
    }
    let start = format!("milestone {NORMAL} ");
    if base.lines().filter(|l| l.starts_with(&start)).count() != 1 {
        return Err(format!("the maker's rules need one line `{start}...`"));
    }
    let head: String = b.hashes.iter().map(|h| format!("# {h}\n")).collect();
    let own = |name: &str| {
        format!(
            "\n# the rescue image\nmilestone maker-image pc {maker:#010x}\n\
             milestone rescue-service pc {service:#010x}\n\
             recovered when {name},usb-attached unless maker-image\n"
        )
    };
    let uses =
        |l: &&str| l.starts_with(&start) || l.starts_with(&format!("recovered when {NORMAL}"));
    let others: String = base
        .lines()
        .filter(|l| !uses(l))
        .map(|l| format!("{l}\n"))
        .collect();
    let normal = format!("milestone {NORMAL} pc {service:#010x}\n");
    Ok([
        format!("{head}{others}{}{normal}", own(NORMAL)),
        format!("{head}{base}{}", own("rescue-service")),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "milestone update-mode-forced pc 0x28000010\n\
        milestone normal-boot pc 0x28000020\n\
        recovered when update-mode-forced,usb-attached\n\
        recovered when normal-boot,usb-attached unless update-mode-bootfail stop\n";

    // TRLC-LINKS: REQ-FW-024
    #[test]
    fn a_run_of_the_makers_code_is_no_start_of_ours() {
        let hashes = ["package 12".to_string()];
        let b = |service, maker| Build {
            hashes: &hashes,
            code: 0x1000..0x2000,
            service,
            maker,
        };
        let (inside, outside) = (0x1004, 0xE4);
        let [install, back] = rules(BASE, &b(inside | 1, outside | 1)).unwrap();
        assert!(install.starts_with("# package 12\n") && back.starts_with("# package 12\n"));
        assert_eq!(install.matches("milestone normal-boot ").count(), 1);
        assert!(install.contains(&format!("milestone normal-boot pc {inside:#010x}\n")));
        assert!(install.contains("recovered when normal-boot,usb-attached unless maker-image\n"));
        assert!(install.contains("update-mode-forced pc") && !install.contains("0x28000020"));
        assert!(back.contains(BASE));
        assert!(back.contains("recovered when rescue-service,usb-attached unless maker-image\n"));
        assert!(rules(BASE, &b(inside, inside + 2)).is_err(), "in our code");
        assert!(rules("", &b(inside, outside)).is_err());
    }
}
