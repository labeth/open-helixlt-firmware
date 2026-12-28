    .section .data;
    .global __t_args;
__t_args:
    .space 16;
    .global __t_ret;
__t_ret:
    .space 2;
    .global __t_nstack;
__t_nstack:
    .space 1;
    .global __t_target;
__t_target:
    .space 1;
    .section .text;
    .global _start;
_start:
    .abi_exempt all, "start-up: the constant M registers and zero L registers";
    M5 = 0;
    M6 = 1;
    M7 = -1;
    M13 = 0;
    M14 = 1;
    M15 = -1;
    L0 = 0; L1 = 0; L2 = 0; L3 = 0; L4 = 0; L5 = 0; L6 = 0; L7 = 0;
    L8 = 0; L9 = 0; L10 = 0; L11 = 0; L12 = 0; L13 = 0; L14 = 0; L15 = 0;
    .abi_exempt_end;
    BIT SET MODE1 0x1011000;
    BIT CLR MODE1 0x8000;
    NOP;
    .abi_exempt frame, "start-up: the test stack, with room for 16 stack arguments";
    I7 = __stack_end;
    // leave room above the stack pointer for up to 16 stack argument words
    MODIFY(I7, -17);
    I6 = I7;
    .abi_exempt_end;
    I0 = __t_args;
    R4 = DM(I0, M6);
    R8 = DM(I0, M6);
    R12 = DM(I0, M6);
    R0 = DM(__t_nstack);
    R0 = PASS R0;
    IF EQ JUMP .Lt_call;
    I1 = MODIFY(I7, 1);
.Lt_copy:
    R1 = DM(I0, M6);
    DM(I1, M6) = R1;
    R0 = R0 - 1;
    IF NE JUMP .Lt_copy;
.Lt_call:
    I13 = DM(__t_target);
    NOP;
    NOP;
    .global __t_mark0;
__t_mark0:
    NOP;
    R2 = I6;
    .abi_exempt frame, "the test call: the callee's frame, as a CALL would set it";
    I6 = I7;
    .abi_exempt_end;
    JUMP (M13, I13) (DB);
    DM(I7, M7) = R2;
    DM(I7, M7) = PC;
    .global __t_mark1;
__t_mark1:
    DM(__t_ret) = R0;
    DM(__t_ret + 1) = R1;
.Lt_halt:
    IDLE;
    JUMP .Lt_halt;
    .global __t_delay;
__t_delay:
    LCNTR = R4, DO .Lt_dl UNTIL LCE;
.Lt_dl:
    NOP;
    I12 = DM(-1, I6);
    JUMP (M14, I12) (DB);
    NOP;
    RFRAME;
    .global __t_empty;
__t_empty:
    I12 = DM(M7, I6);
    JUMP (M14, I12) (DB);
    NOP;
    RFRAME;
