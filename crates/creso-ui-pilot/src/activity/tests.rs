use std::path::Path;

use creso_pilot::FleetEvent;
use gpui_kit::TestAppContext;

use super::is_working;
use crate::pilot::PilotHub;

#[gpui_kit::test]
fn the_pilot_works_from_play_until_it_is_paused_or_stopped(cx: &TestAppContext) {
    cx.update(|cx| {
        assert!(!is_working(cx));
        let pilot = PilotHub::project(Path::new("/nonexistent/creso-pilot-activity"), cx);
        assert!(!is_working(cx), "an open Pilot view is no work");
        for (event, working) in [
            (FleetEvent::Play, true),
            (FleetEvent::Pause, false),
            (FleetEvent::Play, true),
            (FleetEvent::Stop, false),
        ] {
            pilot.update(cx, |pilot, _| {
                // Only the coordinator: its actions would start real work.
                let _ = pilot.fleet.apply(event);
            });
            assert_eq!(is_working(cx), working);
        }
    });
}
