//! Fan-out for [`CoreEvent`]s.
//!
//! The core never assumes how many frontends exist: the Tauri webview, a
//! `edexd` socket client and the test suite can all subscribe. Senders that
//! disappeared are pruned on the next publish, so a closed window cannot leak.

use std::sync::{Arc, Mutex};

use crossbeam_channel::{unbounded, Receiver, Sender};
use edex_proto::CoreEvent;

#[derive(Clone, Default)]
pub struct EventBus {
    subs: Arc<Mutex<Vec<Sender<CoreEvent>>>>,
}

impl EventBus {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a listener. Dropping the returned receiver simply detaches it.
    pub fn subscribe(&self) -> Receiver<CoreEvent> {
        let (tx, rx) = unbounded();
        self.subs.lock().expect("bus poisoned").push(tx);
        rx
    }

    pub fn send(&self, event: CoreEvent) {
        let mut subs = self.subs.lock().expect("bus poisoned");
        subs.retain(|tx| tx.send(event.clone()).is_ok());
    }

    /// Current number of live listeners; handy in tests and diagnostics.
    pub fn len(&self) -> usize {
        self.subs.lock().expect("bus poisoned").len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossbeam_channel::RecvTimeoutError;
    use std::time::Duration;

    fn notice() -> CoreEvent {
        CoreEvent::Notice {
            level: edex_proto::NoticeLevel::Info,
            message: "boot".into(),
            silent: false,
        }
    }

    #[test]
    fn every_subscriber_sees_every_event() {
        let bus = EventBus::new();
        let a = bus.subscribe();
        let b = bus.subscribe();
        assert_eq!(bus.len(), 2);

        bus.send(notice());

        for rx in [a, b] {
            let ev = rx.recv_timeout(Duration::from_secs(1)).unwrap();
            assert!(matches!(ev, CoreEvent::Notice { .. }));
        }
    }

    #[test]
    fn dropped_subscribers_are_pruned() {
        let bus = EventBus::new();
        let keep = bus.subscribe();
        {
            let _gone = bus.subscribe();
        }
        // The second sender is still registered until we publish once.
        bus.send(notice());
        assert_eq!(bus.len(), 1);
        assert!(keep.try_recv().is_ok());
    }

    #[test]
    fn publishing_without_listeners_is_harmless() {
        let bus = EventBus::new();
        bus.send(notice());
        assert!(bus.is_empty());
        assert_eq!(bus.subscribe().recv_timeout(Duration::from_millis(10)).unwrap_err(), RecvTimeoutError::Timeout);
    }
}
