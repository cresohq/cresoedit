use std::error::Error;

use super::{DetectedUrl, find_urls, url_at_offset};

fn require_url(text: &str, needle: &str) -> Result<DetectedUrl, Box<dyn Error>> {
    let at = text
        .find(needle)
        .ok_or_else(|| format!("missing fixture offset for {needle}"))?;
    url_at_offset(text, at).ok_or_else(|| format!("expected url at {needle}").into())
}

#[test]
fn detects_bare_http_and_www_urls() -> Result<(), Box<dyn Error>> {
    let text = "See https://example.com/path. and www.cresohq.com/app!";
    let http = require_url(text, "example")?;
    assert_eq!(
        http,
        DetectedUrl {
            range: 4..28,
            open_url: "https://example.com/path".into(),
        }
    );
    let www = require_url(text, "cresohq")?;
    assert_eq!(www.open_url, "https://www.cresohq.com/app");
    assert_eq!(&text[www.range], "www.cresohq.com/app");
    Ok(())
}

#[test]
fn detects_markdown_links_and_autolinks() -> Result<(), Box<dyn Error>> {
    let text = "Read [docs](https://example.com/a) or <http://localhost:3000>.";
    let labeled = require_url(text, "docs")?;
    assert_eq!(labeled.open_url, "https://example.com/a");
    assert_eq!(&text[labeled.range], "[docs](https://example.com/a)");

    let auto = require_url(text, "localhost")?;
    assert_eq!(auto.open_url, "http://localhost:3000");
    assert_eq!(&text[auto.range], "<http://localhost:3000>");
    Ok(())
}

#[test]
fn excludes_surrounding_emphasis_markers() {
    for text in [
        "**http://localhost:4797** in Chrome",
        "*http://localhost:4797*, then",
        "_http://localhost:4797_",
        "~~http://localhost:4797~~",
        "***http://localhost:4797.***",
        "(**http://localhost:4797**)",
        "**http://localhost:4797**-Seite",
    ] {
        let urls: Vec<_> = find_urls(text).into_iter().map(|u| u.open_url).collect();
        assert_eq!(urls, ["http://localhost:4797"], "{text}");
    }
    let inner = "https://a.test/~me/snake_case*x";
    let urls: Vec<_> = find_urls(inner).into_iter().map(|u| u.open_url).collect();
    assert_eq!(urls, [inner]);
}

#[test]
fn ignores_non_urls_and_finds_all_urls() {
    assert!(url_at_offset("no links here", 3).is_none());
    assert!(url_at_offset("email not.a.url", 2).is_none());
    let all = find_urls("a https://one.test\nwww.two.test/x");
    assert_eq!(all.len(), 2);
    assert_eq!(
        all.first().map(|url| url.open_url.as_str()),
        Some("https://one.test")
    );
    assert_eq!(
        all.get(1).map(|url| url.open_url.as_str()),
        Some("https://www.two.test/x")
    );
}

#[test]
fn finds_url_on_later_lines() -> Result<(), Box<dyn Error>> {
    let text = "intro\nvisit https://a.test/x\n";
    let hit = require_url(text, "a.test")?;
    assert_eq!(hit.open_url, "https://a.test/x");
    Ok(())
}

#[test]
fn caps_url_detection_and_stays_fast_on_unclosed_brackets() {
    let many = "https://example.test/item\n".repeat(100);
    assert_eq!(super::find_urls_capped(&many, 7).len(), 7);
    assert_eq!(super::find_urls_capped(&many, 0), Vec::new());

    let brackets = "[".repeat(40_000);
    assert_eq!(find_urls(&brackets), Vec::new());
}

#[test]
fn local_line_window_finds_url_on_very_long_utf8_line() -> Result<(), Box<dyn Error>> {
    let pad = "ä".repeat(12_000);
    let line = format!("{pad} https://long.example/path {pad}");
    let offset = line
        .find("long.example")
        .ok_or_else(|| "missing long.example".to_owned())?;
    let hit = super::url_at_offset_in_line(&line, 100, 100 + offset)
        .ok_or_else(|| "expected url inside long line".to_owned())?;
    assert_eq!(hit.open_url, "https://long.example/path");
    Ok(())
}

#[test]
fn urls_end_at_table_cells_jira_links_and_string_escapes() {
    let url = "https://staging.example.test/region/kitz/";
    for text in [
        format!("|{url}|{url}|"),
        format!("||Name||{url}||"),
        format!("| Kitz | {url} |"),
        format!("[{url}|Kitz]"),
        format!("[Kitz|{url}]"),
        format!("|[PL|{url}]|Videos|Filmy z ośrodków|(x) Abweichung|"),
        format!("\"{url}\\n\""),
    ] {
        let found = find_urls(&text);
        assert!(!found.is_empty(), "{text}");
        for hit in found {
            assert_eq!(hit.open_url, url, "{text}");
            assert_eq!(text.get(hit.range), Some(url), "{text}");
        }
    }
}

#[test]
fn open_url_encodes_what_strict_parsers_reject() {
    for (text, expected) in [
        (
            "https://a.test/Österreich",
            "https://a.test/%C3%96sterreich",
        ),
        (
            "https://a.test/%C3%96?q=a%20b",
            "https://a.test/%C3%96?q=a%20b",
        ),
        ("https://a.test/%s/x", "https://a.test/%25s/x"),
        ("https://a.test/?a[]=1", "https://a.test/?a%5B%5D=1"),
        ("https://a.test/{id}", "https://a.test/%7Bid%7D"),
        ("https://a.test/#a#b", "https://a.test/#a%23b"),
        ("http://[::1]:3000/x", "http://[::1]:3000/x"),
        ("www.a.test/ä", "https://www.a.test/%C3%A4"),
    ] {
        let opened: Vec<_> = find_urls(text)
            .into_iter()
            .map(|url| url.open_url)
            .collect();
        assert_eq!(opened, [expected], "{text}");
    }
}
