//! Host-owned scoped executable composition and protected completion history.
#[allow(dead_code)]
mod fallible_owned_lifecycle_decode;
mod fallible_owned_lifecycle_acceptance;
#[allow(dead_code)]
mod fallible_owned_basis_layer_decode;
#[allow(dead_code)]
mod fallible_owned_composition_decode;
#[allow(dead_code)]
mod fallible_owned_history_decode;
#[allow(dead_code)]
mod fallible_scope_envelope_decode;
mod fallible_history;
mod fallible_compatibility;
pub(crate) use fallible_compatibility::{report as compatibility_report_fallible, validate_initial_runtime as validate_initial_runtime_fallible, CompatibilityFailure};
mod fallible_replay_registry;
pub(crate) use fallible_replay_registry::{replay_snapshot_fallible, ReplayRegistryError};
mod fallible_replay_context;
mod owned_source_shared;
mod fallible_owned_source_analysis;
pub(crate) mod fallible_common_fact_inventory;
mod fallible_common_fact_rules;
mod fallible_common_fact_schemas;
mod fallible_common_fact_verify;
pub(crate) use fallible_owned_source_analysis::{analyze_owned_sources_fallible, SourceAnalysisFailure};
pub(crate) use fallible_owned_source_decode::decode_owned_source_request as decode_owned_source_request_fallible;
pub(crate) use fallible_owned_source_decode::DecodedOwnedStructuralReport;
pub(crate) use fallible_replay_context::{FallibleScalarReplayContext, ScalarReplayFailure};
mod fallible_scalar_verify;
pub(crate) use fallible_scalar_verify::{validate as validate_scalar_scope_fallible, ScalarValidationFailure};
mod fallible_correspondence;
pub(crate) use fallible_correspondence::{derive as derive_correspondence_fallible, derive_with as derive_correspondence_with_fallible, CorrespondenceFailure, DecodedReplayFrame, DecodedVerifiedCorrespondence};
pub(crate) use fallible_history::{initialize as initialize_scalar_fallible, initialize_frame as initialize_scalar_frame_fallible,
    initialization_receipt as scalar_initialization_receipt, InitializationFailure};
pub(crate) use fallible_scope_envelope_decode::{decode_scope_envelope as decode_scope_envelope_fallible, DecodedScopeEnvelope as FallibleDecodedScopeEnvelope};
pub(crate) use fallible_owned_history_decode::DecodedOwnedScopeStateV2;
pub(crate) use fallible_owned_basis_layer_decode::DecodedOwnedLayerV2;
pub(crate) use fallible_owned_lifecycle_decode::{DecodedOwnedLifecycleV2, DecodedLifecycleWitness};
pub(crate) use fallible_owned_lifecycle_acceptance::{FallibleAcceptedPreviewLifecycle, LifecycleAcceptanceFailure};
pub(crate) use fallible_owned_request_decode::DecodedOwnedPreviewRequest;
pub(crate) use fallible_scalar_decode::{decode_compatibility_report as decode_compatibility_report_fallible, DecodedCompatibilityReport, DecodedSemanticKey};
pub(crate) use fallible_scalar_decode::{
    decode_effect_destination as decode_effect_destination_fallible,
    decode_effect_patch as decode_effect_patch_fallible,
    decode_effect_patch_request as decode_effect_patch_request_fallible,
    decode_scope_slot_mapping as decode_scope_slot_mapping_fallible,
    DecodedCompositionCompilerIdentity, DecodedCompilerKeyIdentity, DecodedCompositionManifest, DecodedEffectPatch, DecodedScopeLayer, DecodedScopeState as FallibleDecodedScopeState,
    DecodedMetadataAddition, DecodedMetadataInitializationReceipt,
    DecodedScopeRequest,
    DecodedScopeCorrespondence,
    DecodedManagedRehearsal,
    ScopePopulationDto,
    EffectDestinationDto, EffectPatchRequestDto,
};
mod owned_wire;
pub use owned_wire::*;
mod owned_choice;
mod owned_transition;
mod owned_continuation;
mod owned_transition_lowering;
mod owned_epoch;
pub use owned_transition::PreparedOwnedTransitionV2;
pub(crate) use owned_transition::{PolicyFrameRecorder, SurfaceRecordCall, SurfaceConsumeCall,
    policy_frame_open_payment, policy_frame_retained_payment, RecordContinuationDispatch, RetainedPolicyDispatch,
    POLICY_FRAME_RECORD_PAYMENT, POLICY_FRAME_CONSUME_PAYMENT,
    check_retained_transition_policies_with_frames, LockedArchivePolicy, check_retained_transition_policies_locked, OwnedPolicyCheck,prepare_owned_evolution, prepare_owned_withdrawal, transition_policy_surface, transition_policy_scope, transition_layer, check_retained_transition_policies};
pub(crate) use owned_continuation::VerifiedOwnedPolicySurface;
pub(crate) use common_fact_admission::ProofMeter;
#[cfg(test)]
pub(crate) use common_fact_admission::adoption_diagnostic;
pub(crate) use owned_persist::VerifiedOwnedTransitionExecution;

/// The callback-scoped view of a complete owned reconstruction. Its token can
/// be retained only by ProductStore's validation cache for the exact immutable
/// pointer, bytes and validation identity that produced it.
pub(crate) struct ValidatedOwnedArchive<'snapshot> {
    snapshot: &'snapshot ProjectSnapshot,
    registry: ValidatedOwnedRegistry,
}

/// Owned snapshot/registry pair retained from one successful validation.
pub(crate) struct ValidatedOwnedSnapshot {
    snapshot: ProjectSnapshot,
    registry: ValidatedOwnedRegistry,
}
impl ValidatedOwnedSnapshot {
    pub(crate) fn snapshot(&self) -> &ProjectSnapshot {
        &self.snapshot
    }
    pub(crate) fn registry(&self) -> &ValidatedOwnedRegistry {
        &self.registry
    }
    pub(crate) fn belongs_to(&self, snapshot: &ProjectSnapshot) -> bool {
        self.snapshot == *snapshot
    }
    pub(crate) fn into_registry(self) -> ValidatedOwnedRegistry {
        self.registry
    }
}

/// Opaque validation result bound to one immutable owned snapshot.
#[derive(Clone)]
pub(crate) struct ValidatedOwnedRegistry(Arc<owned_persist::ReconstructedOwned>);
impl ValidatedOwnedRegistry {
    pub(crate) fn registry(&self) -> Arc<owned_persist::ReconstructedOwned> {
        self.0.clone()
    }
}

// A locked writer can check multiple independent bundles against one immutable
// candidate. Retain only a successful full validation for this callback.
thread_local! {
    static BUNDLE_CHECK: std::cell::RefCell<Option<(usize, Option<ValidatedOwnedSnapshot>)>> =
        const { std::cell::RefCell::new(None) };
}

fn with_bundle_candidate<T>(snapshot: &ProjectSnapshot, run: impl FnOnce() -> T) -> T {
    struct Restore(Option<(usize, Option<ValidatedOwnedSnapshot>)>);
    impl Drop for Restore {
        fn drop(&mut self) {
            BUNDLE_CHECK.with(|slot| slot.replace(self.0.take()));
        }
    }
    let _restore = Restore(BUNDLE_CHECK.with(|slot|
        slot.replace(Some((snapshot as *const _ as usize, None)))));
    run()
}

