use std::error::Error;
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use tokio::runtime::Builder;
use tokio::task::LocalSet;

use super::*;

/// What was told and taken back.
static HEARD: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn hear(what: String) {
    if let Ok(mut heard) = HEARD.lock() {
        heard.push(what);
    }
}

struct Shown(String);

impl Drop for Shown {
    fn drop(&mut self) {
        hear(format!("-{}", self.0));
    }
}

#[expect(clippy::unnecessary_wraps, reason = "the type of `TellAsks`")]
fn tell(asks: &AgentAsks) -> Option<Box<dyn Send>> {
    hear(format!("+{}", asks.title));
    Some(Box::new(Shown(asks.title.clone())))
}

#[test]
fn a_question_that_could_not_be_told_is_told_again() {
    static TRIES: AtomicUsize = AtomicUsize::new(0);
    fn second_time(_: &AgentAsks) -> Option<Box<dyn Send>> {
        (TRIES.fetch_add(1, Ordering::Relaxed) == 1).then(|| Box::new(()) as Box<dyn Send>)
    }
    let asks = AgentAsks {
        chat: ChatLink {
            project: "/app".into(),
            chat_id: "chat".into(),
        },
        title: String::from("Chat"),
        program: "/cresoedit".into(),
    };
    let pauses = [Duration::from_millis(1); 5];
    thread::scope(|scope| {
        let (shows, ended) = channel::<()>();
        let asks = &asks;
        scope.spawn(move || show(second_time, asks, &ended, &pauses));
        thread::sleep(Duration::from_millis(100));
        drop(shows);
    });
    assert_eq!(TRIES.load(Ordering::Relaxed), 2);
    // Nobody needs it any more.
    let (shows, ended) = channel::<()>();
    drop(shows);
    show(second_time, &asks, &ended, &[Duration::from_secs(60)]);
    assert_eq!(TRIES.load(Ordering::Relaxed), 3);
}

fn question(name: &str) -> OpenQuestion {
    OpenQuestion {
        project: "/app".into(),
        chat_id: "chat".into(),
        request: name.into(),
        title: name.into(),
    }
}

/// Everything heard, once there are `count` of them.
fn heard(count: usize) -> Vec<String> {
    for _ in 0..500 {
        if HEARD.lock().is_ok_and(|heard| heard.len() >= count) {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    HEARD.lock().map_or_default(|heard| heard.clone())
}

#[test]
fn each_question_is_told_once_and_only_when_nobody_is_there() -> Result<(), Box<dyn Error>> {
    const WAIT: Duration = Duration::from_millis(100);
    let runtime = Builder::new_current_thread().enable_time().build()?;
    LocalSet::new().block_on(&runtime, async {
        let mut asks = Asks::new(tell);
        asks.wait = WAIT;
        let looks = Rc::new(Cell::new(0));
        let look = |open: &[&str], alone, wanted| {
            let looks = Rc::clone(&looks);
            let open = open.iter().map(|name| question(name)).collect();
            asks.look(open, alone, wanted, move || looks.set(looks.get() + 1));
        };
        look(&["a"], false, true);
        look(&["a"], true, true);
        // The editor was only started again.
        tokio::time::sleep(WAIT / 2).await;
        look(&["a"], false, true);
        look(&["a"], true, true);
        assert_eq!(heard(0), [""; 0]);
        tokio::time::sleep(WAIT * 2).await;
        assert!(looks.get() > 0, "nothing else says that it is time");
        look(&["a"], true, true);
        look(&["a"], true, true);
        assert_eq!(heard(1), ["+a"]);
        look(&["b"], true, true);
        assert_eq!(heard(3).len(), 3, "the next question of the same chat");
        look(&["b"], false, true);
        assert_eq!(heard(4).last().map(String::as_str), Some("-b"));
        look(&["b"], true, true);
        tokio::time::sleep(WAIT * 2).await;
        look(&["b"], true, true);
        look(&["b", "c"], true, false);
        look(&["b", "c"], true, true);
    });
    assert_eq!(heard(4).len(), 4, "known ones, and one while it was off");
    Ok(())
}
