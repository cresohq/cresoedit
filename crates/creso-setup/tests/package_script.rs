//! `scripts/package-windows.sh` builds the setup program the way `creso_setup::Payload` reads it.

const SCRIPT: &str = include_str!("../../../scripts/package-windows.sh");

#[test]
fn the_setup_program_is_the_stub_with_the_unchanged_zip_behind_it() {
    assert!(SCRIPT.contains("--package creso-setup --bin cresoedit-setup"));
    assert!(
        SCRIPT
            .contains(r#"cat "${SETUP_PROGRAM}" "${OUT_DIR}/${NAME}" >"${OUT_DIR}/${SETUP_NAME}""#)
    );
    assert!(
        SCRIPT.contains(r#"SETUP_NAME="${BIN_NAME}-${APP_VERSION}-windows-${ARCH}-setup.exe""#)
    );
    assert!(SCRIPT.contains(r#"sha256sum "${SETUP_NAME}" >"${SETUP_NAME}.sha256""#));
    // The zip keeps its own name and checksum file: the portable package does not change.
    assert!(SCRIPT.contains(r#"NAME="${BIN_NAME}-${APP_VERSION}-windows-${ARCH}.zip""#));
    assert!(SCRIPT.contains(r#"sha256sum "${NAME}" >"${NAME}.sha256""#));
}

#[test]
fn the_package_folder_is_the_one_setup_installs_from() {
    // Payload::open requires `CresoEdit/cresoedit.exe`; the script packs the stage's `CresoEdit`.
    assert_eq!(creso_setup::APP_FOLDER, "CresoEdit");
    assert!(SCRIPT.contains(r#"APP_DIR="${STAGE_DIR}/CresoEdit""#));
    assert!(SCRIPT.contains(r#""${STAGE_DIR}" "CresoEdit" "${OUT_DIR}/${NAME}""#));
    assert!(SCRIPT.contains(r#""${APP_DIR}/bin/${BIN_NAME}.exe""#));
    assert_eq!(creso_setup::CLI_DIR, "bin");
}