pub(crate) fn validate_bundle_candidate(snapshot: &ProjectSnapshot) -> Result<Option<ValidatedOwnedArchive<'_>>> {
    let address = snapshot as *const _ as usize;
    let hit = BUNDLE_CHECK.with(|slot| match &*slot.borrow() {
        Some((id, Some(saved))) if *id == address && saved.belongs_to(snapshot) => {
            Some(saved.registry().clone())
        }
        _ => None,
    });
    if let Some(registry) = hit {
        return Ok(Some(validated_archive(snapshot, registry)));
    }
    let archive = snapshot.validate_with_archive()?;
    BUNDLE_CHECK.with(|slot| {
        if let Some((id, saved)) = &mut *slot.borrow_mut() {
            if *id == address {
                *saved = archive.as_ref().map(ValidatedOwnedArchive::retain_snapshot);
            }
        }
    });
    Ok(archive)
}

pub(crate) fn verify_snapshot_with_archive(
    snapshot: &ProjectSnapshot,
) -> Result<Option<ValidatedOwnedArchive<'_>>> {
    verify_snapshot_with_allocations(snapshot, &mut crate::product_alloc::AllocationContext::new())
}

pub(super) fn verify_snapshot_with_allocations<'a>(
    snapshot: &'a ProjectSnapshot,
    allocations: &mut crate::product_alloc::AllocationContext,
) -> Result<Option<ValidatedOwnedArchive<'a>>> {
    verify_snapshot_with_owner_allocations(snapshot, allocations, &mut crate::product_alloc::AllocationContext::new())
}

pub(super) fn verify_snapshot_with_owner_allocations<'a>(
    snapshot: &'a ProjectSnapshot,
    allocations: &mut crate::product_alloc::AllocationContext,
    owner_allocations: &mut crate::product_alloc::AllocationContext,
) -> Result<Option<ValidatedOwnedArchive<'a>>> {
    verify_snapshot_with_heterogeneous_allocations(snapshot, allocations, owner_allocations,
        &mut crate::product_alloc::AllocationContext::new())
}

pub(super) fn verify_snapshot_with_heterogeneous_allocations<'a>(
    snapshot: &'a ProjectSnapshot,
    allocations: &mut crate::product_alloc::AllocationContext,
    owner_allocations: &mut crate::product_alloc::AllocationContext,
    heterogeneous_allocations: &mut crate::product_alloc::AllocationContext,
) -> Result<Option<ValidatedOwnedArchive<'a>>> {
    verify_snapshot_with_registry_allocations(snapshot, allocations, owner_allocations,
        heterogeneous_allocations, &mut crate::product_alloc::AllocationContext::new(), &mut crate::product_alloc::AllocationContext::new(), &mut crate::product_alloc::AllocationContext::new(), &mut crate::product_alloc::AllocationContext::new(), &mut crate::product_alloc::AllocationContext::new())
}

pub(super) fn verify_snapshot_with_registry_allocations<'a>(
    snapshot: &'a ProjectSnapshot,
    allocations: &mut crate::product_alloc::AllocationContext,
    owner_allocations: &mut crate::product_alloc::AllocationContext,
    heterogeneous_allocations: &mut crate::product_alloc::AllocationContext,
    registry_allocations: &mut crate::product_alloc::AllocationContext,
    recipe_allocations: &mut crate::product_alloc::AllocationContext,
    initialization_allocations: &mut crate::product_alloc::AllocationContext,
    epoch_allocations: &mut crate::product_alloc::AllocationContext,
    manifest_allocations: &mut crate::product_alloc::AllocationContext,
) -> Result<Option<ValidatedOwnedArchive<'a>>> {
    match snapshot.current_scope()? {
        family::CurrentScope::ScalarV1(_) => {
            verify::validate(snapshot)?;
            Ok(None)
        }
        family::CurrentScope::OwnedV2(_) => {
            let mut meter = ProofMeter::new(
                ProofBudget::default(),
                std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            )?;
            crate::product_alloc::try_reserve(
                &mut meter.epoch_buffer, snapshot.owned_scope()?.adoptions.len(),
                allocations, crate::product_alloc::AllocationSite::Vector,
            )?;
            std::mem::swap(&mut meter.history_allocations, allocations);
            std::mem::swap(&mut meter.owner_allocations, owner_allocations);
            std::mem::swap(&mut meter.heterogeneous_allocations, heterogeneous_allocations);
            std::mem::swap(&mut meter.registry_allocations, registry_allocations);
            std::mem::swap(&mut meter.recipe_allocations, recipe_allocations);
            std::mem::swap(&mut meter.initialization_allocations, initialization_allocations);
            std::mem::swap(&mut meter.epoch_allocations, epoch_allocations);
            std::mem::swap(&mut meter.manifest_allocations, manifest_allocations);
            #[cfg(test)]
            let _arena_cursor = crate::product_alloc::bind_arena_cursor_for_test(registry_allocations as *const _,&meter.registry_allocations);
            #[cfg(test)]
            let _recipe_cursor = crate::product_alloc::bind_arena_cursor_for_test(recipe_allocations as *const _,&meter.recipe_allocations);
            #[cfg(test)]
            let _initialization_cursor = crate::product_alloc::bind_arena_cursor_for_test(initialization_allocations as *const _,&meter.initialization_allocations);
            #[cfg(test)]
            let _epoch_cursor = crate::product_alloc::bind_arena_cursor_for_test(epoch_allocations as *const _,&meter.epoch_allocations);
            #[cfg(test)]
            let _manifest_cursor = crate::product_alloc::bind_arena_cursor_for_test(manifest_allocations as *const _,&meter.manifest_allocations);
            let reconstructed = owned_persist::reconstruct_persisted_history(snapshot, &mut meter);
            std::mem::swap(&mut meter.manifest_allocations, manifest_allocations);
            std::mem::swap(&mut meter.epoch_allocations, epoch_allocations);
            std::mem::swap(&mut meter.initialization_allocations, initialization_allocations);
            std::mem::swap(&mut meter.recipe_allocations, recipe_allocations);
            std::mem::swap(&mut meter.registry_allocations, registry_allocations);
            std::mem::swap(&mut meter.heterogeneous_allocations, heterogeneous_allocations);
            std::mem::swap(&mut meter.owner_allocations, owner_allocations);
            std::mem::swap(&mut meter.history_allocations, allocations);
            let registry = ValidatedOwnedRegistry(Arc::new(reconstructed?));
            Ok(Some(ValidatedOwnedArchive { snapshot, registry }))
        }
    }
}

#[cfg(test)]
pub(crate) fn registry_proof_node_bytes_for_test()->usize{
    owned_persist::ArenaProofMap::node_bytes_for_test()
}
#[cfg(test)]
pub(crate) fn registry_recipe_node_bytes_for_test()->usize{
    owned_persist::ArenaRecipeMap::node_bytes_for_test()
}
#[cfg(test)]
pub(crate) fn registry_initialization_node_bytes_for_test()->usize{
    owned_persist::ArenaInitializationMap::node_bytes_for_test()
}
#[cfg(test)]
pub(crate) fn registry_manifest_node_bytes_for_test()->usize{
    owned_persist::ArenaManifestMap::node_bytes_for_test()
}


#[cfg(test)]
pub(crate) fn with_program_append_oracle_for_test<T>(body: impl FnOnce() -> T) -> T {
    owned_persist::with_program_append_oracle_for_test(body)
}

