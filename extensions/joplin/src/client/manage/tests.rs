use super::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

const BOOK: &str = "11111111111111111111111111111111";
const NOTE: &str = "22222222222222222222222222222222";
type TestResult = Result<(), Box<dyn std::error::Error>>;

// A private ephemeral port, never the user's Web Clipper.
fn check(
    requests: Vec<(String, Value, Value)>,
    run: impl FnOnce(&Joplin) -> TestResult,
) -> TestResult {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let base = format!("http://{}", listener.local_addr()?);
    let server = std::thread::spawn(move || -> Result<(), String> {
        for (expected, body, reply) in requests {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(error)
                        if error.kind() == std::io::ErrorKind::WouldBlock
                            && Instant::now() < deadline =>
                    {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Err(error) => return Err(format!("Waiting for {expected}: {error}")),
                }
            };
            socket.set_nonblocking(false).map_err(|e| e.to_string())?;
            socket
                .set_read_timeout(Some(Duration::from_secs(2)))
                .map_err(|e| e.to_string())?;
            let mut reader = BufReader::new(&socket);
            let mut headers = String::new();
            while !headers.ends_with("\r\n\r\n") {
                if reader.read_line(&mut headers).map_err(|e| e.to_string())? == 0 {
                    return Err("Missing headers".into());
                }
            }
            let request = headers.lines().next().ok_or("Missing request")?;
            assert_eq!(request.split('?').next(), Some(expected.as_str()));
            assert!(request.contains("?token=secret"));
            assert!(!request.contains("permanent"));
            let length = headers
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>())
                })
                .transpose()
                .map_err(|e| e.to_string())?
                .unwrap_or_default();
            if body.is_null() {
                assert_eq!(length, 0);
            } else {
                let mut bytes = vec![0; length];
                reader.read_exact(&mut bytes).map_err(|e| e.to_string())?;
                assert_eq!(
                    serde_json::from_slice::<Value>(&bytes).map_err(|e| e.to_string())?,
                    body
                );
            }
            let text = if reply.is_null() {
                String::new()
            } else {
                reply.to_string()
            };
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{text}",
                text.len()
            )
            .map_err(|e| e.to_string())?;
        }
        Ok(())
    });
    let client = Joplin {
        base,
        token: "secret".into(),
        agent: super::super::agent(Duration::from_secs(2)),
    };
    run(&client)?;
    server.join().map_err(|_| "Web Clipper mock failed")??;
    Ok(())
}

fn metadata() -> Value {
    json!({"title":"Work","deleted_time":0,"encryption_applied":0})
}

#[test]
fn only_trashes_a_notebook_when_it_has_no_notes_or_children() -> TestResult {
    let book = (format!("GET /folders/{BOOK}"), Value::Null, metadata());
    let notes = (
        format!("GET /folders/{BOOK}/notes"),
        Value::Null,
        json!({"items":[]}),
    );
    check(
        vec![
            book.clone(),
            notes.clone(),
            (
                "GET /folders".into(),
                Value::Null,
                json!([{"id":BOOK,"title":"Work","children":[{"id":NOTE,"title":"Sub"}]}]),
            ),
            book,
            notes,
            (
                "GET /folders".into(),
                Value::Null,
                json!([{"id":BOOK,"title":"Work"}]),
            ),
            (format!("DELETE /folders/{BOOK}"), Value::Null, Value::Null),
        ],
        |client| {
            let item = Item::new(BOOK, "Work", ItemKind::Folder);
            assert!(matches!(client.trash(&item), Err(JoplinError::NotEmpty)));
            assert_eq!(client.trash(&item)?, Response::Changed);
            Ok(())
        },
    )
}

#[test]
fn creates_root_and_nested_notebooks_and_an_empty_note() -> TestResult {
    let get = (format!("GET /folders/{BOOK}"), Value::Null, metadata());
    let folder = json!({"id":BOOK,"title":"Work"});
    check(
        vec![
            ("POST /folders".into(), json!({"title":"Work"}), folder),
            get.clone(),
            (
                "POST /folders".into(),
                json!({"title":"Sub","parent_id":BOOK}),
                json!({"id":NOTE,"title":"Sub"}),
            ),
            get,
            (
                "POST /notes".into(),
                json!({"title":"Café","parent_id":BOOK,"body":""}),
                json!({"id":NOTE,"title":"Café"}),
            ),
        ],
        |client| {
            client.create(None, ItemKind::Folder, "Work")?;
            client.create(Some(BOOK), ItemKind::Folder, "Sub")?;
            let result = client.create(Some(BOOK), ItemKind::Document, "Café")?;
            assert!(
                matches!(result,Response::Created {item} if item == Item::new(NOTE,"Café",ItemKind::Document))
            );
            Ok(())
        },
    )
}

#[test]
fn metadata_changes_never_write_note_text_and_delete_uses_trash() -> TestResult {
    let get = (format!("GET /notes/{NOTE}"), Value::Null, metadata());
    check(
        vec![
            get.clone(),
            (
                format!("PUT /notes/{NOTE}"),
                json!({"title":"New"}),
                json!({"id":NOTE,"title":"New"}),
            ),
            (format!("GET /folders/{BOOK}"), Value::Null, metadata()),
            get.clone(),
            (
                format!("PUT /notes/{NOTE}"),
                json!({"parent_id":BOOK}),
                json!({"id":NOTE,"parent_id":BOOK}),
            ),
            get,
            (format!("DELETE /notes/{NOTE}"), Value::Null, Value::Null),
        ],
        |client| {
            let item = Item::new(NOTE, "Work", ItemKind::Document);
            client.rename(&item, "New")?;
            client.move_note(&item, BOOK)?;
            client.trash(&item)?;
            Ok(())
        },
    )
}

#[test]
fn refuses_stale_or_locked_notes_and_nonempty_folders() -> TestResult {
    let locked = json!({"title":"Work","deleted_time":0,"encryption_applied":0,"is_locked":1});
    check(
        vec![
            (format!("GET /notes/{NOTE}"), Value::Null, metadata()),
            (format!("GET /notes/{NOTE}"), Value::Null, locked),
            (format!("GET /folders/{BOOK}"), Value::Null, metadata()),
            (
                format!("GET /folders/{BOOK}/notes"),
                Value::Null,
                json!({"items":[{"id":NOTE}]}),
            ),
        ],
        |client| {
            let stale = Item::new(NOTE, "Old", ItemKind::Document);
            assert!(matches!(client.trash(&stale), Err(JoplinError::Changed)));
            assert!(matches!(
                client.rename(&stale, "A"),
                Err(JoplinError::Locked)
            ));
            assert!(matches!(
                client.trash(&Item::new(BOOK, "Work", ItemKind::Folder)),
                Err(JoplinError::NotEmpty)
            ));
            assert!(matches!(
                client.create(None, ItemKind::Folder, " "),
                Err(JoplinError::InvalidTitle)
            ));
            assert!(matches!(
                client.move_note(&stale, "../bad"),
                Err(JoplinError::NotFound)
            ));
            Ok(())
        },
    )
}
