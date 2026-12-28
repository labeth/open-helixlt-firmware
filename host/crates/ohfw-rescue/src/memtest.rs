// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! SDRAM test before the vendor image is loaded (docs/rescue-image.md §3).

/// Word access to the memory under test.
pub trait Memory {
    fn read(&self, addr: u32) -> u32;
    fn write(&mut self, addr: u32, v: u32);
}

/// Write every word of `from..to` with its own address, then with the complement, and read all
/// of them back each time. A bad cell and an address that wraps round inside the range both
/// show; so the range starts at the first address of the memory. The content is lost.
// TRLC-LINKS: REQ-FW-040
pub fn passes<M: Memory>(m: &mut M, from: u32, to: u32) -> bool {
    [0, u32::MAX].into_iter().all(|flip| {
        for a in (from..to).step_by(4) {
            m.write(a, a ^ flip);
        }
        (from..to).step_by(4).all(|a| m.read(a) == a ^ flip)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `lines`: address lines that work; `stuck`: a cell and the bits that stay 0 or 1.
    struct Ram {
        cells: Vec<u32>,
        lines: u32,
        stuck: Option<(usize, u32, u32)>,
    }

    impl Ram {
        fn at(&self, a: u32) -> usize {
            ((a & self.lines) / 4) as usize
        }
    }

    impl Memory for Ram {
        fn read(&self, a: u32) -> u32 {
            let k = self.at(a);
            match self.stuck {
                Some((c, zero, one)) if c == k => self.cells[k] & !zero | one,
                _ => self.cells[k],
            }
        }
        fn write(&mut self, a: u32, v: u32) {
            let k = self.at(a);
            self.cells[k] = v;
        }
    }

    const BASE: u32 = 0x2800_0000;
    const SIZE: u32 = 0x4000;

    fn test(lines: u32, stuck: Option<(usize, u32, u32)>) -> bool {
        let mut m = Ram {
            cells: vec![0; (SIZE / 4) as usize],
            lines,
            stuck,
        };
        passes(&mut m, BASE, BASE + SIZE)
    }

    // TRLC-LINKS: REQ-FW-040
    #[test]
    fn finds_bad_cells_and_wrap_round() {
        let all = SIZE - 1;
        assert!(test(all, None));
        for line in 2..14 {
            assert!(!test(all & !(1 << line), None), "address line {line}");
        }
        for bit in 0..32 {
            assert!(!test(all, Some((77, 1 << bit, 0))), "bit {bit} stays 0");
            assert!(!test(all, Some((77, 0, 1 << bit))), "bit {bit} stays 1");
        }
    }
}
