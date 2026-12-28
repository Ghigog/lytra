//! Systems without song detection.

use std::time::Duration;

use crate::{SourceEvent, Stop};

pub(crate) fn run(stop: &Stop, output: &mut dyn FnMut(SourceEvent)) {
    output(SourceEvent::Unavailable {
        message: "Detecting what's playing is not supported on this system yet.".into(),
    });
    while !stop.wait(Duration::from_secs(60)) {}
}