pub(crate) fn verify_appended_transition_with_archive(
    current: &ProjectSnapshot,
    candidate: &ProjectSnapshot,
    registry: &owned_persist::ReconstructedOwned,
    execution: Arc<VerifiedOwnedTransitionExecution>,
    compatibility: &crate::product_contract::CompatibilityReport,
    meter: &mut ProofMeter,
) -> Result<ValidatedOwnedRegistry> {
    Ok(ValidatedOwnedRegistry(Arc::new(owned_persist::append_verified_transition(
        current, candidate, registry, execution, compatibility, meter,
    )?)))
}

pub(crate) fn check_retained_transition_policies_with_archive<C>(
    snapshot: &ProjectSnapshot,
    archive: &ValidatedOwnedArchive<'_>,
    check: C,
) -> Result<()>
where
    C: for<'gate, 'loan> FnMut(
        &mut OwnedPolicyCheck<'gate>,
        &owned_persist::HistoricalInitialLoan<'loan>,
    ) -> Result<()>,
{
    if !std::ptr::eq(snapshot, archive.snapshot) {
        return Err(StoreError::Invalid(
            "validated owned archive belongs to another snapshot".into(),
        ));
    }
    owned_persist::check_retained_transition_policies_with_registry(&archive.registry.0, check)
}

pub(crate) fn check_retained_transition_policies_with_frames_and_archive<C>(
    snapshot: &ProjectSnapshot,
    archive: &ValidatedOwnedArchive<'_>,
    capsule: &LockedArchivePolicy<'_>,
    recorder: &PolicyFrameRecorder<'_>,
    dispatch: RetainedPolicyDispatch<C>,
) -> Result<()>
{
    if !archive.belongs_to(snapshot) {
        return Err(StoreError::Invalid(
            "validated owned archive belongs to another snapshot".into(),
        ));
    }
    owned_transition::check_retained_transition_policies_with_frames_using_registry(
        snapshot,
        &archive.registry.0,
        capsule,
        recorder,
        dispatch,
    )
}

pub(crate) fn validated_archive<'snapshot>(
    snapshot: &'snapshot ProjectSnapshot,
    registry: ValidatedOwnedRegistry,
) -> ValidatedOwnedArchive<'snapshot> {
    ValidatedOwnedArchive { snapshot, registry }
}

impl ValidatedOwnedArchive<'_> {
    pub(crate) fn belongs_to(&self, snapshot: &ProjectSnapshot) -> bool {
        std::ptr::eq(self.snapshot, snapshot)
    }
    pub(crate) fn registry(&self) -> ValidatedOwnedRegistry {
        self.registry.clone()
    }
    pub(crate) fn retain_snapshot(&self) -> ValidatedOwnedSnapshot {
        ValidatedOwnedSnapshot {
            snapshot: self.snapshot.clone(),
            registry: self.registry.clone(),
        }
    }
}
impl ProjectSnapshot {
    // Keep an independent unpublished candidate, but copy the selected final
    // owners directly instead of cloning old data/graph and discarding them.
    fn clone_for_owned_writer(
        &self, data: &DataSnapshot, active_revision: &Digest, decisions: &DecisionGraph,
        writer_allocations: &mut crate::product_alloc::AllocationContext,
    ) -> Result<Self> {
        Ok(Self {
            magic: crate::product_alloc::try_copy_str(&self.magic, writer_allocations,
                crate::product_alloc::AllocationSite::String)?,
            version: self.version,
            revision: self.revision,
            programs: self.programs.clone(),
            active_revision: active_revision.try_copy_with(writer_allocations)?,
            data: data.clone(),
            session: self.session.clone(),
            clock_day: self.clock_day,
            decisions: decisions.clone(),
            adoptions: self.adoptions.clone(),
            operations: self.operations.clone(),
            artifacts: self.artifacts.clone(),
            scope: match &self.scope {
                ScopeEnvelope::ScalarV1(state) => ScopeEnvelope::ScalarV1(state.clone()),
                ScopeEnvelope::OwnedV2(state) =>
                    ScopeEnvelope::OwnedV2(state.clone_for_owned_writer(writer_allocations)?),
            },
        })
    }
}

#[cfg(test)]
#[derive(Clone, Copy, PartialEq, Eq)]
struct WriterFinalFieldOwners {
    records: *const Record,
    events: *const BusinessEvent,
    decisions: *const ScopedDecision,
    active: *const u8,
    magic: *const u8,
}
#[cfg(test)]
impl WriterFinalFieldOwners {
    fn of(snapshot: &ProjectSnapshot) -> Self {
        Self {
            records: snapshot.data.records.as_ptr(),
            events: snapshot.data.events.as_ptr(),
            decisions: snapshot.decisions.decisions.as_ptr(),
            active: snapshot.active_revision.as_str().as_ptr(),
            magic: snapshot.magic.as_ptr(),
        }
    }
}
#[cfg(test)]
struct WriterFinalOwnerTest {
    route: &'static str,
    candidate: WriterFinalFieldOwners,
    current: WriterFinalFieldOwners,
}
#[cfg(test)]
impl WriterFinalOwnerTest {
    fn capture(current: &ProjectSnapshot, candidate: &ProjectSnapshot, route: &'static str) -> Option<Self> {
        let thread = std::thread::current();
        if !matches!(thread.name(), Some(
            "two_prospectives_survive_later_work_and_exact_pending_resolution"
            | "owned_writer_allocations_real_choice_routes"
            | "owned_writer_adoption_allocations_real_choice_route"
            | "combined_transition_reuse_genuine_route"
            | "owned_writer_allocations_real_transition_routes"
            | "owned_writer_adoption_allocations_real_transition_routes"
            | "actual_locked_retained_boundaries_refuse_changed_fixture_and_retry"
        )) { return None; }
        Some(Self { route, candidate: WriterFinalFieldOwners::of(candidate),
            current: WriterFinalFieldOwners::of(current) })
    }
    fn verify(
        before: Option<Self>, current: &ProjectSnapshot, candidate: &ProjectSnapshot,
        data: &DataSnapshot, active: &Digest, decisions: &DecisionGraph,
    ) {
        let Some(before) = before else { return; };
        assert!(before.current == WriterFinalFieldOwners::of(current), "original snapshot owner changed");
        assert!(before.candidate == WriterFinalFieldOwners::of(candidate), "final candidate owner changed");
        assert_eq!(&candidate.data, data);
        assert_eq!(&candidate.active_revision, active);
        assert_eq!(&candidate.decisions, decisions);
        assert!(before.current.magic != before.candidate.magic);
        assert!(before.current.active != before.candidate.active);
        if !current.data.records.is_empty() && !candidate.data.records.is_empty() {
            assert!(before.current.records != before.candidate.records);
        }
        if !current.data.events.is_empty() && !candidate.data.events.is_empty() {
            assert!(before.current.events != before.candidate.events);
        }
        if !current.decisions.decisions.is_empty() && !candidate.decisions.decisions.is_empty() {
            assert!(before.current.decisions != before.candidate.decisions);
        }
        eprintln!("WRITER_FINAL_OWNER_MOVE route={} records={} events={} decisions={} original_records={} original_events={} original_decisions={}",
            before.route, candidate.data.records.len(), candidate.data.events.len(),
            candidate.decisions.decisions.len(), current.data.records.len(),
            current.data.events.len(), current.decisions.decisions.len());
    }
}

