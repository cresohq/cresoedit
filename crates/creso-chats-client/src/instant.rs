//! Writes a point of the running clock as wall-clock time, so another program can read it.

use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize as _, Deserializer, Serialize as _, Serializer};

/// One moment in both clocks. It stays the same while the program runs, so a point written twice
/// gives the same number.
fn anchor() -> (Instant, Duration) {
    static ANCHOR: OnceLock<(Instant, Duration)> = OnceLock::new();
    *ANCHOR.get_or_init(|| {
        let wall = SystemTime::now().duration_since(UNIX_EPOCH);
        (Instant::now(), wall.unwrap_or_default())
    })
}

fn to_wall(at: Instant) -> Duration {
    let (now, wall) = anchor();
    at.checked_duration_since(now).map_or_else(
        || wall.saturating_sub(now.saturating_duration_since(at)),
        |after| wall.saturating_add(after),
    )
}

fn from_wall(at: Duration) -> Instant {
    let (now, wall) = anchor();
    let point = if at >= wall {
        now.checked_add(at.saturating_sub(wall))
    } else {
        now.checked_sub(wall.saturating_sub(at))
    };
    point.unwrap_or(now)
}

#[expect(clippy::ref_option, reason = "serde passes a reference to the field")]
pub(crate) fn serialize<S: Serializer>(
    at: &Option<Instant>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    at.map(to_wall).serialize(serializer)
}

pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Instant>, D::Error> {
    Ok(Option::<Duration>::deserialize(deserializer)?.map(from_wall))
}
