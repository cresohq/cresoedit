use std::error::Error;
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use zbus::blocking::connection::Builder;

use super::*;

type TestResult = Result<(), Box<dyn Error + Send + Sync>>;

const LIMIT: Duration = Duration::from_secs(10);

/// A desktop that shows one notification after the other and remembers what it was told.
struct Desktop {
    told: Sender<String>,
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Desktop {
    #[expect(
        clippy::too_many_arguments,
        clippy::needless_pass_by_value,
        reason = "the interface of the desktop"
    )]
    fn notify(
        &self,
        app: &str,
        replaces: u32,
        icon: &str,
        title: &str,
        body: &str,
        actions: Vec<String>,
        hints: HashMap<String, Value<'_>>,
        timeout: i32,
    ) -> u32 {
        let _ = (app, replaces, icon, hints);
        let told = format!("{title}|{body}|{}|{timeout}", actions.join(","));
        let _ = self.told.send(told);
        7
    }

    fn close_notification(&self, id: u32) {
        let _ = self.told.send(format!("close {id}"));
    }
}

struct Shown {
    desktop: Connection,
    told: Receiver<String>,
    notice: SystemNotice,
    clicked: Receiver<Option<String>>,
}

fn shown() -> Result<Shown, Box<dyn Error + Send + Sync>> {
    let (ours, theirs) = UnixStream::pair()?;
    let (told, tells) = channel();
    let served = thread::spawn(move || {
        let guid = zbus::Guid::generate();
        Builder::async_io_unix_stream(theirs)
            .server(guid)?
            .p2p()
            .serve_at(PATH, Desktop { told })?
            .build()
    });
    let connection = Builder::async_io_unix_stream(ours).p2p().build()?;
    let desktop = served.join().map_err(|_| "the desktop failed")??;
    let (click, clicked) = channel();
    let text = NoticeText {
        title: "Asks",
        body: "a <b> & c",
        click: "Open",
    };
    let notice = SystemNotice::show_on(connection, text, move |token| {
        let _ = click.send(token);
    })?;
    Ok(Shown {
        desktop,
        told: tells,
        notice,
        clicked,
    })
}

impl Shown {
    fn say(&self, signal: &str, id: u32, value: &str) -> zbus::Result<()> {
        let to = None::<&str>;
        self.desktop
            .emit_signal(to, PATH, SERVICE, signal, &(id, value))
    }
}

#[test]
fn a_click_brings_the_token_and_another_notification_does_not_count() -> TestResult {
    let shown = shown()?;
    let told = shown.told.recv_timeout(LIMIT)?;
    assert_eq!(told, "Asks|a &lt;b&gt; &amp; c|default,Open|0");
    shown.say("ActionInvoked", 8, "default")?;
    shown.say("ActivationToken", 7, "to-the-front")?;
    shown.say("ActionInvoked", 7, "default")?;
    let token = shown.clicked.recv_timeout(LIMIT)?;
    assert_eq!(token.as_deref(), Some("to-the-front"));
    Ok(())
}

#[test]
fn it_is_taken_back_and_one_the_user_closed_is_no_click() -> TestResult {
    let shown = shown()?;
    shown.told.recv_timeout(LIMIT)?;
    let to = None::<&str>;
    shown
        .desktop
        .emit_signal(to, PATH, SERVICE, "NotificationClosed", &(7_u32, 2_u32))?;
    // The end of the thread drops what a click would call.
    assert!(shown.clicked.recv_timeout(LIMIT).is_err());
    drop(shown.notice);
    assert_eq!(shown.told.recv_timeout(LIMIT)?, "close 7");
    Ok(())
}
