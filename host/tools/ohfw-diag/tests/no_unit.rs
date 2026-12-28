// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! This public version opens no real unit. No case here opens or lists a USB device.
use std::process::Command;

// TRLC-LINKS: REQ-FW-041
#[test]
fn without_a_simulator_every_command_is_refused() {
    let commands = [
        "",
        "hello",
        "headers",
        "card",
        "copies",
        "pins",
        "entry",
        "crc 0",
        "loader 16 x",
        "unlock",
        "unlock x.hxf",
    ];
    for c in commands {
        let o = Command::new(env!("CARGO_BIN_EXE_ohfw-diag"))
            .args(c.split_whitespace())
            .output()
            .unwrap();
        let e = String::from_utf8_lossy(&o.stderr);
        assert_eq!(o.status.code(), Some(1), "{c}: {e}");
        assert!(e.contains("does not open a real unit"), "{c}: {e}");
        assert!(o.stdout.is_empty(), "{c}");
    }
}
