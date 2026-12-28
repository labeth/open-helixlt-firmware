// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Render pages on the PC (same code as the unit) into `target/ohfw/preview/*.png`.
use crate::{write, Ctx};
use ohfw_app::bench::Unit;
use ohfw_app::scenes;
use ohfw_gfx::{Canvas, List, HEIGHT, WIDTH};
use std::path::Path;

// TRLC-LINKS: REQ-FW-259
fn shot(u: &Unit, dir: &Path, name: &str) -> Result<(), String> {
    let mut fb = vec![0u16; WIDTH * HEIGHT];
    let mut l = List::default();
    ohfw_app::ui::draw(&mut l, &u.app);
    l.draw(&mut Canvas::new(&mut fb, WIDTH));
    let png = crate::png::encode_x1555(WIDTH, HEIGHT, &fb);
    write(&dir.join(format!("{name}.png")), &png)
}

// TRLC-LINKS: REQ-FW-259
pub fn preview(ctx: &Ctx) -> Result<(), String> {
    let dir = ctx.out.join("preview");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut result = Ok(());
    scenes::all(&mut |u, name| {
        let r = shot(u, &dir, name);
        result = std::mem::replace(&mut result, Ok(())).and(r);
    });
    eprintln!("previews in {}", dir.display());
    result
}
