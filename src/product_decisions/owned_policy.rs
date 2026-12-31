//! Closed whole-obligation ownership. These interval calculations never mint
//! source, replay, graph, or publication authority by themselves.
use super::*;
type Intervals = Vec<(i64, i64)>;

fn push_range(
    out: &mut Intervals,
    lo: i64,
    hi: i64,
    charge: &mut dyn FnMut(u64) -> Result<()>,
) -> Result<()> {
    if lo <= hi {
        charge(1)?;
        out.push((lo, hi));
    }
    Ok(())
}
fn union(
    a: Intervals,
    b: Intervals,
    charge: &mut dyn FnMut(u64) -> Result<()>,
) -> Result<Intervals> {
    let mut result: Intervals = vec![];
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        charge(1)?;
        let next = if j == b.len() || (i < a.len() && a[i].0 <= b[j].0) {
            let value = a[i];
            i += 1;
            value
        } else {
            let value = b[j];
            j += 1;
            value
        };
        if let Some(last) = result.last_mut() {
            // Endpoints are in [0, MAX_COLLECTION], so adjacency cannot overflow.
            if next.0 <= last.1 + 1 {
                last.1 = last.1.max(next.1);
                continue;
            }
        }
        push_range(&mut result, next.0, next.1, charge)?;
    }
    Ok(result)
}
fn intersect(
    a: Intervals,
    b: Intervals,
    charge: &mut dyn FnMut(u64) -> Result<()>,
) -> Result<Intervals> {
    let mut result = vec![];
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        charge(1)?;
        push_range(&mut result, a[i].0.max(b[j].0), a[i].1.min(b[j].1), charge)?;
        if a[i].1 < b[j].1 {
            i += 1;
        } else {
            j += 1;
        }
    }
    Ok(result)
}
fn complement(
    values: Intervals,
    cap: i64,
    charge: &mut dyn FnMut(u64) -> Result<()>,
) -> Result<Intervals> {
    let mut result = vec![];
    let mut start = 0;
    for (lo, hi) in values {
        charge(1)?;
        push_range(&mut result, start, lo - 1, charge)?;
        start = hi + 1;
    }
    push_range(&mut result, start, cap, charge)?;
    Ok(result)
}

