//! Small bounded queue for Win32 messages that arrive synchronously while
//! `TrayApp` is temporarily borrowed out of thread-local storage (e.g. during
//! `ShowWindow`, `SetForegroundWindow`, or `SetWindowPos`).

use std::collections::VecDeque;

/// Maximum queued nested events before the oldest non-fatal event is dropped.
pub const MAX_PENDING_EVENTS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub enum PendingEvent {
    TaskbarCreated,
    OpenPanel,
    PipeEvent,
    SessionLocked(bool),
    DisplayOff(bool),
    SystemSettingsChanged,
    DpiChanged,
    DoctorReportDone,
    Destroy,
}

#[derive(Debug, Default)]
pub struct PendingQueue {
    items: VecDeque<PendingEvent>,
}

impl PendingQueue {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            items: VecDeque::new(),
        }
    }

    /// Enqueues an event, preserving order. Consecutive identical events are
    /// coalesced, and if the queue is full the oldest entry is dropped.
    pub fn push(&mut self, event: PendingEvent) {
        if self.items.back() == Some(&event) {
            return;
        }
        if self.items.len() >= MAX_PENDING_EVENTS {
            self.items.pop_front();
        }
        self.items.push_back(event);
    }

    pub fn pop_front(&mut self) -> Option<PendingEvent> {
        self.items.pop_front()
    }

    #[cfg(test)]
    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_order_and_coalesces_duplicates() {
        let mut q = PendingQueue::new();
        q.push(PendingEvent::PipeEvent);
        q.push(PendingEvent::PipeEvent);
        q.push(PendingEvent::SessionLocked(true));
        q.push(PendingEvent::DpiChanged);
        q.push(PendingEvent::TaskbarCreated);

        assert_eq!(q.len(), 4);
        assert_eq!(q.pop_front(), Some(PendingEvent::PipeEvent));
        assert_eq!(q.pop_front(), Some(PendingEvent::SessionLocked(true)));
        assert_eq!(q.pop_front(), Some(PendingEvent::DpiChanged));
        assert_eq!(q.pop_front(), Some(PendingEvent::TaskbarCreated));
        assert_eq!(q.pop_front(), None);
    }

    #[test]
    fn bounds_queue_size_by_dropping_oldest() {
        let mut q = PendingQueue::new();
        for i in 0..(MAX_PENDING_EVENTS + 10) {
            q.push(if i % 2 == 0 {
                PendingEvent::DisplayOff(true)
            } else {
                PendingEvent::DisplayOff(false)
            });
        }
        assert_eq!(q.len(), MAX_PENDING_EVENTS);
    }
}
