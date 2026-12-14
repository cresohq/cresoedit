use super::*;

#[test]
fn finds_hex_variants() -> Result<(), String> {
    let hits = find_color_literals(r##"a: "#f00", b: "#ff0000", c: "#00ff00aa""##);
    assert_eq!(hits.len(), 3);
    let first = hits.first().ok_or("missing first")?;
    assert_eq!(
        (first.red, first.green, first.blue, first.alpha),
        (255, 0, 0, 255)
    );
    let second = hits.get(1).ok_or("missing second")?;
    assert_eq!((second.red, second.green, second.blue), (255, 0, 0));
    let third = hits.get(2).ok_or("missing third")?;
    assert_eq!(third.alpha, 0xaa);
    Ok(())
}

#[test]
fn rejects_define_false_positive() {
    assert_eq!(find_color_literals("#define FOO").len(), 0);
    assert_eq!(find_color_literals("call(#abcdef0)").len(), 0);
}

#[test]
fn finds_rgb_and_hsl() -> Result<(), String> {
    let hits = find_color_literals("rgb(255, 0, 0) rgba(0,128,255,0.5) hsl(120, 100%, 50%)");
    assert_eq!(hits.len(), 3);
    let first = hits.first().ok_or("missing first")?;
    assert_eq!((first.red, first.green, first.blue), (255, 0, 0));
    let second = hits.get(1).ok_or("missing second")?;
    assert_eq!(second.alpha, 128);
    let third = hits.get(2).ok_or("missing third")?;
    assert_eq!((third.red, third.green, third.blue), (0, 255, 0));
    Ok(())
}

#[test]
fn format_preserves_style() -> Result<(), String> {
    let lit = find_color_literals("#F00")
        .into_iter()
        .next()
        .ok_or("missing hex")?;
    assert_eq!(lit.format_color(0, 255, 0, 255), "#0F0");
    let lit = find_color_literals("rgba(1, 2, 3, 0.5)")
        .into_iter()
        .next()
        .ok_or("missing rgba")?;
    assert_eq!(lit.format_color(10, 20, 30, 128), "rgba(10, 20, 30, 0.502)");
    Ok(())
}

#[test]
fn byte_conversion_rounds_and_saturates() {
    for (value, expected) in [
        (f32::NEG_INFINITY, 0),
        (-1.0, 0),
        (12.49, 12),
        (12.5, 13),
        (255.5, 255),
        (f32::INFINITY, 255),
        (f32::NAN, 0),
    ] {
        assert_eq!(channel_from_f32(value), expected);
    }
}

#[test]
fn hex_rewrite_keeps_alpha_and_expands_shorthand_for_non_repeated_bytes() -> Result<(), &'static str>
{
    let hits = find_color_literals("#A0F #a0f8 #aabbcc");
    let [upper, with_alpha, long] = hits.as_slice() else {
        return Err("expected three hex colors");
    };
    assert_eq!(upper.format_color(0xaa, 0, 0xff, 0x88), "#A0F8");
    assert_eq!(upper.format_color(0xaa, 0, 0xfe, 0x88), "#AA00FE88");
    assert_eq!(with_alpha.format_color(0xaa, 0, 0xff, 255), "#a0ff");
    assert_eq!(long.format_color(0xaa, 0, 0xff, 255), "#aa00ff");
    Ok(())
}

#[test]
fn modern_space_separated_rgb() -> Result<(), String> {
    let hits = find_color_literals("rgb(255 0 0 / 50%)");
    assert_eq!(hits.len(), 1);
    let first = hits.first().ok_or("missing first")?;
    assert_eq!(
        (first.red, first.green, first.blue, first.alpha),
        (255, 0, 0, 128)
    );
    Ok(())
}

#[test]
fn finds_functions_next_to_multi_byte_text() -> Result<(), String> {
    let hits = find_color_literals("名名 RGB(1, 2, 3) — Hsla(0, 0%, 0%, 1) é");
    let [rgb, hsla] = hits.as_slice() else {
        return Err(format!("expected two colors, got {hits:?}"));
    };
    assert_eq!((rgb.red, rgb.green, rgb.blue), (1, 2, 3));
    assert_eq!((hsla.red, hsla.alpha), (0, 255));
    Ok(())
}

#[test]
fn scans_half_a_megabyte_of_mixed_cjk_and_ascii_text() {
    // Every start position used to copy and lowercase the rest of the text when byte 12 was
    // not a character boundary, which made this input quadratic.
    let chunk = "名名a 色 rgb(1, 2, 3) 文字 #ff0000 漢字ab hsl(120, 100%, 50%) 名";
    let repeats = 512 * 1024 / chunk.len();
    let text = chunk.repeat(repeats);
    let hits = find_color_literals(&text);
    assert_eq!(hits.len(), 3 * repeats);
    for (index, hit) in hits.iter().enumerate() {
        let expected = match index % 3 {
            0 => (1, 2, 3),
            1 => (255, 0, 0),
            _ => (0, 255, 0),
        };
        assert_eq!((hit.red, hit.green, hit.blue), expected, "hit {index}");
    }
}

#[test]
fn literals_stay_on_one_line() {
    assert_eq!(find_color_literals("rgb (1, 2, 3)").len(), 1);
    assert_eq!(find_color_literals("rgb\n\n(1, 2, 3)").len(), 0);
}