/// The caller's qualifier is a read of an already source-proved surface, never
/// an allowlist of projection names. Every atom is qualified, including leaves
/// that ordinary Boolean evaluation could short-circuit.
fn predicate_intervals(
    predicate: &PropertyPredicate,
    qualify: &mut dyn FnMut(&str, &str) -> Result<i64>,
    charge: &mut dyn FnMut(u64) -> Result<()>,
) -> Result<(Id, Id, Intervals)> {
    fn walk(
        predicate: &PropertyPredicate,
        key: &mut Option<(Id, Id, i64)>,
        qualify: &mut dyn FnMut(&str, &str) -> Result<i64>,
        charge: &mut dyn FnMut(u64) -> Result<()>,
        depth: usize,
        nodes: &mut usize,
    ) -> Result<Intervals> {
        charge(1)?;
        *nodes = nodes
            .checked_add(1)
            .ok_or_else(|| invalid("policy predicate node overflow"))?;
        if depth > MAX_EXPR_DEPTH || *nodes > MAX_AST_NODES {
            return Err(invalid("policy predicate exceeds bounded grammar"));
        }
        match predicate {
            PropertyPredicate::Equal { left, right } | PropertyPredicate::Less { left, right } => {
                charge(2)?;
                let (point, observable, literal, reversed) = match (left, right) {
                    (
                        PropertyTerm::Observed {
                            point,
                            observable,
                            value_type: Type::Integer,
                        },
                        PropertyTerm::Literal {
                            value_type: Type::Integer,
                            value: DataValue::Integer { value },
                        },
                    ) => (point, observable, *value, false),
                    (
                        PropertyTerm::Literal {
                            value_type: Type::Integer,
                            value: DataValue::Integer { value },
                        },
                        PropertyTerm::Observed {
                            point,
                            observable,
                            value_type: Type::Integer,
                        },
                    ) => (point, observable, *value, true),
                    _ => return Err(invalid(
                        "owned retirement needs a direct integer policy count and integer literal",
                    )),
                };
                let cap = qualify(point, observable)?;
                if cap <= 0 || cap > MAX_COLLECTION as i64 {
                    return Err(invalid(
                        "owned policy count has no proved nonempty finite domain",
                    ));
                }
                if let Some((prior_point, prior_observable, prior_cap)) = key {
                    if prior_point != point || prior_observable != observable || *prior_cap != cap {
                        return Err(invalid(
                            "one policy property mixes source, point or counter",
                        ));
                    }
                } else {
                    charge((point.len() + observable.len()) as u64)?;
                    *key = Some((point.clone(), observable.clone(), cap));
                }
                let mut result = vec![];
                if matches!(predicate, PropertyPredicate::Equal { .. }) {
                    if 0 <= literal && literal <= cap {
                        push_range(&mut result, literal, literal, charge)?;
                    }
                } else if reversed {
                    if literal < 0 {
                        push_range(&mut result, 0, cap, charge)?;
                    } else if literal < cap {
                        push_range(&mut result, literal + 1, cap, charge)?;
                    }
                } else if literal > cap {
                    push_range(&mut result, 0, cap, charge)?;
                } else if literal > 0 {
                    push_range(&mut result, 0, literal - 1, charge)?;
                }
                Ok(result)
            }
            PropertyPredicate::And { values } | PropertyPredicate::Or { values } => {
                if values.is_empty() {
                    return Err(invalid("empty policy Boolean combination"));
                }
                let mut result = None;
                for value in values {
                    charge(1)?;
                    let next = walk(value, key, qualify, charge, depth + 1, nodes)?;
                    result = Some(match result {
                        None => next,
                        Some(prior) if matches!(predicate, PropertyPredicate::And { .. }) => {
                            intersect(prior, next, charge)?
                        }
                        Some(prior) => union(prior, next, charge)?,
                    });
                }
                Ok(result.expect("nonempty combination checked"))
            }
            PropertyPredicate::Not { value } => {
                let inner = walk(value, key, qualify, charge, depth + 1, nodes)?;
                let cap = key
                    .as_ref()
                    .ok_or_else(|| invalid("policy predicate has no counter"))?
                    .2;
                complement(inner, cap, charge)
            }
        }
    }
    let mut key = None;
    let intervals = walk(predicate, &mut key, qualify, charge, 0, &mut 0)?;
    let (point, observable, cap) =
        key.ok_or_else(|| invalid("policy predicate has no owned counter"))?;
    if intervals.is_empty() || intervals == [(0, cap)] {
        return Err(invalid(
            "owned policy predicate is empty or tautological over its proved domain",
        ));
    }
    Ok((point, observable, intervals))
}

#[cfg(test)]
#[path = "owned_policy_predicate_tests.rs"]
mod predicate_tests;

