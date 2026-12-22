use super::{add_entry, remove_entry};

#[test]
fn an_entry_is_appended_once() {
    assert_eq!(
        add_entry(r"%USERPROFILE%\bin;C:\Tools", r"C:\Apps\CresoEdit\bin").as_deref(),
        Some(r"%USERPROFILE%\bin;C:\Tools;C:\Apps\CresoEdit\bin")
    );
    assert_eq!(add_entry("", r"C:\x").as_deref(), Some(r"C:\x"));
    assert_eq!(add_entry(r"C:\a;", r"C:\x").as_deref(), Some(r"C:\a;C:\x;"));
    assert_eq!(add_entry(r"C:\A\BIN\;D:\", r"c:\a\bin"), None);
}

#[test]
fn removing_keeps_every_other_entry_as_written() {
    let path =
        r"%LOCALAPPDATA%\Programs\x;C:\Program Files\Git\cmd;C:\Users\Ü\Prog\CresoEdit\bin\;;D:\z";
    assert_eq!(
        remove_entry(path, r"C:\Users\ü\prog\cresoedit\bin").as_deref(),
        Some(r"%LOCALAPPDATA%\Programs\x;C:\Program Files\Git\cmd;;D:\z")
    );
    assert_eq!(remove_entry(path, r"C:\Other"), None);
}

#[test]
fn adding_and_removing_round_trips() {
    for path in [r"C:\one;%TEMP%\two", r"C:\one;", ";", "", r"C:\one;;"] {
        let added = add_entry(path, r"C:\CresoEdit\bin");
        assert_eq!(
            added
                .as_deref()
                .and_then(|added| remove_entry(added, r"C:\CresoEdit\bin"))
                .as_deref(),
            Some(path),
            "{path:?}"
        );
    }
}
