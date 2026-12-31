//! Trusted host acceptance controller. Replay evidence and explicit UI assent
//! are separate capabilities; neither a DTO nor a Boolean can mint acceptance.
use super::common_fact_admission::{
    authenticate, refuse, request_identity, AdmissionResult, ProofMeter,
};
use super::*;
use crate::product_runtime::{LocalRuntime, ProjectionValidation};
use serde::{Deserialize, Serialize};
use std::sync::{atomic::AtomicBool, Arc};
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LifecycleWitness {
    pub side: OwnedSourceSide,
    pub scenario: ScenarioSpec,
    pub completed: RecordRef,
    pub unfinished: RecordRef,
}
// A successful mint temporarily owns the live meter. Never propagate a
// runtime/limit error until that meter has been returned to its caller.
pub(super) fn replay_with_lifecycle_admission(
    admission: Box<super::owned_replay::OwnedRunAdmission>,
    runtime: &LocalRuntime,
    program: &CapturedProgram,
    scenario: &ScenarioSpec,
    graph: &DecisionGraph,
    meter: &mut ProofMeter,
) -> AdmissionResult<RunEvidence> {
    let replayed = (|| -> AdmissionResult<RunEvidence> {
        let limits = admission.meter.lock().map_err(|_| refuse("lifecycle", "replay meter poisoned"))?.runtime()?;
        Ok(runtime.replay_admitted(
            program, scenario, graph, limits, "lifecycle-support", Some(admission.as_ref()),
        )?)
    })();
    match admission.meter.into_inner() {
        Ok(restored) => *meter = restored,
        Err(poisoned) => {
            *meter = poisoned.into_inner();
            #[cfg(test)]
            crate::product_alloc::observe_restored_arena_cursor_for_test(&meter.registry_allocations);
            #[cfg(test)]
            crate::product_alloc::observe_restored_arena_cursor_for_test(&meter.recipe_allocations);
            #[cfg(test)]
            crate::product_alloc::observe_restored_arena_cursor_for_test(&meter.initialization_allocations);
            #[cfg(test)]
            crate::product_alloc::observe_restored_arena_cursor_for_test(&meter.epoch_allocations);
            #[cfg(test)]
            crate::product_alloc::observe_restored_arena_cursor_for_test(&meter.manifest_allocations);
            return Err(refuse("lifecycle", "replay meter poisoned"));
        }
    }
    #[cfg(test)]
    crate::product_alloc::observe_restored_arena_cursor_for_test(&meter.registry_allocations);
    #[cfg(test)]
    crate::product_alloc::observe_restored_arena_cursor_for_test(&meter.recipe_allocations);
    #[cfg(test)]
    crate::product_alloc::observe_restored_arena_cursor_for_test(&meter.initialization_allocations);
    #[cfg(test)]
    crate::product_alloc::observe_restored_arena_cursor_for_test(&meter.epoch_allocations);
    #[cfg(test)]
    crate::product_alloc::observe_restored_arena_cursor_for_test(&meter.manifest_allocations);
    replayed
}
#[derive(Clone)]
struct Disclosure {
    snapshot: Digest,
    request: Digest,
    before: CapturedProgram,
    after: CapturedProgram,
    witnesses: Vec<LifecycleWitness>,
    evidence: Vec<RunEvidence>,
    identity: Digest,
}
/// Opaque in-memory host event; no deserialization or caller-selected acceptance.
pub struct AcceptedPreviewLifecycle {
    disclosure: Disclosure,
    event: Digest,
    origin: OwnedAcceptanceOriginV2,
}
impl AcceptedPreviewLifecycle {
    pub(super) fn identity(&self) -> &Digest {
        &self.event
    }
    pub(super) fn copy_internal(&self) -> Self {
        Self {
            disclosure: self.disclosure.clone(),
            event: self.event.clone(),
            origin: self.origin.clone(),
        }
    }
    pub(super) fn verify(
        &self,
        snapshot: &ProjectSnapshot,
        candidate: &CapturedProgram,
        request: &OwnedPreviewRequest,
        meter: &mut ProofMeter,
    ) -> AdmissionResult<()> {
        self.verify_profiled(snapshot, candidate, request, meter, None)
    }
    // Six copied reference roles, two return-place/status words and two
    // alignment/cleanup words; prepay on None and stale-refusal paths too.
    pub(super) const PROFILE_VERIFY_FRAME: u64 = 4 * (6 * std::mem::size_of::<&()>()
        + 4 * std::mem::size_of::<usize>()) as u64 + 64;
    pub(super) fn verify_profiled(
        &self,
        snapshot: &ProjectSnapshot,
        candidate: &CapturedProgram,
        request: &OwnedPreviewRequest,
        meter: &mut ProofMeter,
        profile: Option<&mut super::common_fact_admission::InitialLimitsProfile>,
    ) -> AdmissionResult<()> {
        meter.charge(Self::PROFILE_VERIFY_FRAME)?;
        if self.disclosure.snapshot != canonical_digest(IdentityDomain::Data, snapshot)?
            || self.disclosure.request != request_identity(request)?
            || self.disclosure.before != *snapshot.program()?
            || self.disclosure.after != *candidate
        {
            return Err(refuse(
                "lifecycle acceptance",
                "stale source, snapshot, policy, meaning or decision basis",
            ));
        }
        let evidence = replay(
            snapshot,
            candidate,
            request,
            &self.disclosure.witnesses,
            meter,
            profile,
        )?;
        if evidence != self.disclosure.evidence
            || disclosure_id(
                snapshot,
                candidate,
                request,
                &self.disclosure.witnesses,
                &evidence,
            )? != self.disclosure.identity
        {
            return Err(refuse(
                "lifecycle acceptance",
                "independent supporting scene regeneration differs",
            ));
        }
        Ok(())
    }
}
fn disclosure_id(
    snapshot: &ProjectSnapshot,
    candidate: &CapturedProgram,
    request: &OwnedPreviewRequest,
    witnesses: &[LifecycleWitness],
    evidence: &[RunEvidence],
) -> AdmissionResult<Digest> {
    Ok(canonical_digest(
        IdentityDomain::Evidence,
        &(
            "preview-lifecycle-disclosure/1",
            snapshot,
            candidate,
            request,
            witnesses,
            evidence,
        ),
    )?)
}
fn replay(
    snapshot: &ProjectSnapshot,
    candidate: &CapturedProgram,
    request: &OwnedPreviewRequest,
    witnesses: &[LifecycleWitness],
    meter: &mut ProofMeter,
    mut profile: Option<&mut super::common_fact_admission::InitialLimitsProfile>,
) -> AdmissionResult<Vec<RunEvidence>> {
    // Extra optional-limit owner, tuple-copy/observation scratch, transport and
    // cleanup are prepaid for every route, including an ordinary None profile.
    const PROFILE_ROOT: usize = 4 * (std::mem::size_of::<Option<RuntimeLimits>>()
        + std::mem::size_of::<RuntimeLimits>() + 8 * std::mem::size_of::<usize>()
        + 4 * std::mem::size_of::<Option<&mut super::common_fact_admission::InitialLimitsProfile>>());
    meter.charge(PROFILE_ROOT as u64 + 32)?;
    if witnesses.len() != 2
        || witnesses[0].side != OwnedSourceSide::Before
        || witnesses[1].side != OwnedSourceSide::After
    {
        return Err(refuse(
            "lifecycle witnesses",
            "exact before and after supporting scenes required",
        ));
    }
    let runtime = LocalRuntime::with_cancellation(meter.cancelled());
    let active_program = snapshot.program()?;
    let committed_owned = matches!(&snapshot.scope, ScopeEnvelope::OwnedV2(state) if !state.layers.is_empty());
    // Rehearsals alone have no committed producer or protected execution
    // recipe. Their active program must still be ordinary source.
    let owned_context = if committed_owned {
        Some(super::owned_replay::OwnedExecutionContext::for_lifecycle(snapshot, meter)?)
    } else {
        if matches!(&snapshot.scope, ScopeEnvelope::OwnedV2(_)) {
            super::compiler::reject_reserved(&active_program.program)?;
        }
        None
    };
    let mut checks = ProjectionValidation::default();
    let mut result = vec![];
    for witness in witnesses {
        let scenario = &witness.scenario;
        // The bounded first host challenge observes the authenticated current frame.
        // It does not accept caller-authored replacement seeds or transition claims.
        if scenario.seed != snapshot.data
            || scenario.session != snapshot.session
            || scenario.clock_day != snapshot.clock_day
            || scenario.inputs.len() != 1
            || !matches!(&scenario.inputs[0], SemanticInput::Observe { .. })
            || !scenario.validity.is_empty()
        {
            return Err(refuse(
                "lifecycle witness",
                "supporting scene is not the exact current frame/observation",
            ));
        }
        if witness.completed == witness.unfinished
            || [&witness.completed, &witness.unfinished]
                .iter()
                .any(|r| r.entity != request.inventory.sources.root_entity)
        {
            return Err(refuse(
                "lifecycle witness",
                "distinct exact-root completed and unfinished witnesses required",
            ));
        }
        let (program, predicate) = match witness.side {
            OwnedSourceSide::Before => (snapshot.program()?, &request.inventory.lifecycle.before),
            OwnedSourceSide::After => (candidate, &request.inventory.lifecycle.after),
        };
        let use_context = program == active_program || committed_owned;
        let run = if let Some(context) = owned_context.as_ref().filter(|_| use_context) {
            let admission = if program == active_program {
                context.begin_lifecycle_replay(
                    program,
                    scenario,
                    &snapshot.decisions,
                    meter,
                )?
            } else {
                context.begin_append_only_candidate_replay(
                    program,
                    scenario,
                    &snapshot.decisions,
                    request,
                    meter,
                )?
            };
            replay_with_lifecycle_admission(
                admission, &runtime, program, scenario, &snapshot.decisions, meter,
            )?
        } else {
            runtime.replay(
                program,
                scenario,
                &snapshot.decisions,
                meter.runtime()?,
                "lifecycle-support",
            )?
        };
        meter.charge(2)?;
        if let Some(profile) = profile.as_deref_mut() {
            profile.observe(&run.limits, false, meter)?;
        }
        if run.state != EvidenceState::Observed
            || run.observations.len() != 1
            || run.trace.len() != 1
        {
            return Err(refuse(
                "lifecycle witness",
                "concrete LocalRuntime did not complete supporting observation",
            ));
        }
        let data = crate::product_runtime::merged_data(program, &snapshot.data)?;
        for (row, wanted) in [(&witness.completed, true), (&witness.unfinished, false)] {
            if !data
                .records
                .iter()
                .any(|r| r.entity == row.entity && r.id == row.record && !r.archived)
            {
                return Err(refuse("lifecycle witness", "active witness row missing"));
            }
            let limits = meter.runtime()?;
            meter.charge(2)?;
            let completed_limits = if profile.is_some() {
                meter.charge(64)?;
                Some(limits.clone())
            } else { None };
            let actual = runtime.evaluate_record_projection_with(
                &mut checks,
                limits,
                program,
                &data,
                row,
                "record",
                predicate,
                &Type::Boolean,
                snapshot.clock_day,
            )?;
            meter.charge(2)?;
            if let (Some(profile), Some(limits)) = (profile.as_deref_mut(), completed_limits) {
                profile.observe(&limits, false, meter)?;
            }
            if actual != (DataValue::Boolean { value: wanted }) {
                return Err(refuse(
                    "lifecycle witness",
                    "replayed completed/unfinished interpretation disagrees",
                ));
            }
        }
        result.push(run);
        meter.charge(1)?;
    }
    Ok(result)
}
/// Production UI boundary. The challenge owns immutable source/frame evidence;
/// only its rendered explicit acceptance button records the production event.
pub struct LifecycleAcceptanceHost {
    disclosure: Option<Disclosure>,
    request: OwnedPreviewRequest,
}
impl LifecycleAcceptanceHost {
    pub fn prepare(
        store: &ProductStore,
        candidate: &CapturedProgram,
        request: &OwnedPreviewRequest,
        witnesses: &[LifecycleWitness],
        budget: ProofBudget,
        cancelled: Arc<AtomicBool>,
    ) -> AdmissionResult<Self> {
        let mut meter = ProofMeter::new(budget, cancelled)?;
        let snapshot = store.load()?;
        authenticate(&snapshot, candidate, request, &mut meter)?;
        let evidence = replay(&snapshot, candidate, request, witnesses, &mut meter, None)?;
        let identity = disclosure_id(&snapshot, candidate, request, witnesses, &evidence)?;
        Ok(Self {
            disclosure: Some(Disclosure {
                snapshot: request.inventory.snapshot.clone(),
                request: request_identity(request)?,
                before: snapshot.program()?.clone(),
                after: candidate.clone(),
                witnesses: witnesses.to_vec(),
                evidence,
                identity,
            }),
            request: request.clone(),
        })
    }
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        store: &ProductStore,
    ) -> Option<AdmissionResult<AcceptedPreviewLifecycle>> {
        let d = self.disclosure.as_ref()?;
        ui.heading("Completed-history meaning for isolated preview");
        ui.label(&self.request.inventory.lifecycle.meaning);
        ui.label(&self.request.purpose);
        ui.label("This accepts only the disclosed lifecycle interpretation. It does not accept changed outcomes or save/adopt a program.");
        egui::ScrollArea::vertical()
            .max_height(320.0)
            .show(ui, |ui| {
                ui.monospace(format!(
                    "Snapshot: {:?}\nBefore: {:?}\nAfter: {:?}\nChallenge: {:?}",
                    d.snapshot,
                    self.request.inventory.sources.before,
                    self.request.inventory.sources.after,
                    d.identity
                ));
                ui.monospace(serde_json::to_string_pretty(&self.request).unwrap_or_default());
                for (w, e) in d.witnesses.iter().zip(&d.evidence) {
                    ui.monospace(format!(
                        "{:?}: completed {:?}; unfinished {:?}\nScene {:?}",
                        w.side,
                        w.completed,
                        w.unfinished,
                        w.scenario.identity()
                    ));
                    ui.monospace(serde_json::to_string_pretty(&e.observations).unwrap_or_default());
                }
            });
        if ui
            .button("Accept this lifecycle meaning for this preview")
            .clicked()
        {
            return Some(self.record_event(store, "explicit-host-ui"));
        }
        None
    }
    fn record_event(
        &mut self,
        store: &ProductStore,
        origin: &str,
    ) -> AdmissionResult<AcceptedPreviewLifecycle> {
        let d = self
            .disclosure
            .as_ref()
            .ok_or_else(|| refuse("host acceptance", "challenge already consumed"))?;
        if canonical_digest(IdentityDomain::Data, &store.load()?)? != d.snapshot {
            return Err(refuse(
                "host acceptance",
                "current snapshot changed while disclosure was open",
            ));
        }
        let event = canonical_digest(
            IdentityDomain::Evidence,
            &("host-lifecycle-acceptance/1", &d.identity, origin),
        )?;
        Ok(AcceptedPreviewLifecycle {
            disclosure: self.disclosure.take().unwrap(),
            event,
            origin: match origin {
                "explicit-host-ui" => OwnedAcceptanceOriginV2::ExplicitHostUi,
                _ => OwnedAcceptanceOriginV2::SyntheticOperatorFixture,
            },
        })
    }
    /// Tests exercise the same private controller event boundary with explicit
    /// synthetic attribution. This entry does not exist in production builds.
    #[cfg(test)]
    pub fn synthetic_operator_accept_for_test(
        &mut self,
        store: &ProductStore,
    ) -> AdmissionResult<AcceptedPreviewLifecycle> {
        self.record_event(store, "synthetic-operator-fixture")
    }
    #[cfg(test)]
    pub(crate) fn explicit_host_accept_for_test(
        &mut self,
        store: &ProductStore,
    ) -> AdmissionResult<AcceptedPreviewLifecycle> {
        self.record_event(store, "explicit-host-ui")
    }
}

