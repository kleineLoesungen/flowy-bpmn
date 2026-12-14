//! Durations in working days (ADR 22, issue #82): how long a flow takes at
//! most, its throughput time.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::call::Call;
use crate::{NodeKind, ProcessModel};

/// The longest way through a flow in working days.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Throughput {
    pub days: u32,
    /// Tasks and call tasks whose days are not known; they count as none.
    pub without: u32,
}

impl ProcessModel {
    /// The longest way from the start in working days: after a choice the
    /// longer branch counts, of parallel branches the longest, and a way back
    /// is walked once. A task counts with its duration, a call task with what
    /// `called` says the flow it starts takes (that flow's throughput, not set
    /// by hand). `None` while no task has a duration.
    #[must_use]
    pub fn throughput(&self, called: impl Fn(&Call) -> Option<u32>) -> Option<Throughput> {
        let weights: HashMap<&str, Option<u32>> = self
            .nodes
            .iter()
            .filter_map(|node| match node.kind {
                NodeKind::UserTask => Some((node.id.as_str(), node.duration)),
                NodeKind::Call => Some((node.id.as_str(), node.call.as_ref().and_then(&called))),
                _ => None,
            })
            .collect();
        if weights.values().all(Option::is_none) {
            return None;
        }
        let mut walk = Walk {
            model: self,
            weights: &weights,
            longest: HashMap::new(),
            on_path: HashSet::new(),
        };
        let days = walk.longest(&self.start_event().id);
        let without = weights.values().filter(|days| days.is_none()).count();
        Some(Throughput {
            days,
            without: u32::try_from(without).unwrap_or(u32::MAX),
        })
    }
}

/// A depth-first walk that remembers the longest way on from each node.
struct Walk<'a> {
    model: &'a ProcessModel,
    weights: &'a HashMap<&'a str, Option<u32>>,
    longest: HashMap<&'a str, u32>,
    on_path: HashSet<&'a str>,
}

impl<'a> Walk<'a> {
    fn longest(&mut self, id: &'a str) -> u32 {
        if let Some(days) = self.longest.get(id) {
            return *days;
        }
        self.on_path.insert(id);
        let mut next = 0;
        for flow in self.model.outgoing(id) {
            // A flow back to a node on the way closes a loop: walked once, not again.
            if !self.on_path.contains(flow.target.as_str()) {
                next = next.max(self.longest(&flow.target));
            }
        }
        self.on_path.remove(id);
        let days = self.weights.get(id).copied().flatten().unwrap_or(0) + next;
        self.longest.insert(id, days);
        days
    }
}