// Test-only physical ownership witness for the already-independent writer
// candidate. This does not grant authority or observe a BTreeMap node address.
#[cfg(test)]
struct ScopeCandidateOwnerMoveTest {
    route: &'static str,
    scalar: bool,
    layers: Vec<(Digest, *const u8)>,
    compositions: Vec<(Digest, *const u8)>,
    rehearsals: Vec<(Digest, *const u8)>,
}
#[cfg(test)]
impl ScopeCandidateOwnerMoveTest {
    fn capture(scope: &ScopeEnvelope, route: &'static str) -> Option<Self> {
        let thread = std::thread::current();
        if !matches!(thread.name(), Some(
            "two_prospectives_survive_later_work_and_exact_pending_resolution"
            | "owned_writer_allocations_real_choice_routes"
            | "owned_writer_adoption_allocations_real_choice_route"
            | "combined_transition_reuse_genuine_route"
            | "owned_writer_allocations_real_transition_routes"
            | "owned_writer_adoption_allocations_real_transition_routes"
            | "actual_locked_retained_boundaries_refuse_changed_fixture_and_retry"
        )) { return None; }
        let (scalar, layers, compositions, rehearsals) = match scope {
            ScopeEnvelope::ScalarV1(_) => (true, vec![], vec![], vec![]),
            ScopeEnvelope::OwnedV2(state) => (false,
                state.layers.iter().map(|(key, value)| {
                    assert!(!value.operation.is_empty());
                    (key.clone(), value.operation.as_ptr())
                }).collect(),
                state.compositions.iter().map(|(key, value)| {
                    assert!(!value.operation.is_empty());
                    (key.clone(), value.operation.as_ptr())
                }).collect(),
                state.rehearsals.iter().map(|(key, value)| {
                    assert!(!value.recorded_by.is_empty());
                    (key.clone(), value.recorded_by.as_ptr())
                }).collect(),
            ),
        };
        Some(Self { route, scalar, layers, compositions, rehearsals })
    }
    fn verify(before: Option<Self>, scope: &ScopeEnvelope) {
        let Some(before) = before else { return; };
        let ScopeEnvelope::OwnedV2(state) = scope else {
            panic!("writer candidate did not retain owned state");
        };
        for (key, ptr) in &before.layers {
            assert!(state.layers.get(key).is_some_and(|value| value.operation.as_ptr() == *ptr),
                "candidate layer owner changed");
        }
        for (key, ptr) in &before.compositions {
            assert!(state.compositions.get(key).is_some_and(|value| value.operation.as_ptr() == *ptr),
                "candidate composition owner changed");
        }
        for (key, ptr) in &before.rehearsals {
            assert!(state.rehearsals.get(key).is_some_and(|value| value.recorded_by.as_ptr() == *ptr),
                "candidate rehearsal owner changed");
        }
        eprintln!("SCOPE_CANDIDATE_OWNER_MOVE route={} scalar={} retained_layers={} retained_compositions={} retained_rehearsals={}",
            before.route, before.scalar, before.layers.len(), before.compositions.len(), before.rehearsals.len());
    }
}
mod owned_persist;
#[cfg(test)]
pub(crate) use owned_persist::{assert_historical_decision_keys_borrowed_parity_for_test, assert_protected_storage_borrowed_parity_for_test, assert_rehearsal_witness_key_parity_for_test, observe_historical_receipt_growth_for_test, observe_retained_key_growths_for_test, observe_historical_composition_layers_for_test, observe_historical_basis_sources_for_test, observe_historical_rehearsal_id_growths_for_test};
pub use owned_choice::PreparedOwnedScopedChangeV2;
pub(crate) use owned_choice::{prepare_owned, OwnedChoiceMode};
mod owned_coverage;
mod owned_replay;
#[cfg(test)]
pub(crate) use owned_replay::{assert_checked_retained_target_parity_for_test, checked_retained_replay_counts};
pub(crate) use owned_coverage::{OwnedBoundaryCoverage, ScopeApplicability};
mod revision_history;
#[cfg(test)]
pub(crate) use owned_persist::{
    owned_historical_basis_for_test, owned_retained_preview_for_test, owned_snapshot_for_test,
};
mod common_fact_admission;
mod common_fact_rules;
mod owned_lifecycle;
mod owned_lowering;
mod owned_preview;
pub use common_fact_admission::{
    CommonFactAdmissionReport, CommonFactCertificate, OwnedPreviewAvailability,
    OwnedPreviewRequest, OwnedProjectionDestination, OwnedProjectionRecipe, ProofBudget,
    VerifiedOwnedPreviewPlan,
};
pub use owned_lifecycle::{AcceptedPreviewLifecycle, LifecycleAcceptanceHost, LifecycleWitness};
pub use owned_preview::{OwnedPreviewReceipt, OwnedPreviewSession, PreparedOwnedPreview};
mod common_fact_inventory;
mod common_fact_uses;
pub use common_fact_inventory::{
    CommonFactAction, CommonFactIdentityHazard, CommonFactInventory, CommonFactInventoryRequest,
    CommonFactLifecycleSuggestion, CommonFactObligation, CommonFactPhase, CommonFactPhaseKind,
    CommonFactReference, CommonFactResources, CommonFactSpan, CommonFactUse,
};
mod compiler;
mod contract;
#[allow(dead_code)]
mod fallible_scalar_decode;
#[allow(dead_code)]
mod fallible_owned_source_decode;
#[allow(dead_code)]
pub(crate) mod fallible_owned_request_decode;
#[allow(dead_code)]
mod fallible_owned_inventory_decode;
mod fallible_owned_projection_capture;
mod correspondence;
mod family;
pub use family::ScopeEnvelope;
mod history;
mod owned_analysis;
mod owned_bindings;
mod owned_common;
mod owned_contract;
pub use owned_common::{OwnedCommonOperation, OwnedCommonUse};
mod owned_effects;
pub use owned_effects::{OwnedAuxiliary, OwnedEffectReport, OwnedEffectRequest, OwnedRead};
mod owned_resolve;
pub use owned_contract::*;
pub use owned_resolve::analyze_owned_sources;
mod rehearsal;
mod replay;
pub(super) use correspondence::install as retain_correspondences;
pub(crate) use rehearsal::pair_recording_evidence;
pub(super) use rehearsal::{rehearsals_request, retain_rehearsals};
pub use replay::ScopedExecutionContext;
pub(crate) use replay::{ProvenanceColumns, RetainedScene};
#[cfg(test)]
pub(crate) use replay::{with_retained_scene_mints_for_test, RetainedSceneMintKind, RetainedSceneMintObservation};
mod verify;
use super::*;
use crate::product_runtime::{DRIVER_VERSION, RUNTIME_VERSION};
pub use contract::*;
use std::collections::BTreeSet;

/// Test-only corruption fixtures can rebuild bytes without gaining an opaque
/// preparation or bypassing snapshot admission. Absent from production builds.
#[cfg(test)]
pub(crate) fn compile_test_manifest(
    snapshot: &ProjectSnapshot,
    manifest: &CompositionManifest,
) -> Result<CapturedProgram> {
    compiler::compile(snapshot, manifest)
}