impl AcceptedPreviewLifecycle {
    pub(super) fn recipe(&self) -> OwnedLifecycleV2 {
        OwnedLifecycleV2 {
            version: OWNED_SCOPE_VERSION,
            witnesses: self.disclosure.witnesses.clone(),
            evidence: self.disclosure.evidence.clone(),
            disclosure: self.disclosure.identity.clone(),
            event: self.event.clone(),
            origin: self.origin.clone(),
        }
    }
    /// Only called after the owning retained receipt and historical frame have
    /// been linked. Disk hashes describe history; they do not mint a new UI event.
    pub(super) fn reconstruct(
        snapshot: &ProjectSnapshot,
        candidate: &CapturedProgram,
        request: &OwnedPreviewRequest,
        recipe: &OwnedLifecycleV2,
        meter: &mut ProofMeter,
    ) -> AdmissionResult<Self> {
        if recipe.version != OWNED_SCOPE_VERSION {
            return Err(refuse(
                "lifecycle",
                "unsupported retained acceptance version",
            ));
        }
        let origin = match recipe.origin {
            OwnedAcceptanceOriginV2::ExplicitHostUi => "explicit-host-ui",
            OwnedAcceptanceOriginV2::SyntheticOperatorFixture => "synthetic-operator-fixture",
        };
        let identity = disclosure_id(
            snapshot,
            candidate,
            request,
            &recipe.witnesses,
            &recipe.evidence,
        )?;
        if identity != recipe.disclosure
            || canonical_digest(
                IdentityDomain::Evidence,
                &("host-lifecycle-acceptance/1", &identity, origin),
            )? != recipe.event
        {
            return Err(refuse(
                "lifecycle",
                "retained disclosure/event binding differs",
            ));
        }
        let result = Self {
            disclosure: Disclosure {
                snapshot: canonical_digest(IdentityDomain::Data, snapshot)?,
                request: request_identity(request)?,
                before: snapshot.program()?.clone(),
                after: candidate.clone(),
                witnesses: recipe.witnesses.clone(),
                evidence: recipe.evidence.clone(),
                identity,
            },
            event: recipe.event.clone(),
            origin: recipe.origin.clone(),
        };
        result.verify(snapshot, candidate, request, meter)?;
        Ok(result)
    }
}
