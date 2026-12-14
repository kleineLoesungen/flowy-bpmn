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
        let weights = self.weights(called);
        if weights.values().all(Option::is_none) {
            return None;
        }
        let days = Walk::new(self, &weights).longest(&self.start_event().id);
        let without = weights.values().filter(|days| days.is_none()).count();
        Some(Throughput {
            days,
            without: u32::try_from(without).unwrap_or(u32::MAX),
        })
    }
}

impl ProcessModel {
    /// Working days the longest way after `node_id` takes, without the node
    /// itself: what is left once that task is done, to estimate the end of an
    /// instance (ADR 22). Call tasks count as `called` says.
    #[must_use]
    pub fn days_after(&self, node_id: &str, called: impl Fn(&Call) -> Option<u32>) -> u32 {
        let weights = self.weights(called);
        let mut walk = Walk::new(self, &weights);
        let Some(node) = self.node(node_id) else {
            return 0;
        };
        walk.longest(&node.id)
            - weights
                .get(node.id.as_str())
                .copied()
                .flatten()
                .unwrap_or(0)
    }

    /// Days of each task and call task; `None` where not known.
    fn weights(&self, called: impl Fn(&Call) -> Option<u32>) -> HashMap<&str, Option<u32>> {
        self.nodes
            .iter()
            .filter_map(|node| match node.kind {
                NodeKind::UserTask => Some((node.id.as_str(), node.duration)),
                NodeKind::Call => Some((node.id.as_str(), node.call.as_ref().and_then(&called))),
                _ => None,
            })
            .collect()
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
    fn new(model: &'a ProcessModel, weights: &'a HashMap<&'a str, Option<u32>>) -> Self {
        Self {
            model,
            weights,
            longest: HashMap::new(),
            on_path: HashSet::new(),
        }
    }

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