pub(super) fn retirement_ids(current: &ProjectSnapshot, layer: &Digest) -> Result<Vec<Id>> {
    let state = current.owned_scope()?;
    let original = state
        .layers
        .get(layer)
        .ok_or_else(|| invalid("unknown original owned layer"))?;
    let adoption = current
        .adoptions
        .iter()
        .find(|a| a.plan.id == original.operation)
        .ok_or_else(|| invalid("original owned adoption missing"))?;
    let receipt = state
        .adoptions
        .iter()
        .find(|a| a.revision == adoption.revision)
        .ok_or_else(|| invalid("original owned decision receipt missing"))?;
    let mut ids = vec![];
    for id in &receipt.decisions {
        let decision = current
            .decisions
            .decisions
            .iter()
            .find(|d| &d.id == id)
            .ok_or_else(|| invalid("receipt-linked owned decision missing"))?;
        if decision.status == DecisionStatus::Active {
            ids.push(id.clone());
        }
    }
    ids.sort();
    if ids.windows(2).any(|p| p[0] == p[1]) {
        return Err(invalid("duplicate owned retirement"));
    }
    Ok(ids)
}
pub(super) fn withdrawal_graph(
    current: &ProjectSnapshot,
    ids: &[Id],
    operation: &str,
) -> Result<DecisionGraph> {
    let mut next = current.decisions.clone();
    for id in ids {
        let decision = next
            .decisions
            .iter_mut()
            .find(|d| &d.id == id && d.status == DecisionStatus::Active)
            .ok_or_else(|| invalid("owned withdrawal requires exact active IDs"))?;
        decision.status = DecisionStatus::Withdrawn {
            adoption: operation.into(),
        };
        decision.revision = decision
            .revision
            .checked_add(1)
            .ok_or_else(|| invalid("decision revision overflow"))?;
    }
    if !ids.is_empty() {
        next.revision = next
            .revision
            .checked_add(1)
            .ok_or_else(|| invalid("decision graph revision overflow"))?;
    }
    next.validate()?;
    Ok(next)
}
macro_rules! check_decision_body {
    ($check:ident, $decision:ident, $scenes:ident, $scene:ident, $surface:expr) => {{
    use crate::product_store::scope::{transition_layer, transition_policy_scope};
    let execution = $check.execution()?;
    $check.charge(1)?;
    $decision.validate()?;
    if validate_scene_bindings($decision, $scenes)? != IntentionBinding::PropertiesOnly
        || $decision.scope != transition_policy_scope(execution)?
        || $decision.obligations.is_empty()
    {
        return Err(DecisionError::Unverified(
            "owned retirement requires the complete original PropertiesOnly obligation".into(),
        ));
    }
    let ids = $scenes
        .iter()
        .map(|s| s.scenario.identity())
        .collect::<std::result::Result<Vec<_>, _>>()?;
    if ids != $decision.scenarios {
        return Err(invalid("owned retirement scene identities changed"));
    }
    let mut surfaces: Vec<(
        &CapturedProgram,
        crate::product_store::scope::VerifiedOwnedPolicySurface,
    )> = vec![];
    for $scene in $scenes {
        $check.charge(1)?;
        $scene.validate()?;
        let mut found = None;
        for (index, (source, _)) in surfaces.iter().enumerate() {
            $check.charge(1)?;
            if *source == &$scene.program {
                found = Some(index);
                break;
            }
        }
        let index = if let Some(index) = found {
            index
        } else {
            let surface = $surface;
            $check.charge(1)?;
            surfaces.push((&$scene.program, surface));
            surfaces.len() - 1
        };
        let surface = &surfaces[index].1;
        surface.validate_frame(&$scene.scenario.seed)?;
        if surface.original_layer() != transition_layer(execution)
            || surface.source() != &canonical_digest(IdentityDomain::Source, &$scene.program)?
        {
            return Err(invalid(
                "owned policy surface belongs to another producer or layer",
            ));
        }
        for property in &$decision.obligations {
            $check.charge(1)?;
            property.validate()?;
            let mut qualify = |point: &str, observable: &str| -> Result<i64> {
                let cap = surface.qualify_observable(observable).ok_or_else(|| {
                    DecisionError::Unverified(
                        "whole obligation contains an unowned observed surface".into(),
                    )
                })?;
                let observation = $scene
                    .evidence
                    .observations
                    .iter()
                    .find(|o| o.point == point)
                    .ok_or_else(|| invalid("owned policy point is absent from its actual scene"))?;
                if observation.value_types.get(observable) != Some(&Type::Integer)
                    || !matches!(observation.values.get(observable),Some(DataValue::Integer { value }) if *value>=0 && *value<=cap)
                {
                    return Err(invalid(
                        "owned policy actual observation type or finite domain differs",
                    ));
                }
                Ok(cap)
            };
            predicate_intervals(&property.predicate, &mut qualify, &mut |units| {
                $check.charge(units).map_err(DecisionError::from)
            })?;
            if property.evaluate(&$scene.evidence.observations) != Some(true) {
                return Err(DecisionError::Unverified(
                    "owned policy predicate is not satisfied by its actual accepted scene".into(),
                ));
            }
        }
    }
    Ok(())
    }};
}
pub(super) fn check_decision(
    check: &mut crate::product_store::scope::OwnedPolicyCheck<'_>,
    decision: &ScopedDecision,
    scenes: &[AcceptedScene],
) -> Result<()> {
    check_decision_body!(check, decision, scenes, scene, check.surface(&scene.program)?)
}
macro_rules! check_withdrawal_body {
    ($archive:ident, $check:ident, $decision:ident, $scenes:ident, [$($decision_call:tt)*]) => {{
    let execution = $check.execution()?;
    let current = execution.current();
    let ids = retirement_ids(
        current,
        crate::product_store::scope::transition_layer(execution),
    )?;
    for id in &ids {
        $check.charge(1)?;
        let $decision = current
            .decisions
            .decisions
            .iter()
            .find(|d| &d.id == id)
            .ok_or_else(|| invalid("owned retirement decision missing"))?;
        let $scenes = $archive.load_for_snapshot(current, &$decision.witness)?;
        $($decision_call)*
    }
    Ok(ids)
    }};
}
pub(super) fn check_withdrawal(
    archive: &IntentArchive,
    check: &mut crate::product_store::scope::OwnedPolicyCheck<'_>,
) -> Result<Vec<Id>> {
    check_withdrawal_body!(archive, check, decision, scenes, [check_decision(check, decision, &scenes)?;])
}

