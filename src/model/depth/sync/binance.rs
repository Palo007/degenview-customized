//! Binance's depth stream: a REST snapshot with a `lastUpdateId`, then diffs that each cover the
//! update ids `U..=u`. Binance's rule is one for every diff, the first included: a diff that ends
//! at or before the book's update id is old news and is dropped; one that starts after the id
//! plus one has missed updates and the book is rebuilt from a new snapshot; anything between holds
//! the update that comes next and is applied, even when it also repeats updates the book already
//! has (levels carry absolute sizes, so applying them again changes nothing).

use super::{BookSync, Verdict};
use crate::model::depth::BookEvent;

#[derive(Debug, Default)]
enum State {
    /// No snapshot yet, or the stream has a gap: a diff cannot be placed.
    #[default]
    Waiting,
    /// The book holds every update up to this id (the snapshot's, then the last diff applied).
    Synced(u64),
}

/// A snapshot fetched over REST, then diffs that must follow it without a gap.
#[derive(Debug, Default)]
pub struct DiffStream {
    state: State,
}

impl BookSync for DiffStream {
    fn judge(&mut self, event: &BookEvent) -> Verdict {
        let delta = match event {
            BookEvent::Snapshot(snapshot) => {
                self.state = State::Synced(snapshot.id);
                return Verdict::Replace;
            }
            BookEvent::Delta(delta) => delta,
        };
        let State::Synced(id) = self.state else {
            return Verdict::Gap;
        };
        if delta.last <= id {
            return Verdict::Stale;
        }
        if delta.first > id + 1 {
            self.state = State::Waiting;
            return Verdict::Gap;
        }
        self.state = State::Synced(delta.last);
        Verdict::Apply
    }

    fn needs_snapshot(&self) -> bool {
        matches!(self.state, State::Waiting)
    }

    fn is_synced(&self) -> bool {
        !self.needs_snapshot()
    }

    fn reset(&mut self) {
        self.state = State::Waiting;
    }
}

#[derive(Debug, Default)]
enum FuturesState {
    /// No snapshot yet, or the chain broke: a diff cannot be placed.
    #[default]
    Waiting,
    /// The snapshot is in, and the first diff that reaches it has not come.
    Starting(u64),
    /// The book holds every update up to this id, the `u` of the last diff applied.
    Chained(u64),
}

/// Binance USDⓈ-M futures' local book. After the snapshot, diffs with a `u` below its
/// `lastUpdateId` are dropped and the first one applied must have `U <= lastUpdateId <= u`; after
/// that each diff names the one before it in `pu`, and a `pu` that is not the last `u` is a break
/// in the chain: the book is rebuilt from a new snapshot.
#[derive(Debug, Default)]
pub struct FuturesDiffStream {
    state: FuturesState,
}

impl BookSync for FuturesDiffStream {
    fn judge(&mut self, event: &BookEvent) -> Verdict {
        let delta = match event {
            BookEvent::Snapshot(snapshot) => {
                self.state = FuturesState::Starting(snapshot.id);
                return Verdict::Replace;
            }
            BookEvent::Delta(delta) => delta,
        };
        match self.state {
            FuturesState::Waiting => Verdict::Gap,
            FuturesState::Starting(id) => {
                if delta.last < id {
                    Verdict::Stale
                } else if delta.first > id {
                    self.state = FuturesState::Waiting;
                    Verdict::Gap
                } else {
                    self.state = FuturesState::Chained(delta.last);
                    Verdict::Apply
                }
            }
            FuturesState::Chained(last) => {
                if delta.previous == Some(last) {
                    self.state = FuturesState::Chained(delta.last);
                    Verdict::Apply
                } else {
                    self.state = FuturesState::Waiting;
                    Verdict::Gap
                }
            }
        }
    }

    fn needs_snapshot(&self) -> bool {
        matches!(self.state, FuturesState::Waiting)
    }

    fn is_synced(&self) -> bool {
        !self.needs_snapshot()
    }

    fn reset(&mut self) {
        self.state = FuturesState::Waiting;
    }
}
