// Copyright (c) 2026 the Sarita project authors

//! How an [`super::ExploringOracle`] steers a decision, by mode.

use super::counterexample::{Deviation, ExploredChoice};
use crate::choice::{ChoiceError, ChoiceKind, ChoicePoint};
use crate::choice_log::ChoiceLog;
use sarita_core::algorithms::Xoshiro256StarStar;
use std::collections::{BTreeMap, BTreeSet};

/// Forced outcomes keyed by `(point, occurrence of that point in the run)`.
pub type KeyedOutcomes = BTreeMap<(ChoicePoint, usize), usize>;

#[derive(Debug, Clone)]
pub(super) enum Mode {
    /// Deviations by choice index; every choice up to the last one must repeat `expected` (the parent run).
    Scheduled {
        deviations: BTreeMap<usize, Deviation>,
        expected: Vec<ExploredChoice>,
    },
    /// Outcomes by `(point, occurrence)`; no checks.
    Keyed {
        forced: KeyedOutcomes,
        occurrences: BTreeMap<ChoicePoint, usize>,
    },
    /// Each choice deviates with `probability` to a uniformly chosen other outcome, decided by `flips`.
    Random {
        flips: Xoshiro256StarStar,
        probability: f64,
        kinds: Option<BTreeSet<ChoiceKind>>,
    },
    /// Outcomes from a log, whose points must match.
    Replay { log: ChoiceLog },
}

impl Mode {
    /// The outcome of choice `index` at `point`, whose natural outcome is `natural`, in this mode.
    pub(super) fn steer(
        &mut self,
        index: usize,
        point: &ChoicePoint,
        natural: usize,
    ) -> Result<usize, ChoiceError> {
        let diverged = |detail: String| ChoiceError::ScheduleDiverged { index, detail };
        match self {
            Self::Scheduled {
                deviations,
                expected,
            } => {
                let differs =
                    |parent: &&ExploredChoice| parent.point != *point || parent.natural != natural;
                if let Some(parent) = expected.get(index).filter(differs) {
                    return Err(diverged(format!(
                        "expected {:?} '{}' (natural {}), got {:?} '{}' (natural {natural})",
                        parent.point.kind,
                        parent.point.site,
                        parent.natural,
                        point.kind,
                        point.site
                    )));
                }
                match deviations.get(&index) {
                    Some(deviation) if deviation.point != *point => Err(diverged(format!(
                        "deviation at '{}' met '{}'",
                        deviation.point.site, point.site
                    ))),
                    Some(deviation) => Ok(deviation.outcome),
                    None => Ok(natural),
                }
            }
            Self::Keyed {
                forced,
                occurrences,
            } => {
                let seen = occurrences.entry(point.clone()).or_insert(0);
                let occurrence = *seen;
                *seen += 1;
                Ok(forced
                    .get(&(point.clone(), occurrence))
                    .copied()
                    .unwrap_or(natural))
            }
            Self::Random {
                flips,
                probability,
                kinds,
            } => {
                let eligible = kinds.as_ref().is_none_or(|k| k.contains(&point.kind));
                if !eligible || flips.next_f64() >= *probability {
                    return Ok(natural);
                }
                Ok(other_outcome(natural, point.arity, flips.next_u64()))
            }
            Self::Replay { log } => {
                let entry = log
                    .entries
                    .get(index)
                    .ok_or(ChoiceError::LogExhausted { index })?;
                if entry.point != *point {
                    return Err(ChoiceError::ReplayDiverged {
                        index,
                        expected: Box::new(entry.point.clone()),
                        actual: Box::new(point.clone()),
                    });
                }
                Ok(entry.outcome)
            }
        }
    }
}

/// The outcome `1 + draw % (arity − 1)` places after `natural`, wrapping: uniform over the other outcomes.
/// `arity` is at least 2 (checked by the caller); no step can overflow.
fn other_outcome(natural: usize, arity: usize, draw: u64) -> usize {
    let others = arity.saturating_sub(1).max(1);
    let offset = usize::try_from(draw % u64::try_from(others).unwrap_or(u64::MAX)).unwrap_or(0) + 1;
    let room = arity.saturating_sub(natural);
    if offset < room {
        natural + offset
    } else {
        offset - room
    }
}
