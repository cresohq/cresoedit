use crate::TerminalEmulator;

fn replies(emu: &mut TerminalEmulator, bytes: &[u8]) -> String {
    String::from_utf8_lossy(&emu.process_pty_output(bytes)).into_owned()
}

#[test]
fn cursor_position_report_is_one_based() {
    let mut emu = TerminalEmulator::new(24, 80, 100);
    assert_eq!(replies(&mut emu, b"\x1b[6n"), "\x1b[1;1R");
    assert_eq!(replies(&mut emu, b"\x1b[5;12H\x1b[6n"), "\x1b[5;12R");
    assert_eq!(replies(&mut emu, b"\r\nab\x1b[6n"), "\x1b[6;3R");
}

#[test]
fn gh_survey_sequence_measures_the_terminal_and_restores_the_cursor() {
    let mut emu = TerminalEmulator::new(24, 80, 100);
    emu.process(b"\x1b[0;1;92m? \x1b[0m\x1b[0;1;99mPaste your secret: \x1b[0m\x1b[?25l");
    assert_eq!(
        replies(&mut emu, b"\x1b7\x1b[999;999f\x1b[6n"),
        "\x1b[24;80R"
    );
    assert_eq!(replies(&mut emu, b"\x1b8\x1b[?25h\x1b[6n"), "\x1b[1;22R");
}

#[test]
fn several_queries_in_one_chunk_reply_in_order_with_their_own_positions() {
    let mut emu = TerminalEmulator::new(24, 80, 100);
    let out = replies(
        &mut emu,
        b"\x1b[6n\x1b[3;4H\x1b[6nabc\x1b[?6n\x1b[5n\x1b[c\x1b[>c",
    );
    assert_eq!(
        out,
        "\x1b[1;1R\x1b[3;4R\x1b[?3;7R\x1b[0n\x1b[?62;22c\x1b[>0;0;0c"
    );
}

#[test]
fn dec_cursor_position_report_has_the_question_mark() {
    let mut emu = TerminalEmulator::new(10, 20, 100);
    assert_eq!(replies(&mut emu, b"\x1b[2;3H\x1b[?6n"), "\x1b[?2;3R");
}

#[test]
fn device_status_report_answers_ok() {
    let mut emu = TerminalEmulator::new(10, 20, 100);
    assert_eq!(replies(&mut emu, b"\x1b[5n"), "\x1b[0n");
}

#[test]
fn device_attributes_answer_with_and_without_a_zero_parameter() {
    let mut emu = TerminalEmulator::new(10, 20, 100);
    assert_eq!(replies(&mut emu, b"\x1b[c"), "\x1b[?62;22c");
    assert_eq!(replies(&mut emu, b"\x1b[0c"), "\x1b[?62;22c");
    assert_eq!(replies(&mut emu, b"\x1b[>c"), "\x1b[>0;0;0c");
    assert_eq!(replies(&mut emu, b"\x1b[>0c"), "\x1b[>0;0;0c");
}

#[test]
fn cursor_waiting_to_wrap_reports_the_last_column() {
    let mut emu = TerminalEmulator::new(4, 10, 100);
    assert_eq!(replies(&mut emu, b"0123456789\x1b[6n"), "\x1b[1;10R");
}

#[test]
fn other_sequences_and_plain_output_do_not_reply() {
    let mut emu = TerminalEmulator::new(10, 20, 100);
    assert_eq!(replies(&mut emu, b"hello\r\n\x1b[1mbold\x1b[m"), "");
    assert_eq!(replies(&mut emu, b"\x1b[7n\x1b[1c\x1b[>1c\x1b[?5n"), "");
    assert_eq!(replies(&mut emu, b"\x1b[6;1n\x1b[6:1n\x1b[=c\x1b[2 q"), "");
}

#[test]
fn internal_processing_never_replies() {
    let mut emu = TerminalEmulator::new(10, 20, 100);
    emu.process(b"\x1b[6n\x1b[5n\x1b[c\x1b[>c");
    emu.resize(10, 15);
    emu.clear_screen();
    assert_eq!(replies(&mut emu, b""), "");
    assert_eq!(replies(&mut emu, b"\x1b[6n"), "\x1b[1;1R");
}

#[test]
fn a_query_split_across_chunks_replies_once_complete() {
    let mut emu = TerminalEmulator::new(10, 20, 100);
    assert_eq!(replies(&mut emu, b"ab\x1b["), "");
    assert_eq!(replies(&mut emu, b"6n"), "\x1b[1;3R");
}
