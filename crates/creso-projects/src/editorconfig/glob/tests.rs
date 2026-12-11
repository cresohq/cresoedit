use proptest::prelude::*;

use super::Glob;

fn matches(pattern: &str, path: &str) -> bool {
    Glob::new(pattern).matches(path)
}

#[test]
fn star_matches_within_a_path_segment() {
    assert!(matches("*", "main.rs"));
    assert!(matches("*.rs", "src/deep/main.rs"));
    assert!(!matches("*.rs", "main.rsx"));
    assert!(matches("src/*.rs", "src/main.rs"));
    assert!(!matches("src/*.rs", "src/deep/main.rs"));
    assert!(!matches("src/*.rs", "other/src/main.rs"));
}

#[test]
fn double_star_crosses_directories() {
    assert!(matches("src/**.rs", "src/a/b/main.rs"));
    assert!(matches("src/**/*.rs", "src/main.rs"));
    assert!(matches("src/**/*.rs", "src/a/b/main.rs"));
    assert!(matches("**/*.md", "README.md"));
    assert!(matches("**/docs/*.md", "a/docs/x.md"));
    assert!(matches("a/**/b", "a/b"));
    assert!(matches("a/**/b", "a/x/y/b"));
    assert!(!matches("a/**/b", "a/xb"));
}

#[test]
fn leading_slash_anchors_to_the_editorconfig_directory() {
    assert!(matches("/Makefile", "Makefile"));
    assert!(!matches("/Makefile", "sub/Makefile"));
    assert!(matches("Makefile", "sub/Makefile"));
}

#[test]
fn question_mark_matches_one_character_but_not_a_slash() {
    assert!(matches("a?c", "abc"));
    assert!(!matches("a?c", "ac"));
    assert!(!matches("a/?c", "a//c"));
}

#[test]
fn bracket_classes() {
    assert!(matches("[abc].txt", "b.txt"));
    assert!(!matches("[abc].txt", "d.txt"));
    assert!(matches("[a-c]x", "bx"));
    assert!(matches("[!a-c]x", "dx"));
    assert!(!matches("[!a-c]x", "ax"));
    assert!(matches("[]]", "]"));
    assert!(matches("[a-]", "-"));
    // Unterminated brackets match literally.
    assert!(matches("[abc", "[abc"));
}

#[test]
fn brace_alternatives_and_nesting() {
    assert!(matches("*.{js,ts}", "app.ts"));
    assert!(!matches("*.{js,ts}", "app.rs"));
    assert!(matches("{a,{b,c}}.txt", "c.txt"));
    assert!(matches("{package.json,.travis.yml}", "sub/.travis.yml"));
    assert!(matches("x{,y}", "x"));
    assert!(matches("{src,lib}/*.rs", "lib/a.rs"));
    assert!(!matches("{src,lib}/*.rs", "bin/a.rs"));
    // A brace without a comma matches literally; an unclosed one too.
    assert!(matches("{single}.txt", "{single}.txt"));
    assert!(!matches("{single}.txt", "single.txt"));
    assert!(matches("{a,b", "{a,b"));
}

#[test]
fn numeric_ranges() {
    assert!(matches("file{1..3}.txt", "file1.txt"));
    assert!(matches("file{1..3}.txt", "file3.txt"));
    assert!(!matches("file{1..3}.txt", "file4.txt"));
    assert!(!matches("file{1..3}.txt", "file01.txt"));
    assert!(matches("f{3..120}", "f120"));
    assert!(!matches("f{3..120}", "f121"));
    assert!(matches("n{-5..5}", "n-3"));
    assert!(matches("n{5..1}", "n2"));
}

#[test]
fn escapes_match_literally() {
    assert!(matches("\\*.txt", "*.txt"));
    assert!(!matches("\\*.txt", "a.txt"));
    assert!(matches("\\{a,b\\}", "{a,b}"));
}

#[test]
fn pathological_globs_give_up_quickly() {
    let glob = Glob::new("*a*a*a*a*a*a*a*a*a*a*a*a*b");
    let name = "a".repeat(40);
    let started = std::time::Instant::now();
    assert!(!glob.matches(&name));
    assert!(started.elapsed() < std::time::Duration::from_secs(1));
    assert!(glob.matches("aaaaaaaaaaaab"));
}

#[test]
fn deeply_nested_braces_do_not_overflow_the_stack() -> Result<(), String> {
    let depth = 100_000;
    let pattern = format!("{}a,b{}", "{".repeat(depth), "}".repeat(depth));
    let worker = std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(move || {
            let glob = Glob::new(&pattern);
            glob.matches("a")
        })
        .map_err(|err| err.to_string())?;
    let matched = worker.join().map_err(|_| "parser thread crashed")?;
    // Beyond the nesting limit `{` is literal, so the plain name does not match.
    assert!(!matched);
    Ok(())
}

#[test]
fn braces_up_to_the_nesting_limit_still_work() {
    // `{{a,b}}` is a literal pair around the alternatives, so depth `d` matches `{…b…}`.
    let nested = |depth: usize| format!("{}a,b{}.txt", "{".repeat(depth), "}".repeat(depth));
    let name = |depth: usize, inner: &str| {
        format!("{}{inner}{}.txt", "{".repeat(depth), "}".repeat(depth))
    };
    let limit = super::MAX_BRACE_DEPTH;
    assert!(matches(&nested(limit), &name(limit - 1, "b")));
    // One level deeper, the innermost group is plain text.
    assert!(!matches(&nested(limit + 1), &name(limit, "b")));
    assert!(matches(&nested(limit + 1), &name(limit + 1, "a,b")));
}

proptest! {
    #[test]
    fn escaped_literals_match_only_themselves(name in "[a-zA-Z0-9_.*?{},\\[\\]-]{1,16}") {
        let escaped: String = name.chars().flat_map(|c| ['\\', c]).collect();
        let glob = Glob::new(&escaped);
        prop_assert!(glob.matches(&name));
        let other = format!("{name}x");
        prop_assert!(!glob.matches(&other));
    }

    #[test]
    fn star_extension_matches_any_basename(
        dirs in proptest::collection::vec("[a-z]{1,6}", 0..4),
        stem in "[a-z0-9_-]{0,10}",
    ) {
        let mut path = dirs.join("/");
        if !path.is_empty() {
            path.push('/');
        }
        path.push_str(&stem);
        path.push_str(".rs");
        prop_assert!(Glob::new("*.rs").matches(&path));
        prop_assert!(Glob::new("**.rs").matches(&path));
        prop_assert!(!Glob::new("*.py").matches(&path));
    }

    #[test]
    fn ranges_match_exactly_the_integers_inside(lo in -50i64..50, span in 0i64..50, n in -120i64..120) {
        let hi = lo + span;
        let glob = Glob::new(&format!("v{{{lo}..{hi}}}"));
        prop_assert_eq!(glob.matches(&format!("v{n}")), (lo..=hi).contains(&n));
    }
}
