//! Two games of a few instructions, written here: nobody's game is in this repository.

/// Counts in the first byte of its save how often it was switched on. The second point of its picture has the buttons and
/// the third a count that goes on. It sets another rate for its sound, as games that are sold do.
pub fn gba() -> Vec<u8> {
    let code: [u32; 20] = [
        0xe3a00301, // mov r0, #0x04000000
        0xe3a01b01, // mov r1, #0x400
        0xe2811003, // add r1, r1, #3
        0xe1c010b0, // strh r1, [r0]
        0xe3a02406, // mov r2, #0x06000000
        0xe3a0301f, // mov r3, #0x1f
        0xe1c230b0, // strh r3, [r2]
        0xe3a0440e, // mov r4, #0x0e000000
        0xe5d45000, // ldrb r5, [r4]
        0xe2855001, // add r5, r5, #1
        0xe5c45000, // strb r5, [r4]
        0xe2807e13, // add r7, r0, #0x130
        0xe3a09901, // mov r9, #0x4000
        0xe2899c02, // add r9, r9, #0x200
        0xe1c098b8, // strh r9, [r0, #0x88]
        0xe1d760b0, // again: ldrh r6, [r7]
        0xe1c260b2, // strh r6, [r2, #2]
        0xe2888001, // add r8, r8, #1
        0xe1c280b4, // strh r8, [r2, #4]
        0xeafffffa, // b again
    ];
    let mut rom = vec![0; 0x400];
    rom[..4].copy_from_slice(&0xea00_002e_u32.to_le_bytes());
    rom[0xb2] = 0x96;
    for (at, word) in code.iter().enumerate() {
        rom[0xc0 + at * 4..][..4].copy_from_slice(&word.to_le_bytes());
    }
    rom
}

/// Does nothing. `own` makes it another game.
pub fn gb(own: u8) -> Vec<u8> {
    let mut rom = vec![0; 0x8000];
    rom[0x100..0x104].copy_from_slice(&[0x00, 0xc3, 0x50, 0x01]);
    rom[0x104..0x108].copy_from_slice(&[0xce, 0xed, 0x66, 0x66]);
    rom[0x150..0x152].copy_from_slice(&[0x18, 0xfe]);
    rom[0x200] = own;
    rom
}
