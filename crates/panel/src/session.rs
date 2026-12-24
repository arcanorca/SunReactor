//! What the panel knows of the daemon and what it has asked of it: requests
//! matched to answers, `busy` asked again, a refusal undone, slider writes
//! held back while the slider still moves.

use std::time::{Duration, Instant};

use chrono::{Local, TimeZone};
use sunreactor::ipc::{DayCurveResponse, ErrorCode, Request, Response, StatusResponse};

use crate::{Action, RequestId};

const BUSY_FOR: Duration = Duration::from_secs(30);
const BUSY_AGAIN: Duration = Duration::from_secs(1);
/// A slider writes once it has rested this long, or is let go.
const REST: Duration = Duration::from_millis(250);
/// How long a value asked for is shown though the status does not say it.
const PATIENCE: Duration = Duration::from_secs(5);
const ERROR_FOR: Duration = Duration::from_secs(12);

/// What a request changes; a later one of the same replaces it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Control {
    /// One display's brightness, or all of them.
    Percent(Option<String>),
    Limits(String),
    Forget(String),
    Mode,
    Dimming,
    Weather,
    Curve,
}

fn control(request: &Request) -> Control {
    match request {
        Request::SetOverride { monitor_id, .. } => Control::Percent(monitor_id.clone()),
        Request::SetMonitorLimits { monitor_id, .. } => Control::Limits(monitor_id.clone()),
        Request::Forget { monitor_id } => Control::Forget(monitor_id.clone()),
        Request::SetCloudDimming { .. } => Control::Dimming,
        Request::RefreshWeather => Control::Weather,
        Request::DayCurve { .. } => Control::Curve,
        _ => Control::Mode,
    }
}

#[derive(Debug)]
struct Sent {
    /// `None` while it waits to be asked again.
    id: Option<RequestId>,
    request: Request,
    first: Instant,
    again: Instant,
}

/// A value the user set that the status does not show yet.
#[derive(Debug)]
struct Asked {
    control: Control,
    value: (u8, u8),
    at: Instant,
}

/// Why a change did not happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    Busy,
    Offline,
    Refused(String),
}

#[derive(Debug, Default)]
pub struct Session {
    pub status: Option<StatusResponse>,
    pub curve: Option<DayCurveResponse>,
    /// Set when the daemon cannot be spoken to; `true` for a version that
    /// does not fit.
    pub offline: Option<bool>,
    pub failure: Option<(Failure, Instant)>,
    next_id: RequestId,
    sent: Vec<Sent>,
    /// Slider writes waiting for the slider to rest.
    resting: Vec<(Request, Instant)>,
    asked: Vec<Asked>,
    curve_day: Option<chrono::NaiveDate>,
    outbox: Vec<Action>,
}