fn program<'a>(snapshot: &'a ProjectSnapshot, id: &Digest) -> Result<&'a CapturedProgram> {
    snapshot
        .programs
        .iter()
        .find(|p| revision(p).ok().as_ref() == Some(id))
        .ok_or_else(|| compiler::error("retained source revision missing"))
}
fn basis(snapshot: &ProjectSnapshot) -> Result<FrozenBasis> {
    Ok(FrozenBasis {
        snapshot: canonical_digest(IdentityDomain::Data, snapshot)?,
        revision: snapshot.revision,
        active: snapshot.active_revision.clone(),
        data: snapshot.data.clone(),
        session: snapshot.session.clone(),
        day: snapshot.clock_day,
        decisions: snapshot.decisions.identity()?,
    })
}
fn retain(snapshot: &mut ProjectSnapshot, target: &CapturedProgram) -> Result<Digest> {
    let id = revision(target)?;
    if !snapshot
        .programs
        .iter()
        .any(|p| revision(p).ok().as_ref() == Some(&id))
    {
        snapshot.programs.push(target.clone());
    }
    Ok(id)
}
fn request_valid(snapshot: &ProjectSnapshot, request: &ScopeRequest) -> Result<()> {
    if request.operations.is_empty()
        || request.operations.len() > MAX_ITEMS
        || request.excluded_records.len() > MAX_COLLECTION
    {
        return Err(compiler::error("invalid scope bounds"));
    }
    for operation in &request.operations {
        if !snapshot
            .program()?
            .program
            .actions
            .iter()
            .any(|a| &a.id == operation)
        {
            return Err(compiler::error("unknown scope operation"));
        }
    }
    let mut entities = BTreeSet::new();
    for lifecycle in &request.lifecycles {
        if lifecycle.source != snapshot.active_revision || !entities.insert(&lifecycle.entity) {
            return Err(compiler::error("stale or duplicate completion binding"));
        }
        if snapshot
            .scalar_scope()?
            .layers
            .values()
            .flat_map(|layer| &layer.request.lifecycles)
            .any(|prior| prior.entity == lifecycle.entity && prior.completed != lifecycle.completed)
        {
            return Err(compiler::error("completion meaning differs from protected entity history; lifecycle redefinition requires an explicit preservation design"));
        }
        compiler::own_row(
            &lifecycle.completed,
            "record",
            &lifecycle.entity,
            &snapshot.program()?.program,
            &BTreeMap::new(),
            false,
        )?;
    }
    let check_refs = |refs: &[RecordRef]| -> Result<()> {
        let mut seen = BTreeSet::new();
        for r in refs {
            if !seen.insert((&r.entity, &r.record))
                || !snapshot
                    .data
                    .records
                    .iter()
                    .any(|row| history::row_ref(row) == *r)
            {
                return Err(compiler::error("missing or duplicate frozen record"));
            }
        }
        Ok(())
    };
    check_refs(&request.excluded_records)?;
    if let ScopePopulation::SelectedUnfinished { records } = &request.population {
        if records.is_empty() || records.len() > MAX_COLLECTION {
            return Err(compiler::error(
                "selected unfinished population is empty or too large",
            ));
        }
        check_refs(records)?;
        for reference in records {
            let row = snapshot
                .data
                .records
                .iter()
                .find(|r| history::row_ref(r) == *reference)
                .unwrap();
            let lifecycle = request
                .lifecycles
                .iter()
                .find(|l| l.entity == row.entity)
                .ok_or_else(|| compiler::error("selected record has no completed-work meaning"))?;
            if row.archived
                || history::completed(
                    snapshot.program()?,
                    &snapshot.data,
                    reference,
                    lifecycle,
                    snapshot.clock_day,
                )?
            {
                return Err(compiler::error(
                    "selected work is already completed or archived",
                ));
            }
            if request.excluded_records.contains(reference) {
                return Err(compiler::error("selected work is also excluded"));
            }
        }
    }
    Ok(())
}
fn validate_initial_runtime(target: &CapturedProgram, data: &DataSnapshot, day: i32) -> Result<()> {
    LocalRuntime::default().start(
        target,
        data,
        &SessionState::initial(&target.program)?,
        day,
        0,
        RuntimeLimits::default(),
    )?;
    Ok(())
}
fn prepare(
    snapshot: &ProjectSnapshot,
    candidate: &CapturedProgram,
    request: &ScopeRequest,
    id: &str,
) -> Result<PreparedScopedChange> {
    snapshot.validate()?;
    candidate.validate()?;
    compiler::reject_reserved(&candidate.program)?;
    if !valid_id(id)
        || candidate.binding.project_id != snapshot.data.project_id
        || snapshot.scalar_scope()?.layers.len() >= MAX_LAYERS
        || snapshot.operations.contains_key(id)
    {
        return Err(compiler::error(
            "invalid, reused or over-budget scoped operation",
        ));
    }
    request_valid(snapshot, request)?;
    let business = compiler::business_program(snapshot)?;
    let patches = compiler::derive_patches(&business, &candidate.program, request)?;
    let layer = ScopeLayer {
        version: COMPILER_VERSION,
        operation: id.into(),
        basis: basis(snapshot)?,
        candidate: revision(candidate)?,
        request: request.clone(),
        patches,
    };
    let layer_id = layer.identity()?;
    let mut working = snapshot.clone();
    retain(&mut working, candidate)?;
    working
        .scalar_scope_mut()?
        .layers
        .insert(layer_id.clone(), layer.clone());
    let prior = snapshot
        .scalar_scope()?
        .compositions
        .get(&snapshot.active_revision);
    let mut layers = prior.map(|m| m.layers.clone()).unwrap_or_default();
    layers.push(layer_id.clone());
    let mut active = prior.map(|m| m.active.clone()).unwrap_or_default();
    active.insert(layer_id);
    let mut manifest = CompositionManifest {
        version: COMPILER_VERSION,
        basis: basis(snapshot)?,
        transition: ScopeTransition::Adoption,
        rewrites: prior.map(|m| m.rewrites.clone()).unwrap_or_default(),
        business: revision(candidate)?,
        layers,
        active,
        previous: prior.map(|_| snapshot.active_revision.clone()),
        operation: id.into(),
        runtime: RUNTIME_VERSION.into(),
        driver: DRIVER_VERSION.into(),
        output: snapshot.active_revision.clone(),
    };
    let target = compiler::compile(&working, &manifest)?;
    manifest.output = revision(&target)?;
    let (initialized, receipt) = history::initialize(&working, &layer, &target)?;
    let compatibility =
        LocalRuntime::default().compatibility_at(&target, &initialized, snapshot.clock_day)?;
    if compatibility.state != CompatibilityState::Compatible {
        return Err(StoreError::Incompatible(compatibility));
    }
    validate_initial_runtime(&target, &initialized, snapshot.clock_day)?;
    let plan = make_plan(snapshot, &target, layer.scope(), id)?;
    Ok(PreparedScopedChange {
        correspondences: BTreeMap::new(),
        adoption: plan,
        basis: layer.basis.snapshot.clone(),
        target,
        candidate: candidate.clone(),
        scope: layer.scope(),
        layer: Some(layer),
        evolution: None,
        manifest,
        initialized,
        receipt: Some(receipt),
        compatibility,
    })
}
fn prepare_withdrawal(
    snapshot: &ProjectSnapshot,
    layers: &[Digest],
    id: &str,
) -> Result<PreparedScopedChange> {
    snapshot.validate()?;
    let previous = snapshot
        .scalar_scope()?
        .compositions
        .get(&snapshot.active_revision)
        .ok_or_else(|| compiler::error("there is no managed scope to withdraw"))?;
    let unique: BTreeSet<_> = layers.iter().cloned().collect();
    if !valid_id(id)
        || layers.is_empty()
        || unique.len() != layers.len()
        || unique.iter().any(|layer| !previous.active.contains(layer))
        || snapshot.operations.contains_key(id)
    {
        return Err(compiler::error(
            "withdrawal must name exact distinct active layers",
        ));
    }
    let mut manifest = previous.clone();
    manifest.basis = basis(snapshot)?;
    manifest.transition = ScopeTransition::Withdrawal;
    manifest.previous = Some(snapshot.active_revision.clone());
    manifest.operation = id.into();
    manifest.active.retain(|layer| !unique.contains(layer));
    let target = compiler::compile(snapshot, &manifest)?;
    manifest.output = revision(&target)?;
    let initialized = merged_data(&target, &snapshot.data)?;
    if initialized.records != snapshot.data.records || initialized.events != snapshot.data.events {
        return Err(compiler::error("withdrawal changed current facts"));
    }
    let compatibility =
        LocalRuntime::default().compatibility_at(&target, &initialized, snapshot.clock_day)?;
    if compatibility.state != CompatibilityState::Compatible {
        return Err(StoreError::Incompatible(compatibility));
    }
    validate_initial_runtime(&target, &initialized, snapshot.clock_day)?;
    let state = snapshot.scalar_scope()?;
    let scope = DecisionScope {
        operations: layers
            .iter()
            .flat_map(|id| state.layers[id].request.operations.iter().cloned())
            .collect(),
        population: Population::All,
        conditions: Values::new(),
        excluded_records: vec![],
        unknowns: vec![],
    };
    let adoption = make_plan(snapshot, &target, scope.clone(), id)?;
    Ok(PreparedScopedChange {
        correspondences: BTreeMap::new(),
        basis: manifest.basis.snapshot.clone(),
        adoption,
        target,
        candidate: program(snapshot, &manifest.business)?.clone(),
        layer: None,
        evolution: None,
        manifest,
        initialized,
        receipt: None,
        compatibility,
        scope,
    })
}

