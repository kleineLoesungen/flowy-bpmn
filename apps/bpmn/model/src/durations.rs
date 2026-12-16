//! Durations in working days (ADR 22, issues #82 and #151): how long a
//! person has for a task, and how long a flow takes at most, its throughput
//! time. A task's duration is quarters of a working day or whole working
//! hours; ways are added up in working minutes, with the length of a working
//! day the admins set.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::call::Call;
use crate::{NodeKind, ProcessModel};

/// Longest duration a task may get: about a year of working days.
pub const MAX_DAYS: u32 = 260;
/// Longest duration in hours a task may get: a year of eight-hour days.
pub const MAX_HOURS: u32 = 2080;
/// A working day of 8 hours, while the admins set none (issue #151).
pub const DEFAULT_DAY_MINUTES: u32 = 8 * 60;

/// How long a person has for a task, from `flowy:duration`: working days as
/// a number (`2`, `1.5`, `0.25`) or whole working hours as an ISO 8601
/// duration (`PT4H`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Duration {
    /// Quarters of a working day, 1 to `4 * MAX_DAYS`.
    Quarters(u32),
    /// Whole working hours, 1 to `MAX_HOURS`.
    Hours(u32),
}

impl Duration {
    /// Reads `flowy:duration`; `None` for anything else.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim();
        if let Some(hours) = value
            .strip_prefix("PT")
            .and_then(|rest| rest.strip_suffix('H'))
        {
            let hours = hours.parse::<u32>().ok()?;
            return (1..=MAX_HOURS)
                .contains(&hours)
                .then_some(Self::Hours(hours));
        }
        if !value
            .chars()
            .all(|char| char.is_ascii_digit() || char == '.')
        {
            return None;
        }
        let quarters = value.parse::<f64>().ok()? * 4.0;
        let whole = quarters.round();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        // checked to lie in 1..=1040
        ((quarters - whole).abs() < 1e-9 && (1.0..=f64::from(4 * MAX_DAYS)).contains(&whole))
            .then_some(Self::Quarters(whole as u32))
    }

    /// How it is written: `1.5` working days or `PT4H`.
    #[must_use]
    pub fn attribute(self) -> String {
        match self {
            Self::Quarters(quarters) => format_days(f64::from(quarters) / 4.0),
            Self::Hours(hours) => format!("PT{hours}H"),
        }
    }

    /// Working minutes, with a working day of `day_minutes`.
    #[must_use]
    pub fn minutes(self, day_minutes: u32) -> u32 {
        match self {
            Self::Quarters(quarters) => {
                u32::try_from(u64::from(quarters) * u64::from(day_minutes) / 4).unwrap_or(u32::MAX)
            }
            Self::Hours(hours) => hours * 60,
        }
    }

    /// Working days, with a working day of `day_minutes`.
    #[must_use]
    pub fn days(self, day_minutes: u32) -> f64 {
        days_of(self.minutes(day_minutes), day_minutes)
    }
}

/// Whole working days until something of `days` is due: rounded up, at least one (issue #151).
#[must_use]
pub fn due_days(days: f64) -> u32 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    // durations are small and positive
    let whole = days.max(0.0).ceil() as u32;
    whole.max(1)
}

/// Minutes as working days, to a hundredth.
#[must_use]
pub fn days_of(minutes: u32, day_minutes: u32) -> f64 {
    let days = f64::from(minutes) / f64::from(day_minutes.max(1));
    (days * 100.0).round() / 100.0
}

/// Days as written in BPMN: without a trailing `.0` or zeros.
fn format_days(days: f64) -> String {
    let text = format!("{days:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// The longest way through a flow in working days.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Throughput {
    /// Working days, to a hundredth; whole days before issue #151.
    pub days: f64,
    /// Tasks and call tasks whose days are not known; they count as none.
    pub without: u32,
}

impl ProcessModel {
    /// The longest way from the start in working days: after a choice the
    /// longer branch counts, of parallel branches the longest, and a way back
    /// is walked once. A task counts with its duration, a call task with the
    /// working days `called` says the flow it starts takes (that flow's
    /// throughput, not set by hand). Hours become days with a working day of
    /// `day_minutes`. `None` while no task has a duration.
    #[must_use]
    pub fn throughput(
        &self,
        called: impl Fn(&Call) -> Option<f64>,
        day_minutes: u32,
    ) -> Option<Throughput> {
        let weights = self.weights(called, day_minutes);
        if weights.values().all(Option::is_none) {
            return None;
        }
        let minutes = Walk::new(self, &weights).longest(&self.start_event().id);
        let without = weights.values().filter(|minutes| minutes.is_none()).count();
        Some(Throughput {
            days: days_of(minutes, day_minutes),
            without: u32::try_from(without).unwrap_or(u32::MAX),
        })
    }

    /// Working days the longest way after `node_id` takes, without the node
    /// itself: what is left once that task is done, to estimate the end of an
    /// instance (ADR 22). Call tasks count as `called` says.
    #[must_use]
    pub fn days_after(
        &self,
        node_id: &str,
        called: impl Fn(&Call) -> Option<f64>,
        day_minutes: u32,
    ) -> f64 {
        let weights = self.weights(called, day_minutes);
        let mut walk = Walk::new(self, &weights);
        let Some(node) = self.node(node_id) else {
            return 0.0;
        };
        let own = weights
            .get(node.id.as_str())
            .copied()
            .flatten()
            .unwrap_or(0);
        days_of(walk.longest(&node.id) - own, day_minutes)
    }

    /// Working minutes of each task and call task; `None` where not known.
    fn weights(
        &self,
        called: impl Fn(&Call) -> Option<f64>,
        day_minutes: u32,
    ) -> HashMap<&str, Option<u32>> {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        // throughputs are small and positive
        let minutes = |days: f64| (days.max(0.0) * f64::from(day_minutes)).round() as u32;
        self.nodes
            .iter()
            .filter_map(|node| match node.kind {
                NodeKind::UserTask => Some((
                    node.id.as_str(),
                    node.duration.map(|duration| duration.minutes(day_minutes)),
                )),
                NodeKind::Call => Some((
                    node.id.as_str(),
                    node.call.as_ref().and_then(&called).map(minutes),
                )),
                _ => None,
            })
            .collect()
    }
}

/// A depth-first walk that remembers the longest way on from each node, in minutes.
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
        if let Some(minutes) = self.longest.get(id) {
            return *minutes;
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
        let minutes = self.weights.get(id).copied().flatten().unwrap_or(0) + next;
        self.longest.insert(id, minutes);
        minutes
    }
}
