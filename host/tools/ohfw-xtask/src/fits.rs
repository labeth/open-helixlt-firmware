// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Whether a chain of built sound modules fits the unit, by the unit's own placement.
use crate::read;
use ohfw_app::bench::Unit;
use ohfw_app::engine::place::Split;
use ohfw_app::engine::plan::{plan, Source};
use ohfw_app::files::Kind;
use ohfw_app::fixture::{self, MemFiles};
use ohfw_app::library::Open;
use ohfw_app::preset::{Block, Data, ItemId, Preset, GUITAR};
use ohfw_screen::Param;
use std::path::PathBuf;

/// The file of a sound, and whether the input of its block is set to stereo.
type Sound = (Vec<u8>, bool);

/// What stands before the file of a sound with its input set to stereo.
const STEREO: &str = "stereo:";

/// A block of a module that plays the response `ir` in every control that takes one.
// TRLC-LINKS: REQ-FW-297
fn block(open: &Open, stereo: bool, ir: ItemId) -> Block {
    let is_response = |p: &Param| p.data_kind() == Some(Kind::Ir.code());
    let controls = (0..).zip(&open.params).filter(|(_, p)| is_response(p));
    let data = controls.map(|(param, _)| Data {
        param,
        item: ir,
        name: "Response".into(),
    });
    Block {
        data: data.collect(),
        stereo,
        ..open.block()
    }
}

/// The split of a preset whose guitar part has the sounds `files`, in this order.
// TRLC-LINKS: REQ-FW-297
fn split(files: &[Sound]) -> Result<Split, String> {
    let mut mem = MemFiles::default();
    files.iter().for_each(|(data, _)| {
        mem.add(Kind::Module, data);
    });
    mem.add(Kind::Ir, &fixture::ir("Response", 2048));
    let mut unit = Unit::with(mem);
    let app = &mut unit.app;
    // the library is in the order of the titles, the names of the files in memory in that of `files`
    let mut items: Vec<_> = app.library.modules().map(|(i, _)| i).collect();
    items.sort_by_key(|i| &i.file.name);
    let ids: Vec<_> = items.iter().map(|i| i.id).collect();
    if ids.len() != files.len() {
        let refused = app.library.refused();
        return Err(format!(
            "{} of {} modules: {refused:?}",
            ids.len(),
            files.len()
        ));
    }
    let ir = app.library.of(Kind::Ir).next().ok_or("no response")?.id;
    while app
        .shelf
        .open_one(ids.iter(), (&app.library, &mut unit.files))
    {}
    let mut p = Preset::empty("Chain");
    for (at, (id, (_, stereo))) in (0..).zip(ids.iter().zip(files)) {
        let open = app.shelf.get(id).ok_or("a module cannot be read")?;
        if !p.insert((GUITAR, at), block(open, *stereo, ir)) {
            return Err(format!("a part has no room for sound {}", at + 1));
        }
    }
    let from = Source {
        shelf: &app.shelf,
        library: &app.library,
    };
    plan(&p, from)
}

/// A sound as it is named on the command line: its file, after `stereo:` if its input is stereo.
// TRLC-LINKS: REQ-FW-297
fn sound(arg: &str) -> Result<Sound, String> {
    let file = arg.strip_prefix(STEREO);
    let data = read(&PathBuf::from(file.unwrap_or(arg)))?;
    Ok((data, file.is_some()))
}

/// Prints what both DSPs have to do for the chain, in percent of an audio block, or fails with the
/// reason why it does not fit. The unit takes no chain over 90 %.
// TRLC-LINKS: REQ-FW-297
pub fn fits(sounds: &[String]) -> Result<(), String> {
    let files: Result<Vec<_>, _> = sounds.iter().map(|s| sound(s)).collect();
    let s = split(&files?)?;
    for (dsp, (l, permille)) in (1..).zip(s.loads.iter().zip(s.permille())) {
        println!(
            "dsp {dsp}: {}.{} % of a block, {} instructions, {} words",
            permille / 10,
            permille % 10,
            l.code,
            l.internal
        );
    }
    println!("sounds on DSP 1: {}", s.first[GUITAR as usize]);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ohfw_screen::samples;

    // TRLC-LINKS: REQ-FW-297
    fn drive(name: &str, cycles: u32) -> Sound {
        let mut m = fixture::module(&samples::DRIVE);
        (m.provenance.title, m.cycles) = (name.into(), cycles);
        (fixture::file(&m), false)
    }

    /// `n` different drives of `cycles` each.
    // TRLC-LINKS: REQ-FW-297
    fn chain(n: u8, cycles: u32) -> Vec<Sound> {
        (0..n)
            .map(|k| drive(&format!("drive{k}"), cycles))
            .collect()
    }

    #[test]
    // TRLC-LINKS: REQ-FW-297
    fn a_chain_is_split_over_both_dsps() {
        let s = split(&chain(10, 40_000)).unwrap();
        assert_eq!(s.first[GUITAR as usize], 5);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-297
    fn a_response_counts_where_a_sound_can_play_one() {
        let cycles = |s| {
            let mut m = fixture::module(s);
            m.cycles = 1000;
            let split = split(&[(fixture::file(&m), false)]).unwrap();
            split.loads.map(|l| l.cycles).iter().sum::<u32>()
        };
        let more = cycles(&samples::IRCAB) - cycles(&samples::DRIVE);
        assert_eq!(more, soundpack::limits::IR_CYCLES);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-297, REQ-FW-299
    fn a_drive_behind_a_stereo_sound_costs_twice_only_when_it_is_set_to_stereo() {
        let chorus = (fixture::file(&fixture::module(&samples::CHORUS)), false);
        let cycles = |stereo| {
            let drive = (drive("drive", 100_000).0, stereo);
            let split = split(&[chorus.clone(), drive]).unwrap();
            split.loads.map(|l| l.cycles).iter().sum::<u32>()
        };
        let more = cycles(true) - cycles(false);
        assert!((100_000..110_000).contains(&more), "{more}");
    }

    #[test]
    // TRLC-LINKS: REQ-FW-297
    fn the_order_is_that_of_the_files() {
        let files = [drive("z", 150_000), drive("a", 50_000), drive("b", 50_000)];
        assert_eq!(split(&files).unwrap().first[GUITAR as usize], 1);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-297
    fn a_chain_over_ninety_percent_is_refused() {
        let why = split(&chain(10, 60_000)).unwrap_err();
        assert!(why.contains("processor time"), "{why}");
    }

    #[test]
    // TRLC-LINKS: REQ-FW-297
    fn a_file_that_is_no_module_is_named() {
        let mut files = chain(2, 1000);
        files[1].0.truncate(40);
        assert!(split(&files).unwrap_err().starts_with("1 of 2 modules"));
    }
}