use crate::product_store::scope::{PolicyFrameRecorder, OwnedPolicyCheck,
    SurfaceRecordCall, SurfaceConsumeCall, POLICY_FRAME_RECORD_PAYMENT, POLICY_FRAME_CONSUME_PAYMENT};
use std::mem::size_of;
pub(super) struct RecordDecisionCall<'a, 'gate> {
    pub(super) check: &'a mut OwnedPolicyCheck<'gate>,
    pub(super) recorder: &'a mut PolicyFrameRecorder<'gate>,
    pub(super) decision: &'a ScopedDecision,
    pub(super) scenes: &'a [AcceptedScene],
}
pub(super) struct ReceiptDecisionCall<'a, 'gate, 'record> {
    pub(super) check: &'a mut OwnedPolicyCheck<'gate>,
    pub(super) recorder: &'a PolicyFrameRecorder<'record>,
    pub(super) decision: &'a ScopedDecision,
    pub(super) scenes: &'a [AcceptedScene],
}
pub(super) const POLICY_FRAME_DECISION_RECORD_PAYMENT: u64 = super::bundle::archive_payment(64, [
    (size_of::<RecordDecisionCall<'_, '_>>(), 4),
    (size_of::<&mut OwnedPolicyCheck<'_>>(), 8),
    (size_of::<&mut PolicyFrameRecorder<'_>>(), 8),
    (size_of::<&ScopedDecision>(), 8),
    (size_of::<&[AcceptedScene]>(), 8),
    (size_of::<Result<()>>(), 8),
    (size_of::<std::result::Result<(), StoreError>>(), 4),
]);
pub(super) const POLICY_FRAME_DECISION_CONSUME_PAYMENT: u64 = super::bundle::archive_payment(64, [
    (size_of::<ReceiptDecisionCall<'_, '_, '_>>(), 4),
    (size_of::<&mut OwnedPolicyCheck<'_>>(), 8),
    (size_of::<&PolicyFrameRecorder<'_>>(), 8),
    (size_of::<&ScopedDecision>(), 8),
    (size_of::<&[AcceptedScene]>(), 8),
    (size_of::<Result<()>>(), 8),
    (size_of::<std::result::Result<(), StoreError>>(), 4),
]);
impl RecordDecisionCall<'_, '_> {
    pub(super) fn run(self) -> Result<()> {
        let Self { check, recorder, decision, scenes } = self;
        check_decision_body!(check, decision, scenes, scene, {
            check.charge(POLICY_FRAME_RECORD_PAYMENT)?;
            SurfaceRecordCall { check, recorder, source: &scene.program }.run()?
        })
    }
}
impl ReceiptDecisionCall<'_, '_, '_> {
    pub(super) fn run(self) -> Result<()> {
        let Self { check, recorder, decision, scenes } = self;
        check_decision_body!(check, decision, scenes, scene, {
            check.charge(POLICY_FRAME_CONSUME_PAYMENT)?;
            SurfaceConsumeCall { check, recorder, source: &scene.program }.run()?
        })
    }
}
pub(super) fn check_withdrawal_recorded<'gate>(
    archive: &IntentArchive, check: &mut OwnedPolicyCheck<'gate>,
    recorder: &mut PolicyFrameRecorder<'gate>,
) -> Result<Vec<Id>> {
    check_withdrawal_body!(archive, check, decision, scenes, [
        check.charge(POLICY_FRAME_DECISION_RECORD_PAYMENT)?;
        RecordDecisionCall { check, recorder, decision, scenes: &scenes }.run()?;
    ])
}

#[cfg(test)]
#[path = "owned_policy_registry_controls.rs"]
mod registry_controls;

// Separately selected ordinary path. No withdrawal frame receipt is accepted.
pub(super) struct InitialDecisionCall<'call, 'gate, 'loan> {
    pub(super) check: &'call mut OwnedPolicyCheck<'gate>,
    pub(super) loan: &'call crate::product_store::scope::HistoricalInitialLoan<'loan>,
    pub(super) decision: &'call ScopedDecision,
    pub(super) scenes: &'call [AcceptedScene],
}
// Complete producing fixed slots: 33; direct activation/control sites: 12.
pub(super) const HISTORICAL_INITIAL_DECISION_PAYMENT: u64 = super::bundle::archive_payment(768, [
        (size_of::<&[crate::product_decisions::replay::AcceptedScene]>(), 16),
        (size_of::<&mut crate::product_store::scope::OwnedPolicyCheck<'_>>(), 12),
        (size_of::<&crate::product_contract::ScopedDecision>(), 8),
        (size_of::<&crate::product_store::scope::HistoricalInitialLoan<'_>>(), 8),
        (size_of::<&std::ops::Range<usize>>(), 4),
        (size_of::<&std::vec::Vec<crate::product_decisions::replay::AcceptedScene>>(), 4),
        (size_of::<()>(), 20),
        (size_of::<isize>(), 8),
        (size_of::<crate::product_decisions::owned_policy::InitialDecisionCall<'_, '_, '_>>(), 8),
        (size_of::<std::ops::ControlFlow<std::result::Result<std::convert::Infallible, crate::product_decisions::DecisionError>>>(), 4),
        (size_of::<std::ops::ControlFlow<std::result::Result<std::convert::Infallible, crate::product_store::StoreError>>>(), 4),
        (size_of::<std::ops::Range<usize>>(), 4),
        (size_of::<std::result::Result<(), crate::product_decisions::DecisionError>>(), 8),
        (size_of::<std::result::Result<(), crate::product_store::StoreError>>(), 4),
        (size_of::<std::result::Result<std::convert::Infallible, crate::product_decisions::DecisionError>>(), 8),
        (size_of::<std::result::Result<std::convert::Infallible, crate::product_store::StoreError>>(), 8),
        (size_of::<u64>(), 4),
    ]);
impl InitialDecisionCall<'_, '_, '_> {
    pub(super) fn run(self) -> Result<()> {
        let Self { check, loan, decision, scenes } = self;
        check_decision_body!(check, decision, scenes, scene, {
            check.charge(crate::product_store::scope::HISTORICAL_INITIAL_SURFACE_PAYMENT)?;
            check.surface_with_initial_loan(loan, &scene.program)?
        })
    }
}

#[cfg(all(test, target_pointer_width = "64"))]
const _: [(); 7264] = [(); HISTORICAL_INITIAL_DECISION_PAYMENT as usize];
