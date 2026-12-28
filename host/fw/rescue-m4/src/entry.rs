// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The first instructions (docs/rescue-image.md §3 step 0): the state the loader left is kept
//! in the entry block, before our stack and RAM are set up. Diagnostics read the block; the
//! start of the vendor image restores the registers and the hand-over area from it.
use core::mem::MaybeUninit;
use ohfw_rescue::diag::entry as at;

const LEN: usize = ohfw_rescue::diag::ENTRY_LEN as usize;

#[repr(C, align(8))]
struct Block([u8; LEN]);

/// Not cleared by the start-up code.
#[link_section = ".uninit.rescue_entry"]
#[no_mangle]
static mut RESCUE_ENTRY_BLOCK: MaybeUninit<Block> = MaybeUninit::uninit();

// The header entry (`rescue_entry`). It is entered with every register as the loader left it.
// R12 is the one register that is lost: a pointer is needed, and the loader's stack is not
// touched. Then on to the reset handler of cortex-m-rt, which sets SP and VTOR and does not
// need the core to come from a reset.
core::arch::global_asm!(
    ".section .text.rescue_entry, \"ax\"",
    ".global rescue_entry",
    ".type rescue_entry, %function",
    ".thumb_func",
    "rescue_entry:",
    "ldr r12, =RESCUE_ENTRY_BLOCK",
    "stmia r12, {{r0-r11}}",
    "str lr, [r12, #{lr}]",
    "mrs r0, xpsr",
    "str r0, [r12, #{xpsr}]",
    "mrs r0, primask",
    "str r0, [r12, #{primask}]",
    "cpsid i",
    "mrs r0, basepri",
    "str r0, [r12, #{basepri}]",
    "mrs r0, faultmask",
    "str r0, [r12, #{faultmask}]",
    "mrs r0, control",
    "str r0, [r12, #{control}]",
    "mrs r0, msp",
    "str r0, [r12, #{msp}]",
    "mrs r0, psp",
    "str r0, [r12, #{psp}]",
    "movs r0, #0",
    "str r0, [r12, #48]",
    "msr basepri, r0",
    "msr faultmask, r0",
    "msr control, r0",
    "isb",
    // registers of the core: VTOR, CPACR, CCR, SHCSR, MPU_CTRL, SysTick, DEMCR, DWT_CTRL
    "add r1, r12, #{core}",
    "ldr r2, =rescue_core_registers",
    "movs r3, #{core_count}",
    "1:",
    "ldr r0, [r2], #4",
    "ldr r0, [r0]",
    "str r0, [r1], #4",
    "subs r3, #1",
    "bne 1b",
    "add r1, r12, #{hand_over}",
    "ldr r2, ={hand_over_from}",
    "movs r3, #{hand_over_words}",
    "2:",
    "ldr r0, [r2], #4",
    "str r0, [r1], #4",
    "subs r3, #1",
    "bne 2b",
    "ldr r0, =Reset",
    "bx r0",
    ".ltorg",
    ".align 2",
    "rescue_core_registers:",
    ".word 0xE000ED08, 0xE000ED88, 0xE000ED14, 0xE000ED24",
    ".word 0xE000ED94, 0xE000E010, 0xE000EDFC, 0xE0001000",
    ".size rescue_entry, . - rescue_entry",
    lr = const 4 * at::LR,
    xpsr = const 4 * at::XPSR,
    primask = const 4 * at::PRIMASK,
    basepri = const 4 * at::BASEPRI,
    faultmask = const 4 * at::FAULTMASK,
    control = const 4 * at::CONTROL,
    msp = const 4 * at::MSP,
    psp = const 4 * at::PSP,
    core = const 4 * at::VTOR,
    core_count = const at::DWT_CTRL - at::VTOR + 1,
    hand_over = const 4 * at::HAND_OVER,
    hand_over_from = const ohfw_rescue::vendor::HAND_OVER.start,
    hand_over_words = const at::HAND_OVER_WORDS,
);

/// The block as words. Written only by the start and the snapshot, from one thread.
// TRLC-LINKS: REQ-FW-041
fn words() -> *mut u32 {
    (&raw mut RESCUE_ENTRY_BLOCK).cast::<u32>()
}

/// Word `k` of the block; 0 beyond its end.
// TRLC-LINKS: REQ-FW-040, REQ-FW-041
pub fn get(k: usize) -> u32 {
    if k >= LEN / 4 {
        return 0;
    }
    // SAFETY: inside the block (checked), aligned, initialised by `rescue_entry` or `clear`.
    unsafe { words().add(k).read_volatile() }
}

// TRLC-LINKS: REQ-FW-041
pub fn put(k: usize, v: u32) {
    if k < LEN / 4 {
        // SAFETY: as in `get`.
        unsafe { words().add(k).write_volatile(v) }
    }
}

/// Keep the state of the interrupt controller. Interrupts have been masked since the first
/// instructions.
// TRLC-LINKS: REQ-FW-041
pub fn interrupts() {
    // SAFETY: reads without side effects.
    let (nvic, scb) = unsafe {
        (
            &*cortex_m::peripheral::NVIC::PTR,
            &*cortex_m::peripheral::SCB::PTR,
        )
    };
    for (k, r) in (at::ISER..).zip(nvic.iser.iter().take(2)) {
        put(k, r.read());
    }
    for (k, r) in (at::ISPR..).zip(nvic.ispr.iter().take(2)) {
        put(k, r.read());
    }
    put(at::ICSR, scb.icsr.read());
}

/// Clear what `rescue_entry` did not write.
// TRLC-LINKS: REQ-FW-041
pub fn clear() {
    for k in (at::DWT_CTRL + 1..at::HAND_OVER).chain(at::SNAPSHOT..LEN / 4) {
        put(k, 0);
    }
}
