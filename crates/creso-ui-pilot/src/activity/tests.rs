use std::path::Path;

use creso_kit::TestAppContext;
use creso_pilot::FleetEvent;

use super::is_working;
use crate::pilot::PilotHub;

#[creso_kit::test]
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

#[creso_kit::test]
fn turning_the_pilot_off_stops_it_and_keeps_it_stopped(cx: &TestAppContext) {
    cx.update(|cx| {
        let pilot = PilotHub::project(Path::new("/nonexistent/creso-pilot-off"), cx);
        pilot.update(cx, |pilot, _| {
            let _ = pilot.fleet.apply(FleetEvent::Play);
        });
        assert!(is_working(cx));
        PilotHub::apply_setting(false, cx);
        assert!(!is_working(cx), "turning it off is like Stop");
        pilot.update(cx, |pilot, cx| pilot.dispatch(FleetEvent::Play, cx));
        assert!(!is_working(cx), "Play does nothing while it is off");
        PilotHub::apply_setting(true, cx);
        assert!(PilotHub::enabled(cx));
        assert!(!is_working(cx), "turning it on starts nothing");
    });
}
