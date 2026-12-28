//! Tests for live diff refresh decisions and diff decoding.
use creso_git::ImageDiffBytes;

use super::super::super::git_image_diff::image_diff_content_fingerprint;
use creso_core::{DecodedText, TextEncoding};

use super::{
    LiveDiffApply, LiveDiffRecompute, decode_diff_bytes, live_diff_apply_decision,
    live_diff_content_fingerprint, new_refresh_failure,
};

fn shown(text: &str, encoding: TextEncoding) -> DecodedText {
    DecodedText {
        text: text.to_owned(),
        encoding,
    }
}

#[test]
fn diffs_decode_in_the_tab_encoding_or_a_detected_one() {
    let latin = TextEncoding::Iso8859_15;
    assert_eq!(
        decode_diff_bytes(b"+\xA4", false, Some(latin)),
        Some(shown("+€", latin))
    );
    assert_eq!(
        decode_diff_bytes(b"+caf\xE9", false, None),
        Some(shown("+café", TextEncoding::Windows1252))
    );
    // Git prints UTF-16 files as binary; its ASCII output is not decoded as UTF-16.
    let binary_note = b"Binary files a/x and b/x differ\n";
    assert_eq!(
        decode_diff_bytes(binary_note, false, Some(TextEncoding::Utf16Le)),
        Some(shown(
            "Binary files a/x and b/x differ\n",
            TextEncoding::Utf8
        ))
    );
    // An untracked file is its own content.
    assert_eq!(
        decode_diff_bytes(b"\xFF\xFEa\0", true, None),
        Some(shown("a", TextEncoding::Utf16Le))
    );
    assert_eq!(decode_diff_bytes(b"\x89PNG\0\0\xFF", true, None), None);
}

#[test]
fn fingerprint_changes_when_patch_content_changes() {
    let first = live_diff_content_fingerprint("diff --git a/a b/a\n+one\n");
    let same = live_diff_content_fingerprint("diff --git a/a b/a\n+one\n");
    let second = live_diff_content_fingerprint("diff --git a/a b/a\n+two\n");
    assert_eq!(first, same);
    assert_ne!(first, second);
}

#[test]
fn live_diff_keeps_view_on_transient_errors_and_identical_content() {
    let patch = String::from("diff --git a/a b/a\n+one\n");
    let fingerprint = live_diff_content_fingerprint(&patch);
    assert_eq!(
        live_diff_apply_decision(
            fingerprint,
            &LiveDiffRecompute::Unavailable(String::from("no access"))
        ),
        LiveDiffApply::Keep
    );
    assert_eq!(
        live_diff_apply_decision(fingerprint, &LiveDiffRecompute::Patch(patch)),
        LiveDiffApply::Keep
    );
}

#[test]
fn a_failing_refresh_is_reported_once_until_it_works_again() {
    let failure = LiveDiffRecompute::Unavailable(String::from("no access"));
    let mut failed = false;
    assert_eq!(
        new_refresh_failure(&mut failed, &failure),
        Some("no access")
    );
    assert_eq!(new_refresh_failure(&mut failed, &failure), None);
    let fresh = LiveDiffRecompute::Patch(String::from("new"));
    assert_eq!(new_refresh_failure(&mut failed, &fresh), None);
    assert_eq!(
        new_refresh_failure(&mut failed, &failure),
        Some("no access")
    );
}

#[test]
fn live_diff_closes_when_gone_and_replaces_when_content_changes() {
    let fingerprint = live_diff_content_fingerprint("old");
    assert_eq!(
        live_diff_apply_decision(fingerprint, &LiveDiffRecompute::Gone),
        LiveDiffApply::Close
    );
    assert_eq!(
        live_diff_apply_decision(
            fingerprint,
            &LiveDiffRecompute::Patch(String::from("new patch"))
        ),
        LiveDiffApply::Replace
    );
}

#[test]
fn live_image_diff_keeps_closes_and_replaces() {
    let bytes = ImageDiffBytes {
        old: Some(vec![1, 2, 3]),
        new: Some(vec![4, 5, 6]),
    };
    let fingerprint = image_diff_content_fingerprint(&bytes);
    assert_eq!(
        live_diff_apply_decision(fingerprint, &LiveDiffRecompute::Image(bytes)),
        LiveDiffApply::Keep
    );
    assert_eq!(
        live_diff_apply_decision(
            fingerprint,
            &LiveDiffRecompute::Image(ImageDiffBytes {
                old: Some(vec![1, 2, 3]),
                new: Some(vec![7, 8, 9]),
            })
        ),
        LiveDiffApply::Replace
    );
    assert_eq!(
        live_diff_apply_decision(
            fingerprint,
            &LiveDiffRecompute::Image(ImageDiffBytes {
                old: Some(vec![1]),
                new: Some(vec![1]),
            })
        ),
        LiveDiffApply::Close
    );
}
