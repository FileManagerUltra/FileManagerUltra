//! What a phone reports by itself: objects added, removed or changed while it is connected.
//! Android reports these for the folders it was asked to list.
//!
//! A report is only a hint. It makes the app check the folders on show right away
//! ([`MtpFs::check`](crate::MtpFs::check)) and says which files to ask about again; names,
//! sizes and dates always come from a request of our own. Reports may be missing (the phone
//! drops them when many files change at once), so the regular checks go on beside them.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::codec::{HEADER, Header, Kind, Params};
use crate::device::Id;
use crate::ops::ev;

/// Something changed on the phone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// An object or storage came or went.
    Listing,
    /// An object's size or date changed.
    Object(Id),
}

/// Receives a phone's events, on whichever thread they arrive. Must not block.
pub type Sink = Arc<dyn Fn(Event) + Send + Sync>;

/// Receives raw MTP events from a transport.
pub type RawSink = Box<dyn Fn(&Params) + Send>;

/// What an MTP event means here; `None` for events of no interest.
pub fn meaning(event: &Params) -> Option<Event> {
    if event.kind != Kind::Event {
        return None;
    }
    match event.code {
        ev::OBJECT_ADDED | ev::OBJECT_REMOVED | ev::STORE_ADDED | ev::STORE_REMOVED => {
            Some(Event::Listing)
        }
        ev::OBJECT_INFO_CHANGED => event.params.first().map(|h| Event::Object(Id::Handle(*h))),
        _ => None,
    }
}

/// Puts event containers together from the interrupt endpoint's packets.
#[derive(Debug, Default)]
pub struct Packets(Vec<u8>);

/// Header and five parameters.
const MAX_EVENT: usize = HEADER + 4 * 5;

impl Packets {
    /// Add one packet; the event it completes, if any. Anything malformed is dropped, and
    /// the next packet starts afresh.
    pub fn push(&mut self, packet: &[u8]) -> Option<Params> {
        if self.0.len() + packet.len() > MAX_EVENT {
            self.0.clear();
            return None;
        }
        self.0.extend_from_slice(packet);
        if self.0.len() < HEADER {
            return None;
        }
        let wanted = Header::decode(&self.0).map(|h| h.length as usize);
        match wanted {
            Ok(len) if len <= MAX_EVENT && self.0.len() < len => None,
            _ => Params::decode(&std::mem::take(&mut self.0)).ok(),
        }
    }
}

/// Most changed objects remembered per phone; past it every listing counts as old.
const MAX_CHANGED: usize = 256;

#[derive(Default)]
struct Pending {
    /// Something changed since the app last asked.
    hinted: bool,
    changed: HashSet<Id>,
    /// More objects changed than are remembered.
    overflow: bool,
}

/// Changed objects to ask about again.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Changed {
    These(HashSet<Id>),
    TooMany,
}

type Waker = Arc<dyn Fn() + Send + Sync>;

/// Events not handled yet, per phone (device key).
#[derive(Default)]
pub(crate) struct Changes {
    phones: Mutex<HashMap<String, Pending>>,
    waker: Mutex<Option<Waker>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Changes {
    pub(crate) fn set_waker(&self, wake: Waker) {
        *lock(&self.waker) = Some(wake);
    }

    pub(crate) fn note(&self, key: &str, event: Event) {
        let first = {
            let mut phones = lock(&self.phones);
            let p = phones.entry(key.to_owned()).or_default();
            if let Event::Object(id) = event {
                if p.changed.len() < MAX_CHANGED {
                    p.changed.insert(id);
                } else {
                    p.overflow = true;
                }
            }
            !std::mem::replace(&mut p.hinted, true)
        };
        // A flood of events wakes the app once.
        if first {
            let wake = lock(&self.waker).clone();
            if let Some(wake) = wake {
                wake();
            }
        }
    }

    /// The phones that reported something since the last call.
    pub(crate) fn hinted(&self) -> Vec<String> {
        lock(&self.phones)
            .iter_mut()
            .filter_map(|(key, p)| std::mem::take(&mut p.hinted).then(|| key.clone()))
            .collect()
    }

    /// The objects of phone `key` that changed since the last call.
    pub(crate) fn take(&self, key: &str) -> Changed {
        let mut phones = lock(&self.phones);
        let Some(p) = phones.get_mut(key) else {
            return Changed::These(HashSet::new());
        };
        let changed = std::mem::take(&mut p.changed);
        if std::mem::take(&mut p.overflow) {
            Changed::TooMany
        } else {
            Changed::These(changed)
        }
    }

    pub(crate) fn forget(&self, key: &str) {
        lock(&self.phones).remove(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn event(code: u16, params: &[u32]) -> Params {
        Params {
            kind: Kind::Event,
            code,
            transaction: 0,
            params: params.to_vec(),
        }
    }

    #[test]
    fn events_arrive_whole_split_and_after_junk() {
        let e = event(ev::OBJECT_ADDED, &[7]);
        let bytes = e.encode();
        let mut p = Packets::default();
        assert_eq!(p.push(&bytes), Some(e.clone()));
        let (a, b) = bytes.split_at(8);
        assert_eq!(p.push(a), None);
        assert_eq!(p.push(b), Some(e.clone()));
        assert_eq!(p.push(&[0xFF; 20]), None);
        assert_eq!(p.push(&[0xFF; 64]), None);
        assert_eq!(p.push(&bytes), Some(e));
        assert_eq!(p.push(&[]), None);
    }

    #[test]
    fn only_changes_of_files_and_storages_matter() {
        assert_eq!(
            meaning(&event(ev::OBJECT_REMOVED, &[1])),
            Some(Event::Listing)
        );
        assert_eq!(
            meaning(&event(ev::OBJECT_INFO_CHANGED, &[9])),
            Some(Event::Object(Id::Handle(9)))
        );
        assert_eq!(meaning(&event(ev::OBJECT_INFO_CHANGED, &[])), None);
        assert_eq!(meaning(&event(ev::STORAGE_INFO_CHANGED, &[1])), None);
        let mut not_an_event = event(ev::OBJECT_ADDED, &[1]);
        not_an_event.kind = Kind::Response;
        assert_eq!(meaning(&not_an_event), None);
    }

    #[test]
    fn a_flood_of_events_wakes_once_and_stays_bounded() {
        let c = Changes::default();
        let wakes = Arc::new(AtomicU32::new(0));
        let seen = Arc::clone(&wakes);
        c.set_waker(Arc::new(move || {
            seen.fetch_add(1, Ordering::Relaxed);
        }));
        for h in 0..5000 {
            c.note("a", Event::Object(Id::Handle(h)));
        }
        assert_eq!(wakes.load(Ordering::Relaxed), 1);
        assert_eq!(c.hinted(), ["a"]);
        assert!(c.hinted().is_empty());
        assert_eq!(c.take("a"), Changed::TooMany);
        assert_eq!(c.take("a"), Changed::These(HashSet::new()));
        c.note("a", Event::Listing);
        assert_eq!(wakes.load(Ordering::Relaxed), 2);
    }
}