fn prepare_evolution(
    snapshot: &ProjectSnapshot,
    candidate: &CapturedProgram,
    mappings: &[ScopeSlotMapping],
    id: &str,
) -> Result<PreparedScopedChange> {
    snapshot.validate()?;
    candidate.validate()?;
    compiler::reject_reserved(&candidate.program)?;
    if !valid_id(id)
        || candidate.binding.project_id != snapshot.data.project_id
        || snapshot.operations.contains_key(id)
    {
        return Err(compiler::error("invalid managed evolution identity"));
    }
    let previous = snapshot
        .scalar_scope()?
        .compositions
        .get(&snapshot.active_revision)
        .ok_or_else(|| compiler::error("unmanaged projects use ordinary adoption"))?;
    compiler::validate_mappings(snapshot, previous, candidate, mappings)?;
    let mut working = snapshot.clone();
    retain(&mut working, candidate)?;
    let mut manifest = previous.clone();
    manifest.basis = basis(snapshot)?;
    manifest.transition = ScopeTransition::Evolution;
    manifest.business = revision(candidate)?;
    manifest.rewrites = mappings.to_vec();
    manifest.previous = Some(snapshot.active_revision.clone());
    manifest.operation = id.into();
    let target = compiler::compile(&working, &manifest)?;
    manifest.output = revision(&target)?;
    let initialized = merged_data(&target, &snapshot.data)?;
    if initialized.records != snapshot.data.records || initialized.events != snapshot.data.events {
        return Err(compiler::error(
            "managed evolution changed current business facts",
        ));
    }
    let compatibility =
        LocalRuntime::default().compatibility_at(&target, &initialized, snapshot.clock_day)?;
    if compatibility.state != CompatibilityState::Compatible {
        return Err(StoreError::Incompatible(compatibility));
    }
    validate_initial_runtime(&target, &initialized, snapshot.clock_day)?;
    let scope = DecisionScope {
        operations: target
            .program
            .actions
            .iter()
            .map(|a| a.id.clone())
            .collect(),
        population: Population::All,
        conditions: Values::new(),
        excluded_records: vec![],
        unknowns: vec![],
    };
    let adoption = make_plan(snapshot, &target, scope.clone(), id)?;
    Ok(PreparedScopedChange {
        correspondences: BTreeMap::new(),
        basis: manifest.basis.snapshot.clone(),
        adoption,
        target,
        candidate: candidate.clone(),
        layer: None,
        evolution: Some(mappings.to_vec()),
        manifest,
        initialized,
        receipt: None,
        compatibility,
        scope,
    })
}

fn make_plan(
    snapshot: &ProjectSnapshot,
    target: &CapturedProgram,
    scope: DecisionScope,
    id: &str,
) -> Result<PreparedAdoption> {
    let compatibility =
        LocalRuntime::default().compatibility_at(target, &snapshot.data, snapshot.clock_day)?;
    if compatibility.state != CompatibilityState::Compatible {
        return Err(StoreError::Incompatible(compatibility));
    }
    let plan = AdoptionPlan {
        version: CONTRACT_VERSION,
        id: id.into(),
        project_id: snapshot.data.project_id.clone(),
        expected_generation: snapshot.data.generation,
        expected_data: snapshot.data.identity()?,
        expected_decisions: snapshot.decisions.identity()?,
        expected_session: snapshot.session.identity()?,
        current_source: snapshot.program()?.binding.clone(),
        target: target.artifact.clone(),
        scope,
        compatibility,
        required_decisions: snapshot
            .decisions
            .decisions
            .iter()
            .filter(|d| d.status == DecisionStatus::Active)
            .map(|d| d.id.clone())
            .collect(),
        checks: vec![],
        evidence: vec![],
        retire_decisions: vec![],
    };
    plan.validate()?;
    Ok(PreparedAdoption {
        plan,
        expected_revision: snapshot.revision,
        target: revision(target)?,
    })
}

