use super::explorer_row_has_accent;

#[test]
fn open_file_and_multi_select_both_get_accent() {
    assert!(explorer_row_has_accent(false, true));
    assert!(explorer_row_has_accent(true, false));
    assert!(explorer_row_has_accent(true, true));
    assert!(!explorer_row_has_accent(false, false));
}
