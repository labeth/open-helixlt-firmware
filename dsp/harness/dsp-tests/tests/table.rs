//! proto/blocks.toml (the table the host and the editor generate from) against the class
//! tables compiled into the SHARC image.

use dsp_tests::run;

/// One class of the image (its words `w` from `_shim_class`) against its blocks.toml row.
fn check_class(rows: &[toml::Value], w: &[u32]) {
    let row = rows
        .iter()
        .find(|r| r["type"].as_integer() == Some(w[0] as i64))
        .unwrap_or_else(|| panic!("type {} not in blocks.toml", w[0]));
    let name = row["name"].as_str().unwrap();
    assert_eq!(
        row["inputs"].as_integer(),
        Some(w[1] as i64),
        "{name} inputs"
    );
    assert_eq!(
        row["outputs"].as_integer(),
        Some(w[2] as i64),
        "{name} outputs"
    );
    let empty = vec![];
    let ps = row
        .get("param")
        .and_then(|p| p.as_array())
        .unwrap_or(&empty);
    assert_eq!(ps.len(), w[3] as usize, "{name}: parameter count");
    for (k, p) in ps.iter().enumerate() {
        check_param(name, p, &w[4 + 4 * k..8 + 4 * k]);
    }
}

/// One parameter of class `name` (its blocks.toml entry `p`) against its four words in the
/// image (min, max, default, flags).
fn check_param(name: &str, p: &toml::Value, cw: &[u32]) {
    let f = |key: &str| {
        p[key]
            .as_float()
            .unwrap_or_else(|| p[key].as_integer().unwrap() as f64) as f32
    };
    let c = |j: usize| f32::from_bits(cw[j]);
    let pn = p["name"].as_str().unwrap();
    for (j, key) in ["min", "max", "default"].iter().enumerate() {
        assert!(
            (f(key) - c(j)).abs() <= 1e-4 * c(j).abs().max(1.0),
            "{name}.{pn} {key}: toml {} C {}",
            f(key),
            c(j)
        );
    }
    let flags = cw[3];
    assert_eq!(
        p["smooth"].as_bool().unwrap(),
        flags & 1 != 0,
        "{name}.{pn} smooth"
    );
    assert_eq!(
        p["int"].as_bool().unwrap(),
        flags & 2 != 0,
        "{name}.{pn} int"
    );
}

// TRLC-LINKS: REQ-FW-010
#[test]
fn blocks_toml_matches_the_image() {
    let text = std::fs::read_to_string(run::dsp_dir().join("proto/blocks.toml")).unwrap();
    let t: toml::Table = text.parse().unwrap();
    let rows = t["block"].as_array().unwrap();
    let mut d = run::dsp();
    let buf = d.alloc(sound_bench::sim::Bank::B2, 4 + 4 * 40);
    let mut n_image = 0;
    let mut seen = vec![];
    for i in 0.. {
        let (_, n) = d.call_ret("_shim_class", &[i, buf]).unwrap();
        if n == 0 {
            break;
        }
        n_image += 1;
        let w = d.read_u32(buf, n as usize);
        check_class(rows, &w);
        seen.push(w[0]);
    }
    eprintln!(
        "{n_image} classes in the image, {} rows in blocks.toml",
        rows.len()
    );
    for r in rows {
        let ty = r["type"].as_integer().unwrap() as u32;
        assert!(
            seen.contains(&ty),
            "{} in blocks.toml but not in the image",
            r["name"]
        );
    }
}
