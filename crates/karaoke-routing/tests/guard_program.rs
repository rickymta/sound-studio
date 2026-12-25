//! Checks of the built guard program that change nothing on the computer.

const GUARD: &str = env!("CARGO_BIN_EXE_karaoke-guard");

#[test]
fn shows_no_console_window() {
    let exe = std::fs::read(GUARD).unwrap();
    let pe = u32::from_le_bytes(exe[0x3c..0x40].try_into().unwrap()) as usize;
    assert_eq!(&exe[pe..pe + 4], b"PE\0\0");
    // The subsystem field: 2 is a windowed program, 3 a console one.
    let subsystem = pe + 24 + 68;
    assert_eq!(
        u16::from_le_bytes(exe[subsystem..subsystem + 2].try_into().unwrap()),
        2
    );
}

#[test]
fn unknown_arguments_do_nothing() {
    let status = std::process::Command::new(GUARD)
        .arg("--help")
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(2));
}