impl ProductStore {
    pub fn prepare_managed_evolution(
        &self,
        candidate: &CapturedProgram,
        mappings: &[ScopeSlotMapping],
        id: &str,
    ) -> Result<PreparedScopedChange> {
        prepare_evolution(&self.load()?, candidate, mappings, id)
    }
    pub fn prepare_scoped_withdrawal(
        &self,
        layers: &[Digest],
        id: &str,
    ) -> Result<PreparedScopedChange> {
        prepare_withdrawal(&self.load()?, layers, id)
    }
    pub fn prepare_scoped_change(
        &self,
        candidate: &CapturedProgram,
        request: &ScopeRequest,
        id: &str,
    ) -> Result<PreparedScopedChange> {
        prepare(&self.load()?, candidate, request, id)
    }
    /// Empty-intention projects may use this direct path. Projects with accepted
    /// intentions must use the decision engine's independent replay callback.
    pub fn adopt_scoped(
        &self,
        expected_revision: u64,
        prepared: &PreparedScopedChange,
    ) -> Result<ProjectSnapshot> {
        let snapshot = self.load()?;
        let plan = self.scoped_plan(prepared)?;
        self.adopt_scoped_verified(
            expected_revision,
            prepared,
            &plan,
            &snapshot.decisions,
            |current, _, next, _| {
                if current.decisions != *next
                    || next
                        .decisions
                        .iter()
                        .any(|d| d.status == DecisionStatus::Active)
                {
                    return Err(compiler::error(
                        "active intentions require independent current-target replay",
                    ));
                }
                Ok(())
            },
        )
    }
    pub fn scoped_plan(&self, prepared: &PreparedScopedChange) -> Result<PreparedAdoption> {
        Ok(prepared.adoption.clone())
    }
    /// Trusted scalar preparations carry reconstruction authority that a raw
    /// compiled capture cannot supply to ordinary adoption preparation.
    pub(crate) fn prepare_scoped_adoption(
        &self,
        plan: AdoptionPlan,
        target: &CapturedProgram,
        prepared: &PreparedScopedChange,
    ) -> Result<PreparedAdoption> {
        if target != &prepared.target
            || plan.id != prepared.operation_id()
            || plan.scope != prepared.scope
        {
            return Err(compiler::error(
                "scoped adoption must match the prepared target, operation and scope",
            ));
        }
        let current = self.load()?;
        ScopedExecutionContext::prepared(&current, prepared)?;
        self.check_plan(&current, &plan, target)?;
        Ok(PreparedAdoption {
            plan,
            expected_revision: current.revision,
            target: revision(target)?,
        })
    }
    pub fn adopt_scoped_verified<F>(
        &self,
        expected_revision: u64,
        prepared: &PreparedScopedChange,
        adoption: &PreparedAdoption,
        decisions: &DecisionGraph,
        verify: F,
    ) -> Result<ProjectSnapshot>
    where
        F: FnOnce(&ProjectSnapshot, &CapturedProgram, &DecisionGraph, &AdoptionPlan) -> Result<()>,
    {
        self.adopt_scoped_inner(
            expected_revision,
            prepared,
            adoption,
            decisions,
            verify,
            #[cfg(test)]
            None,
        )
    }
    #[cfg(test)]
    pub fn adopt_scoped_with_fault(
        &self,
        expected_revision: u64,
        prepared: &PreparedScopedChange,
        fault: FaultPoint,
    ) -> Result<ProjectSnapshot> {
        let snapshot = self.load()?;
        let plan = self.scoped_plan(prepared)?;
        self.adopt_scoped_inner(
            expected_revision,
            prepared,
            &plan,
            &snapshot.decisions,
            |s, _, _, _| {
                if s.decisions.decisions.is_empty() {
                    Ok(())
                } else {
                    Err(compiler::error("fault helper does not bypass intentions"))
                }
            },
            Some(fault),
        )
    }
    fn adopt_scoped_inner<F>(
        &self,
        expected_revision: u64,
        prepared: &PreparedScopedChange,
        adoption: &PreparedAdoption,
        decisions: &DecisionGraph,
        verify: F,
        #[cfg(test)] fault: Option<FaultPoint>,
    ) -> Result<ProjectSnapshot>
    where
        F: FnOnce(&ProjectSnapshot, &CapturedProgram, &DecisionGraph, &AdoptionPlan) -> Result<()>,
    {
        let _lock = self.root.lock()?;
        let mut current = self.load()?;
        let request = canonical_digest(
            IdentityDomain::Adoption,
            &(
                &adoption.plan,
                &prepared.manifest,
                decisions,
                &prepared.correspondences,
            ),
        )?;
        if let Some(receipt) = current.operations.get(&adoption.plan.id) {
            return if receipt.request == request {
                Ok(current)
            } else {
                Err(StoreError::Conflict(
                    "scoped adoption ID already belongs to another request".into(),
                ))
            };
        }
        if current.revision != expected_revision
            || current.revision != adoption.expected_revision
            || canonical_digest(IdentityDomain::Data, &current)? != prepared.basis
        {
            return Err(StoreError::Conflict(
                "scoped rehearsal is stale; source, data, session, day or intentions changed"
                    .into(),
            ));
        }
        let regenerated = if let Some(layer) = &prepared.layer {
            prepare(
                &current,
                &prepared.candidate,
                &layer.request,
                &layer.operation,
            )?
        } else if let Some(mappings) = &prepared.evolution {
            prepare_evolution(
                &current,
                &prepared.candidate,
                mappings,
                &prepared.manifest.operation,
            )?
        } else {
            let prior = current
                .scalar_scope()?
                .compositions
                .get(&current.active_revision)
                .ok_or_else(|| compiler::error("withdrawal source is not managed"))?;
            let withdrawn: Vec<_> = prior
                .active
                .difference(&prepared.manifest.active)
                .cloned()
                .collect();
            prepare_withdrawal(&current, &withdrawn, &prepared.manifest.operation)?
        };
        if regenerated.manifest != prepared.manifest
            || regenerated.target != prepared.target
            || regenerated.initialized != prepared.initialized
            || regenerated.receipt != prepared.receipt
            || regenerated.compatibility != prepared.compatibility
            || adoption.plan.scope != prepared.scope
        {
            return Err(compiler::error(
                "prepared composition or initialization does not regenerate",
            ));
        }
        self.check_plan(&current, &adoption.plan, &prepared.target)?;
        decisions.validate()?;
        verify(&current, &prepared.target, decisions, &adoption.plan)?;
        let previous = current.active_revision.clone();
        retain(&mut current, &prepared.candidate)?;
        retain(&mut current, &prepared.target)?;
        if let Some(layer) = &prepared.layer {
            current
                .scalar_scope_mut()?
                .layers
                .insert(layer.identity()?, layer.clone());
        }
        current
            .scalar_scope_mut()?
            .compositions
            .insert(prepared.manifest.output.clone(), prepared.manifest.clone());
        if let Some(receipt) = &prepared.receipt {
            current
                .scalar_scope_mut()?
                .initializations
                .push(receipt.clone());
        }
        current.data = prepared.initialized.clone();
        current.active_revision = prepared.manifest.output.clone();
        current.session = SessionState::initial(&prepared.target.program)?;
        let activated_decisions: Vec<_> = decisions
            .decisions
            .iter()
            .filter(|d| {
                d.status == DecisionStatus::Active
                    && d.scope == prepared.scope
                    && !current.decisions.decisions.iter().any(|old| old.id == d.id)
            })
            .map(|d| d.id.clone())
            .collect();
        current.decisions = decisions.clone();
        current.revision = current
            .revision
            .checked_add(1)
            .ok_or_else(|| compiler::error("revision exhausted"))?;
        current.adoptions.push(AdoptionReceipt {
            plan: adoption.plan.clone(),
            previous,
            active: current.active_revision.clone(),
            revision: current.revision,
        });
        let receipt = ScopedAdoptionReceipt {
            decisions: activated_decisions,
            plan: adoption.plan.identity()?,
            composition: canonical_digest(IdentityDomain::Adoption, &prepared.manifest)?,
            initialization: prepared
                .receipt
                .as_ref()
                .map(|r| canonical_digest(IdentityDomain::Adoption, r))
                .transpose()?,
            initialized_compatibility: prepared.compatibility.clone(),
            revision: current.revision,
        };
        current.scalar_scope_mut()?.adoptions.push(receipt);
        current.operations.insert(
            adoption.plan.id.clone(),
            OperationReceipt {
                operation: adoption.plan.id.clone(),
                request,
                revision: current.revision,
                trace_digest: None,
            },
        );
        let revision = current.revision;
        correspondence::install(
            &mut current,
            &prepared.correspondences,
            &adoption.plan.id,
            revision,
        )?;
        LocalRuntime::default().start(
            &prepared.target,
            &current.data,
            &current.session,
            current.clock_day,
            0,
            RuntimeLimits::default(),
        )?;
        self.save(
            &current,
            true,
            #[cfg(test)]
            fault,
        )?;
        Ok(current)
    }
}