impl Session {
    pub fn take_outbox(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.outbox)
    }

    fn dispatch(&mut self, request: Request, first: Instant, now: Instant) {
        self.next_id += 1;
        let id = self.next_id;
        self.sent
            .retain(|s| control(&s.request) != control(&request));
        self.sent.push(Sent {
            id: Some(id),
            request: request.clone(),
            first,
            again: now,
        });
        self.outbox.push(Action::Send { id, request });
    }

    pub fn send(&mut self, request: Request, now: Instant) {
        self.resting
            .retain(|(r, _)| control(r) != control(&request));
        self.dispatch(request, now, now);
    }

    /// A write of a slider that is still moving.
    pub fn send_when_rested(&mut self, request: Request, now: Instant) {
        self.resting
            .retain(|(r, _)| control(r) != control(&request));
        self.resting.push((request, now + REST));
    }

    /// The slider was let go.
    pub fn flush(&mut self, now: Instant) {
        for (request, _) in std::mem::take(&mut self.resting) {
            self.dispatch(request, now, now);
        }
    }

    pub fn ask(&mut self, control: Control, value: (u8, u8), now: Instant) {
        self.asked.retain(|a| a.control != control);
        self.asked.push(Asked {
            control,
            value,
            at: now,
        });
    }

    pub fn asked(&self, control: &Control) -> Option<(u8, u8)> {
        self.asked
            .iter()
            .find(|a| a.control == *control)
            .map(|a| a.value)
    }

    fn in_flight(&self, wanted: &Control) -> bool {
        self.sent.iter().any(|s| control(&s.request) == *wanted)
            || self.resting.iter().any(|(r, _)| control(r) == *wanted)
    }

    pub fn clear_asked(&mut self) {
        self.asked.clear();
        self.resting.clear();
    }

    /// The value the status holds for a control.
    fn reported(&self, control: &Control) -> Option<(u8, u8)> {
        let status = self.status.as_ref()?;
        let monitor = |id: &str| status.monitors.iter().find(|m| m.logical_id == id);
        match control {
            Control::Percent(Some(id)) => {
                let m = monitor(id)?;
                Some((m.override_percent.or(m.last_applied_percent)?, 0))
            }
            Control::Percent(None) => status.global_override_percent.map(|p| (p, 0)),
            Control::Limits(id) => {
                let m = monitor(id)?;
                Some((m.min_pct?, m.max_pct?))
            }
            Control::Dimming => status
                .weather
                .as_ref()
                .map(|w| (w.cloud_dimming_percent, 0)),
            _ => None,
        }
    }

    fn settle(&mut self, now: Instant) {
        let keep: Vec<bool> = self
            .asked
            .iter()
            .map(|a| {
                self.in_flight(&a.control)
                    || (self.reported(&a.control) != Some(a.value) && now < a.at + PATIENCE)
            })
            .collect();
        let mut keep = keep.into_iter();
        self.asked.retain(|_| keep.next().unwrap_or(false));
    }

    pub fn receive(&mut self, reply_to: Option<RequestId>, response: Response, now: Instant) {
        let sent = reply_to.and_then(|id| {
            let at = self.sent.iter().position(|s| s.id == Some(id))?;
            Some(self.sent.remove(at))
        });
        // An answer to a request a later one has replaced says nothing now.
        if reply_to.is_some() && sent.is_none() {
            return;
        }
        match response {
            Response::Status { status } => {
                self.offline = None;
                let day = i64::try_from(status.now_epoch_s)
                    .ok()
                    .and_then(|t| Local.timestamp_opt(t, 0).single())
                    .map(|t| t.date_naive());
                let changed = self.status.as_ref().is_none_or(|old| {
                    !old.monitors
                        .iter()
                        .map(|m| (&m.logical_id, m.min_pct, m.max_pct))
                        .eq(status
                            .monitors
                            .iter()
                            .map(|m| (&m.logical_id, m.min_pct, m.max_pct)))
                });
                self.status = Some(status);
                self.settle(now);
                if (changed || day != self.curve_day) && !self.in_flight(&Control::Curve) {
                    self.curve_day = day;
                    self.send(Request::DayCurve { monitor_id: None }, now);
                }
            }
            Response::DayCurve { day_curve } => self.curve = Some(day_curve),
            Response::Ack { .. } => {
                self.failure = None;
                if let Some(sent) = sent {
                    if matches!(control(&sent.request), Control::Dimming | Control::Weather) {
                        self.send(Request::DayCurve { monitor_id: None }, now);
                    }
                }
            }
            Response::Error { code, message } => self.refused(sent, code, message, now),
            _ => {}
        }
    }

    fn refused(&mut self, sent: Option<Sent>, code: ErrorCode, message: String, now: Instant) {
        let Some(sent) = sent else {
            if code == ErrorCode::UnsupportedVersion {
                self.offline = Some(true);
            }
            return;
        };
        let what = control(&sent.request);
        if code == ErrorCode::Busy && now < sent.first + BUSY_FOR {
            self.sent.push(Sent {
                id: None,
                again: now + BUSY_AGAIN,
                ..sent
            });
            return;
        }
        self.asked.retain(|a| a.control != what);
        if what == Control::Curve {
            // An older daemon has no curve: the card stays away.
            return;
        }
        let failure = if code == ErrorCode::Busy {
            Failure::Busy
        } else {
            Failure::Refused(message)
        };
        self.failure = Some((failure, now));
    }

    pub fn disconnected(&mut self, now: Instant) {
        let unsent = self
            .sent
            .iter()
            .any(|s| control(&s.request) != Control::Curve);
        self.offline = Some(false);
        self.sent.clear();
        self.clear_asked();
        self.curve_day = None;
        self.failure = unsent.then_some((Failure::Offline, now));
    }

    /// What has come due by now.
    pub fn tick(&mut self, now: Instant) {
        let (due, resting) = std::mem::take(&mut self.resting)
            .into_iter()
            .partition::<Vec<_>, _>(|(_, at)| *at <= now);
        self.resting = resting;
        for (request, _) in due {
            self.dispatch(request, now, now);
        }
        let again: Vec<(Request, Instant)> = self
            .sent
            .iter()
            .filter(|s| s.id.is_none() && s.again <= now)
            .map(|s| (s.request.clone(), s.first))
            .collect();
        for (request, first) in again {
            self.dispatch(request, first, now);
        }
        if self
            .failure
            .as_ref()
            .is_some_and(|(_, at)| now >= *at + ERROR_FOR)
        {
            self.failure = None;
        }
        self.settle(now);
    }

    /// When [`Session::tick`] has something to do next.
    pub fn next_due(&self) -> Option<Instant> {
        let waiting = self.sent.iter().filter(|s| s.id.is_none()).map(|s| s.again);
        let resting = self.resting.iter().map(|(_, at)| *at);
        let patience = self.asked.iter().map(|a| a.at + PATIENCE);
        let failure = self.failure.as_ref().map(|(_, at)| *at + ERROR_FOR);
        waiting.chain(resting).chain(patience).chain(failure).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(percent: u8) -> Request {
        Request::SetOverride {
            monitor_id: Some(String::from("a")),
            percent,
            minutes: Some(60),
        }
    }

    fn ids(session: &mut Session) -> Vec<(RequestId, Request)> {
        session
            .take_outbox()
            .into_iter()
            .filter_map(|a| match a {
                Action::Send { id, request } => Some((id, request)),
                _ => None,
            })
            .collect()
    }

    fn error(code: ErrorCode) -> Response {
        Response::Error {
            code,
            message: String::from("no"),
        }
    }

    #[test]
    fn busy_is_asked_again_for_thirty_seconds() {
        let mut s = Session::default();
        let start = Instant::now();
        s.ask(control(&set(40)), (40, 0), start);
        s.send(set(40), start);
        let first = ids(&mut s)[0].0;
        s.receive(Some(first), error(ErrorCode::Busy), start);
        assert!(s.failure.is_none());
        s.tick(start + BUSY_AGAIN);
        let (second, request) = ids(&mut s)[0].clone();
        assert_eq!(request, set(40));
        assert_eq!(s.asked(&control(&set(40))), Some((40, 0)));
        s.receive(Some(second), error(ErrorCode::Busy), start + BUSY_FOR);
        assert_eq!(s.failure.map(|f| f.0), Some(Failure::Busy));
        assert!(s.asked.is_empty());
    }

    #[test]
    fn a_refusal_puts_the_control_back_and_a_late_answer_is_ignored() {
        let mut s = Session::default();
        let now = Instant::now();
        s.ask(control(&set(40)), (40, 0), now);
        s.send(set(40), now);
        let old = ids(&mut s)[0].0;
        s.send(set(60), now);
        let new = ids(&mut s)[0].0;
        s.receive(Some(old), error(ErrorCode::InvalidRequest), now);
        assert!(s.failure.is_none() && !s.asked.is_empty());
        s.receive(Some(new), error(ErrorCode::InvalidRequest), now);
        assert_eq!(s.failure.map(|f| f.0), Some(Failure::Refused("no".into())));
        assert!(s.asked.is_empty());
    }

    #[test]
    fn a_moving_slider_writes_when_it_rests() {
        let mut s = Session::default();
        let now = Instant::now();
        s.send_when_rested(set(40), now);
        s.send_when_rested(set(41), now + Duration::from_millis(100));
        s.tick(now + REST);
        assert!(ids(&mut s).is_empty());
        s.tick(now + REST + Duration::from_millis(100));
        assert_eq!(ids(&mut s)[0].1, set(41));
    }
}