pub(super) fn verify_snapshot(snapshot: &ProjectSnapshot) -> Result<()> {
    match snapshot.current_scope()? {
        family::CurrentScope::ScalarV1(_) => verify::validate(snapshot),
        family::CurrentScope::OwnedV2(_) => owned_persist::validate(snapshot),
    }
}
pub(super) fn verify_transition(before: &ProjectSnapshot, after: &ProjectSnapshot) -> Result<()> {
    if matches!(&before.scope, ScopeEnvelope::OwnedV2(_)) {
        if before.scope != after.scope {
            return Err(compiler::error("ordinary action changed owned proof history"));
        }
        owned_persist::validate(after)
    } else {
        verify::preserve(before, after)
    }
}
pub(super) fn verify_transition_after_apply(
    before: &ProjectSnapshot,
    after: &ProjectSnapshot,
    operation: &str,
    step: &TraceStep,
    request: &Digest,
    current_registry: Option<&ValidatedOwnedRegistry>,
    registry_allocations: &mut crate::product_alloc::AllocationContext,
    recipe_allocations: &mut crate::product_alloc::AllocationContext,
    initialization_allocations: &mut crate::product_alloc::AllocationContext,
    epoch_allocations: &mut crate::product_alloc::AllocationContext,
    manifest_allocations: &mut crate::product_alloc::AllocationContext,
) -> Result<Option<ValidatedOwnedRegistry>> {
    if !matches!(&before.scope, ScopeEnvelope::OwnedV2(_)) {
        verify_transition(before, after)?;
        return Ok(None);
    }
    let mut raw_meter = ProofMeter::new(
        common_fact_admission::ProofBudget::default(),
        Arc::new(std::sync::atomic::AtomicBool::new(false)),
    )?;
    #[cfg(test)]
    let external_registry_cursor=registry_allocations as *const _;
    #[cfg(test)]
    let external_recipe_cursor=recipe_allocations as *const _;
    let mut registry_loan=raw_meter.loan_registry_allocations(registry_allocations);
    let mut recipe_loan=registry_loan.loan_recipe_allocations(recipe_allocations);
    #[cfg(test)]
    let external_initialization_cursor=initialization_allocations as *const _;
    let mut initialization_loan=recipe_loan.loan_initialization_allocations(initialization_allocations);
    #[cfg(test)]
    let external_epoch_cursor=epoch_allocations as *const _;
    let mut epoch_loan=initialization_loan.loan_epoch_allocations(epoch_allocations);
    #[cfg(test)]
    let external_manifest_cursor=manifest_allocations as *const _;
    let mut meter=epoch_loan.loan_manifest_allocations(manifest_allocations);
    #[cfg(test)]
    let _arena_cursor = crate::product_alloc::bind_arena_cursor_for_test(external_registry_cursor,&meter.registry_allocations);
    #[cfg(test)]
    let _recipe_cursor = crate::product_alloc::bind_arena_cursor_for_test(external_recipe_cursor,&meter.recipe_allocations);
    #[cfg(test)]
    let _initialization_cursor = crate::product_alloc::bind_arena_cursor_for_test(external_initialization_cursor,&meter.initialization_allocations);
    #[cfg(test)]
    let _epoch_cursor = crate::product_alloc::bind_arena_cursor_for_test(external_epoch_cursor,&meter.epoch_allocations);
    #[cfg(test)]
    let _manifest_cursor = crate::product_alloc::bind_arena_cursor_for_test(external_manifest_cursor,&meter.manifest_allocations);
    let Some(evidence) = owned_replay::AppliedTransitionEvidence::new(
        before, after, operation, step, request, &mut meter,
    )? else {
        verify_transition(before, after)?;
        return Ok(None);
    };
    if let Some(current_registry) = current_registry {
        let registry = current_registry.registry();
        let next = owned_persist::validate_appended_applied_transition(
            before,
            after,
            &evidence,
            &registry,
            &mut meter,
        )?;
        return Ok(Some(ValidatedOwnedRegistry(Arc::new(next))));
    }
    // `apply_inner` is the sole caller and builds `after` from a clone of
    // `before`, mutating only runtime-owned fields. Full reconstruction below
    // revalidates the resulting scope and policy history.
    let registry = owned_persist::validate_with_applied_transition(after, &evidence, &mut meter)?;
    Ok(Some(ValidatedOwnedRegistry(Arc::new(registry))))
}
pub(super) fn reject_unmanaged_target(
    snapshot: &ProjectSnapshot,
    target: &CapturedProgram,
) -> Result<()> {
    if matches!(&snapshot.scope, ScopeEnvelope::OwnedV2(_)) {
        return Err(compiler::error(
            "owned adoption/evolution requires the separate locked owned writer",
        ));
    }
    if snapshot
        .scalar_scope()?
        .compositions
        .contains_key(&revision(target)?)
    {
        Ok(())
    } else {
        compiler::reject_reserved(&target.program)
    }
}

impl ProductStore {
    /// The daily renderer gets preserved results only after full snapshot and
    /// history validation. Raw isolated interpreter views carry no such claim.
    pub fn runtime_view(&self) -> Result<crate::product_protocol::RuntimeView> {
        let snapshot = self.load()?;
        let runtime = LocalRuntime::default();
        let run = runtime.resume(
            snapshot.program()?,
            &snapshot.data,
            &snapshot.session,
            snapshot.clock_day,
            0,
            RuntimeLimits::default(),
            &snapshot.artifacts,
        )?;
        let mut view = runtime.view_model(&run)?;
        view.history = match &snapshot.scope {
            ScopeEnvelope::ScalarV1(_) => history::presentation(&snapshot)?,
            ScopeEnvelope::OwnedV2(_) => {
                owned_replay::OwnedExecutionContext::new(&snapshot)?.presentation()?
            }
        };
        Ok(view)
    }
}

impl ProjectSnapshot {
    /// Supply a fresh author with ordinary editable rules and complete logical
    /// slot coordinates, without exposing frozen data or authoring authority.
    pub fn editable_scope_context(&self) -> Result<Option<ScopeEditableContext>> {
        self.validate()?;
        if matches!(&self.scope, ScopeEnvelope::OwnedV2(_)) {
            return Err(compiler::error(
                "owned editable evolution context is not yet supported",
            ));
        }
        let Some(manifest) = self.scalar_scope()?.compositions.get(&self.active_revision) else {
            return Ok(None);
        };
        let app = compiler::business_program(self)?;
        compiler::reject_reserved(&app)?;
        let editable = CapturedProgram::capture(
            &canonical_bytes(&app)?,
            &self.data.project_id,
            Producer::ExternalAuthor {
                description: format!(
                    "Host-authored editable live-rule projection of {}",
                    self.active_revision.as_str()
                ),
            },
            None,
        )?;
        let mut slots = vec![];
        for id in &manifest.layers {
            for index in 0..self.scalar_scope()?.layers[id].patches.len() {
                let patch = compiler::effective_patch(self, manifest, id, index)?;
                slots.push(ScopeEditableSlot {
                    layer: id.clone(),
                    patch: index,
                    active: manifest.active.contains(id),
                    destination: patch.request.destination,
                    entity: patch.request.entity,
                    subject: patch.request.subject,
                    value_type: patch.request.value_type,
                });
            }
        }
        Ok(Some(ScopeEditableContext {
            compiled_source: self.active_revision.clone(),
            editable,
            slots,
        }))
    }
}

pub(crate) use owned_persist::{HistoricalInitialLoan, check_retained_transition_policies_with_initials, HISTORICAL_INITIAL_SURFACE_PAYMENT};
