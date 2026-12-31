//! Host-owned intention verification. Provider suggestions and archived proof
//! flags never authorize adoption; every active obligation is replayed afresh.
mod archive;
mod bundle;
mod context;
mod evolution;
mod mapping;
mod owned;
mod owned_policy;
mod owned_transition;
use owned_transition::OwnedTransitionDecisionContext;
pub use owned_transition::OwnedWithdrawalSummary;
use owned::{ChangeAuthority, OwnedDecisionContext};
mod recovery;
#[cfg(test)]
mod current_scene_controls;
#[cfg(test)]
pub(crate) use current_scene_controls::CurrentScenePendingForTest;
mod replay;
use crate::product_contract::*;
use crate::product_runtime::{LocalRuntime, DRIVER_VERSION};
use crate::product_store::scope::{
    OwnedChoiceMode, PreparedOwnedScopedChangeV2, PreparedScopedChange, RetainedScene,
    ScopeCorrespondence, ScopedExecutionContext,
};
use crate::product_store::{PreparedAdoption, ProductStore, ProjectSnapshot, StoreError};
pub use archive::IntentArchive;
#[cfg(test)]
pub(crate) use archive::{owned_pair_frozen_oracle_for_test, with_owned_pair_lookups_for_test};

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LockedRetainedBoundaryForTest {
    WitnessRead, BeforeCurrent, ObservedReplay, AfterCurrent,
}
#[cfg(test)]
thread_local! {
    static LOCKED_RETAINED_HOOK: std::cell::RefCell<Option<Box<dyn FnMut(LockedRetainedBoundaryForTest)>>> =
        const { std::cell::RefCell::new(None) };
}
#[cfg(test)]
pub(crate) fn with_locked_retained_boundary_hook_for_test<T>(
    hook: impl FnMut(LockedRetainedBoundaryForTest) + 'static, run: impl FnOnce() -> T,
) -> T {
    struct Clear;
    impl Drop for Clear {
        fn drop(&mut self) { LOCKED_RETAINED_HOOK.with(|slot| { slot.borrow_mut().take(); }); }
    }
    LOCKED_RETAINED_HOOK.with(|slot| {
        assert!(slot.borrow().is_none());
        slot.replace(Some(Box::new(hook)));
    });
    let _clear = Clear;
    run()
}
#[cfg(test)]
fn locked_retained_boundary_for_test(point: LockedRetainedBoundaryForTest) {
    LOCKED_RETAINED_HOOK.with(|slot| {
        if let Some(hook) = slot.borrow_mut().as_mut() { hook(point); }
    });
}
#[cfg(test)]
thread_local! {
    static LOCKED_RETAINED_MATCHES: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}
#[cfg(test)]
pub(crate) fn locked_retained_matches_for_test() -> (usize, usize) {
    LOCKED_RETAINED_MATCHES.with(std::cell::Cell::get)
}

// Test-only observations of the existing production call boundaries. Pointer
// identity is diagnostic evidence only, never a substitute for archive equality.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RetainedSnapshotBorrowStage { Entry, BeforeCurrent, AfterCurrent }
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RetainedSnapshotBorrow {
    pub call: usize,
    pub scene_index: usize,
    pub locked: bool,
    pub stage: RetainedSnapshotBorrowStage,
    pub same_snapshot: bool,
    pub context_address: usize,
    pub current_address: usize,
    // Program, adoption, event, layer, decision counts; no graph clone.
    pub shape: (usize, usize, usize, Option<usize>, usize),
}
#[cfg(test)]
thread_local! {
    static RETAINED_SNAPSHOT_BORROWS: RefCell<Option<(usize, Vec<RetainedSnapshotBorrow>)>> =
        const { RefCell::new(None) };
}
#[cfg(test)]
pub(crate) fn with_retained_snapshot_borrows_for_test<T>(run: impl FnOnce() -> T) -> (T, Vec<RetainedSnapshotBorrow>) {
    struct Clear;
    impl Drop for Clear {
        fn drop(&mut self) { RETAINED_SNAPSHOT_BORROWS.with(|v| {v.borrow_mut().take();}); }
    }
    RETAINED_SNAPSHOT_BORROWS.with(|v| {
        assert!(v.borrow().is_none());
        v.replace(Some((0, Vec::new())));
    });
    let _clear = Clear;
    let result = run();
    let observations = RETAINED_SNAPSHOT_BORROWS.with(|v| v.borrow_mut().take().unwrap().1);
    (result, observations)
}
#[cfg(test)]
struct RetainedBorrowObserver { call: Option<usize>, locked: bool, scene_index: usize }
#[cfg(test)]
fn retained_snapshot_borrow_for_test(context: &ScopedExecutionContext, current: &ProjectSnapshot, locked: bool, scene_index: usize) -> RetainedBorrowObserver {
    let call = RETAINED_SNAPSHOT_BORROWS.with(|v| {
        v.borrow_mut().as_mut().map(|(next, _)| { *next += 1; *next })
    });
    let observer = RetainedBorrowObserver { call, locked, scene_index };
    observer.record(RetainedSnapshotBorrowStage::Entry, context, current);
    observer
}
#[cfg(test)]
impl RetainedBorrowObserver {
    fn record(&self, stage: RetainedSnapshotBorrowStage, context: &ScopedExecutionContext, current: &ProjectSnapshot) {
        if let Some(call) = self.call {
            let context_snapshot = context.current_snapshot();
            let layers = match &current.scope {
                crate::product_store::scope::ScopeEnvelope::OwnedV2(state) => Some(state.layers.len()),
                _ => None,
            };
            let observation = RetainedSnapshotBorrow {
                call, scene_index: self.scene_index, locked: self.locked, stage,
                same_snapshot: std::ptr::eq(context_snapshot, current),
                context_address: context_snapshot as *const ProjectSnapshot as usize,
                current_address: current as *const ProjectSnapshot as usize,
                shape: (current.programs.len(), current.adoptions.len(), current.data.events.len(), layers, current.decisions.decisions.len()),
            };
            RETAINED_SNAPSHOT_BORROWS.with(|v| {
                if let Some((_, observations)) = v.borrow_mut().as_mut() { observations.push(observation); }
            });
        }
    }
}

pub(crate) use bundle::upgrade_bundle_binding;
pub(crate) use bundle::validate_bundle_with_archive;
pub use bundle::{validate_bundle, IntentionBundle};
pub use context::VerifiedDiscoveryScene;
pub use evolution::{EvolutionDraft, ReconciliationRequest};
pub use mapping::ImplementationMapping;
use mapping::Mapping;
use recovery::{validate_withdrawal_delta, validate_withdrawal_history};
#[cfg(test)]
pub(crate) use replay::execute_admitted;
use replay::*;
pub use replay::{accept_scene, scope_match, AcceptedScene, ScopeAssessment};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
type Result<T> = std::result::Result<T, DecisionError>;
#[derive(Debug)]
pub enum DecisionError {
    Invalid(String),
    Unverified(String),
    Archive(String),
    Runtime(AdapterError),
    Store(StoreError),
}
impl fmt::Display for DecisionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for DecisionError {}
impl From<ContractError> for DecisionError {
    fn from(e: ContractError) -> Self {
        Self::Invalid(e.to_string())
    }
}
impl From<AdapterError> for DecisionError {
    fn from(e: AdapterError) -> Self {
        Self::Runtime(e)
    }
}
impl From<StoreError> for DecisionError {
    fn from(e: StoreError) -> Self {
        Self::Store(e)
    }
}
fn invalid(s: &str) -> DecisionError {
    DecisionError::Invalid(s.into())
}
/// A concrete choice stays concrete even when additional predicates are supplied.
/// PropertiesOnly is a separate, explicit host/user choice, never inferred by a model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntentionBinding {
    #[default]
    ObservedOutcome,
    PropertiesOnly,
}
#[derive(Clone, Debug)]
pub struct Choice {
    pub id: Id,
    pub request: String,
    pub rationale: Option<String>,
    pub scope: DecisionScope,
    pub outcome: DecisionOutcome,
    pub obligations: Vec<AcceptedProperty>,
    pub binding: IntentionBinding,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckDisposition {
    Ready,
    RepairRequired,
    Unverified,
}
#[derive(Clone, Debug)]
pub struct CheckReport {
    pub checks: Vec<DecisionCheck>,
    pub runs: Vec<RunEvidence>,
    pub disposition: CheckDisposition,
    pub business_questions: usize,
}
impl CheckReport {
    fn empty() -> Self {
        Self {
            checks: vec![],
            runs: vec![],
            disposition: CheckDisposition::Ready,
            business_questions: 0,
        }
    }
    fn add(&mut self, check: DecisionCheck) {
        if matches!(check.state, CheckState::Violated | CheckState::Failed) {
            self.disposition = CheckDisposition::RepairRequired;
        } else if !matches!(check.state, CheckState::Satisfied | CheckState::Outside)
            && self.disposition != CheckDisposition::RepairRequired
        {
            self.disposition = CheckDisposition::Unverified;
        }
        self.checks.push(check);
    }
}
#[derive(Default)]
struct SceneCoverage {
    applicable: BTreeSet<Id>,
    boundary: crate::product_store::scope::OwnedBoundaryCoverage,
    refresh_admission: bool,
}
/// Kept opaque: only this host can prepare it, and commit repeats the checks.
pub struct VerifiedChange {
    authority: ChangeAuthority,
    correspondences: BTreeMap<Digest, ScopeCorrespondence>,
    prepared: PreparedAdoption,
    revision: u64,
    target: CapturedProgram,
    decisions: DecisionGraph,
    mappings: Vec<ImplementationMapping>,
    report: CheckReport,
    expected_snapshot: Digest,
    runtime: RuntimeCapabilities,
    limits: RuntimeLimits,
}
impl VerifiedChange {
    #[cfg(test)]
    pub(crate) fn writer_adoption_inputs_for_test(
        &self,
    ) -> Option<(&CompatibilityReport, &DecisionGraph, bool)> {
        match &self.authority {
            ChangeAuthority::Owned(owned) if matches!(&owned.mode, OwnedChoiceMode::Activate) =>
                Some((owned.prepared.writer_compatibility_for_test(), &self.decisions, true)),
            ChangeAuthority::OwnedTransition(context) =>
                Some((context.prepared.writer_compatibility_for_test(), &self.decisions, false)),
            _ => None,
        }
    }
    #[cfg(test)]
    pub(crate) fn writer_manifest_for_test(&self) -> Option<&crate::product_store::scope::OwnedCompositionV2> {
        match &self.authority {
            ChangeAuthority::Owned(owned) => Some(owned.prepared.writer_manifest_for_test()),
            ChangeAuthority::OwnedTransition(context) => Some(context.prepared.writer_manifest_for_test()),
            _ => None,
        }
    }
    #[cfg(test)]
    pub(crate) fn writer_layer_for_test(&self) -> Option<&crate::product_store::scope::OwnedLayerV2> {
        match &self.authority {
            ChangeAuthority::Owned(owned) => Some(owned.prepared.writer_layer_for_test()),
            _ => None,
        }
    }
    #[cfg(test)]
    pub(crate) fn writer_initialization_for_test(&self) -> Option<&crate::product_store::scope::OwnedInitializationV2> {
        match &self.authority {
            ChangeAuthority::Owned(owned) => Some(owned.prepared.writer_initialization_for_test()),
            _ => None,
        }
    }
    #[cfg(test)]
    pub(crate) fn writer_rehearsal_compatibility_for_test(&self) -> Option<&CompatibilityReport> {
        match &self.authority {
            ChangeAuthority::Owned(owned) if matches!(&owned.mode, OwnedChoiceMode::Record(_)) =>
                Some(owned.prepared.writer_compatibility_for_test()),
            _ => None,
        }
    }
    pub fn report(&self) -> &CheckReport {
        &self.report
    }
    pub fn plan(&self) -> &AdoptionPlan {
        self.prepared.plan()
    }
    pub fn candidate(&self) -> &CapturedProgram {
        &self.target
    }
}
#[derive(PartialEq, Eq)]
struct AdmissionKey {
    current: ProjectSnapshot,
    prepared: Option<PreparedScopedChange>,
    rehearsal: Option<(Vec<PreparedScopedChange>, Vec<Id>)>,
    correspondences: BTreeMap<Digest, ScopeCorrespondence>,
    owned: Option<OwnedDecisionContext>,
    owned_transition: Option<OwnedTransitionDecisionContext>,
    limits: RuntimeLimits,
    runtime: RuntimeCapabilities,
    driver: &'static str,
    scope_verifier: u32,
    owned_lowerings: [u32;2],
}
struct AdmissionCache {
    key: AdmissionKey,
    context: ScopedExecutionContext,
}
pub struct DecisionEngine<R: RuntimeAdapter> {
    runtime: R,
    archive: IntentArchive,
    limits: RuntimeLimits,
    pending_scope: RefCell<Option<PreparedScopedChange>>,
    pending_owned: RefCell<Option<OwnedDecisionContext>>,
    pending_owned_transition: RefCell<Option<OwnedTransitionDecisionContext>>,
    pending_rehearsal: RefCell<Option<(Vec<PreparedScopedChange>, Vec<Id>)>>,
    pending_correspondences: RefCell<BTreeMap<Digest, ScopeCorrespondence>>,
    // One immutable admission result; every lookup still freshly loads and
    // verifies CURRENT and its complete on-disk snapshot before comparing keys.
    admission_cache: RefCell<Option<AdmissionCache>>,
    #[cfg(test)]
    admission_hits: std::cell::Cell<usize>,
    #[cfg(test)]
    admission_builds: std::cell::Cell<usize>,
}
impl<R: RuntimeAdapter> DecisionEngine<R> {
    pub fn new(runtime: R, archive: IntentArchive) -> Self {
        Self {
            runtime,
            archive,
            limits: RuntimeLimits::default(),
            pending_scope: RefCell::new(None),
            pending_owned: RefCell::new(None),
            pending_owned_transition: RefCell::new(None),
            pending_rehearsal: RefCell::new(None),
            pending_correspondences: RefCell::new(BTreeMap::new()),
            admission_cache: RefCell::new(None),
            #[cfg(test)]
            admission_hits: std::cell::Cell::new(0),
            #[cfg(test)]
            admission_builds: std::cell::Cell::new(0),
        }
    }
    /// Read the recorded promise kind for presentation; this is not execution proof.
    pub fn intention_binding(&self, decision: &ScopedDecision) -> Result<IntentionBinding> {
        decision.validate()?;
        validate_scene_bindings(decision, &self.archive.load(&decision.witness)?)
    }
    pub fn current_mappings(
        &self,
        current: &ProjectSnapshot,
    ) -> Result<Vec<ImplementationMapping>> {
        self.mappings_for(current, current.program()?)
    }
    fn mappings_for(
        &self,
        current: &ProjectSnapshot,
        target: &CapturedProgram,
    ) -> Result<Vec<ImplementationMapping>> {
        match current
            .adoptions
            .iter()
            .rev()
            .find(|a| a.plan.target == target.artifact)
            .and_then(|a| a.plan.evidence.first())
        {
            Some(digest) => self.archive.load_mappings(digest, &target.artifact),
            None => Ok(vec![]),
        }
    }
    fn scope_context(&self) -> Result<ScopedExecutionContext> {
        let (current, validated_registry) = match self.archive.snapshot_with_validated_registry() {
            Ok(current) => current,
            Err(error) => {
                self.clear_admission_cache();
                return Err(error);
            }
        };
        let key = AdmissionKey {
            current,
            prepared: self.pending_scope.borrow().clone(),
            rehearsal: self.pending_rehearsal.borrow().clone(),
            correspondences: self.pending_correspondences.borrow().clone(),
            owned: self.pending_owned.borrow().clone(),
            owned_transition: self.pending_owned_transition.borrow().clone(),
            limits: self.limits.clone(),
            runtime: self.runtime.capabilities(),
            driver: DRIVER_VERSION,
            scope_verifier: crate::product_store::scope::SCOPE_VERIFIER_REVISION,
            owned_lowerings: crate::product_store::scope::SUPPORTED_OWNED_LOWERINGS,
        };
        if let Some(transition) = &key.owned_transition {
            transition.prepared.check_basis(&key.current)?;
            if key.owned.is_some() || key.prepared.is_some() || key.rehearsal.is_some() || !key.correspondences.is_empty() {
                return Err(invalid("owned transition and other authority cannot coexist"));
            }
        }
        if let Some(owned) = &key.owned {
            owned.prepared.check_basis(&key.current)?;
            if key.prepared.is_some() || key.rehearsal.is_some() || !key.correspondences.is_empty()
            {
                return Err(invalid(
                    "owned and scalar decision authority cannot coexist",
                ));
            }
        }
        if let Some(cached) = self.admission_cache.borrow().as_ref() {
            if cached.key == key {
                #[cfg(test)]
                self.admission_hits.set(self.admission_hits.get() + 1);
                return Ok(cached.context.clone());
            }
        }
        self.clear_admission_cache();
        #[cfg(test)]
        self.admission_builds.set(self.admission_builds.get() + 1);
        let context = if let Some(transition) = &key.owned_transition {
            if transition.current_scene {
                ScopedExecutionContext::owned_transition_current(&key.current,&transition.prepared,transition.next.as_ref())?
            } else {
                ScopedExecutionContext::owned_transition_prepared(&key.current,&transition.prepared,transition.next.as_ref())?
            }
        } else if let Some(owned) = &key.owned {
            ScopedExecutionContext::owned_prepared(
                &key.current,
                &owned.prepared,
                owned.next.as_ref(),
                &owned.mode,
            )?
        } else if let Some(prepared) = &key.prepared {
            if key.rehearsal.is_some() {
                return Err(invalid(
                    "rehearsal retention and activation cannot share an authority context",
                ));
            }
            ScopedExecutionContext::prepared(&key.current, prepared)?
        } else if let Some((prepared, _)) = &key.rehearsal {
            ScopedExecutionContext::rehearsals(&key.current, prepared)?
        } else {
            match &validated_registry {
                Some(validated) => ScopedExecutionContext::committed_with_validated_registry(validated)?,
                None => ScopedExecutionContext::committed(&key.current)?,
            }
        };
        let context = context.with_correspondences(&key.correspondences)?;
        self.admission_cache.replace(Some(AdmissionCache {
            key,
            context: context.clone(),
        }));
        Ok(context)
    }
    fn clear_admission_cache(&self) {
        self.admission_cache.replace(None);
    }
    #[cfg(test)]
    pub(crate) fn scope_cache_stats(&self) -> (usize, usize) {
        (self.admission_hits.get(), self.admission_builds.get())
    }
    pub(crate) fn retained_replay_context(
        &self,
        current: &ProjectSnapshot,
    ) -> Result<ScopedExecutionContext> {
        if self.pending_scope.borrow().is_some()
            || self.pending_owned.borrow().is_some()
            || self.pending_owned_transition.borrow().is_some()
            || self.pending_rehearsal.borrow().is_some()
            || self.archive.snapshot()? != *current
        {
            return Err(invalid(
                "retained replay context does not match the committed snapshot",
            ));
        }
        self.scope_context()
    }
    fn compare_outcome(
        &self,
        expected: &AcceptedScene,
        actual_source: &CapturedProgram,
        actual: &[Observation],
        mapping: &Mapping,
    ) -> Result<Option<bool>> {
        let context = self.scope_context()?;
        same_outcome(
            expected.observations(),
            actual,
            mapping,
            &context.provenance_columns(expected.program())?,
            &context.provenance_columns(actual_source)?,
        )
    }
    fn execute_scene(
        &self,
        program: &CapturedProgram,
        scenario: &ScenarioSpec,
        graph: &DecisionGraph,
        limits: RuntimeLimits,
        id: &str,
    ) -> Result<(RunEvidence, Vec<ScopeContext>)> {
        let context = self.scope_context()?;
        self.execute_scene_in_context(program, scenario, graph, limits, id, &context)
    }
    fn execute_scene_in_context(
        &self,
        program: &CapturedProgram,
        scenario: &ScenarioSpec,
        graph: &DecisionGraph,
        limits: RuntimeLimits,
        id: &str,
        context: &ScopedExecutionContext,
    ) -> Result<(RunEvidence, Vec<ScopeContext>)> {
        execute_admitted(
            &self.runtime,
            program,
            scenario,
            graph,
            limits,
            id,
            Some(context),
        )
    }
    fn refresh_scope_context(
        &self, context: &mut ScopedExecutionContext,
        locked: Option<&crate::product_store::LockedCurrent<'_>>,
    ) -> Result<bool> {
        if let Some(locked) = locked {
            match self.archive.matches_locked_current(locked, context.current_snapshot()) {
                Ok(true) => return Ok(false),
                Ok(false) => { *context = self.scope_context()?; return Ok(true); }
                Err(error) => { self.clear_admission_cache(); return Err(error); }
            }
        }
        let current = match self.archive.snapshot() {
            Ok(current) => current,
            Err(error) => {
                self.clear_admission_cache();
                return Err(error);
            }
        };
        if context.require_current_scene_snapshot(&current).is_err() {
            *context = self.scope_context()?;
            return Ok(true);
        }
        Ok(false)
    }
    fn execute_mapped_scene(
        &self,
        source: &CapturedProgram,
        original: &ScenarioSpec,
        target: &CapturedProgram,
        mapped: &ScenarioSpec,
        graph: &DecisionGraph,
        limits: RuntimeLimits,
        id: &str,
    ) -> Result<(RunEvidence, Vec<ScopeContext>, ScenarioSpec)> {
        let (context, actual) = self
            .scope_context()?
            .project_scenario(source, original, target, mapped)?;
        self.pending_correspondences
            .borrow_mut()
            .extend(context.correspondence_proofs());
        let (run, contexts) = execute_admitted(
            &self.runtime,
            target,
            &actual,
            graph,
            limits,
            id,
            Some(&context),
        )?;
        Ok((run, contexts, actual))
    }
    fn execute_retained_owned_scene<'a>(
        &self,
        decision: &ScopedDecision,
        scene: &'a AcceptedScene,
        target: &CapturedProgram,
        graph: &DecisionGraph,
        id: &str,
        context: &ScopedExecutionContext,
        scene_index: usize,
        decision_scenes: &'a [AcceptedScene],
        retained_archive: &mut Option<archive::RetainedArchive<'a>>,
        locked: Option<&crate::product_store::LockedCurrent<'_>>,
    ) -> Result<(RunEvidence, Vec<ScopeContext>, ScenarioSpec)> {
        let current = context.current_snapshot();
        #[cfg(test)]
        let borrowed_observer = retained_snapshot_borrow_for_test(context, current, locked.is_some(), scene_index);
        let token = if current.decisions.decisions.contains(decision) {
            if retained_archive.is_none() {
                *retained_archive = Some(self.archive.retained_archive(
                    current,
                    decision,
                    decision_scenes,
                )?);
            }
            self.archive.retained_scene_from_archive(
                current,
                decision,
                scene,
                scene_index,
                retained_archive.as_ref().expect("retained archive was prepared"),
            )?
        } else {
            self.archive.retained_scene(current, decision, scene)?
        };
        #[cfg(test)]
        borrowed_observer.record(RetainedSnapshotBorrowStage::BeforeCurrent, context, current);
        #[cfg(test)]
        if locked.is_some() { locked_retained_boundary_for_test(LockedRetainedBoundaryForTest::BeforeCurrent); }
        #[cfg(test)]
        let exact_matches = ProductStore::locked_current_matches_for_test();
        if !self.archive.matches_current(current, locked)? {
            return Err(invalid("retained scene snapshot changed"));
        }
        #[cfg(test)]
        if ProductStore::locked_current_matches_for_test() > exact_matches {
            LOCKED_RETAINED_MATCHES.with(|count| {
                let (before, after) = count.get();
                count.set((before + 1, after));
            });
        }
        let cancelled = self
            .runtime
            .cancellation_token()
            .unwrap_or_else(|| std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)));
        let (actual, admission) = context.project_retained_scene(&token, target, graph, cancelled)?;
        let (run, contexts) = execute_admitted(
            &self.runtime,
            target,
            &actual,
            graph,
            self.limits.clone(),
            id,
            Some(admission.as_ref()),
        )?;
        #[cfg(test)]
        if locked.is_some() {
            if run.state == EvidenceState::Observed && !run.trace.is_empty() && !run.observations.is_empty() {
                locked_retained_boundary_for_test(LockedRetainedBoundaryForTest::ObservedReplay);
            }
            locked_retained_boundary_for_test(LockedRetainedBoundaryForTest::AfterCurrent);
        }
        #[cfg(test)]
        borrowed_observer.record(RetainedSnapshotBorrowStage::AfterCurrent, context, current);
        #[cfg(test)]
        let exact_matches = ProductStore::locked_current_matches_for_test();
        if !self.archive.matches_current(current, locked)? {
            return Err(invalid("saved work changed during retained scene replay"));
        }
        #[cfg(test)]
        if ProductStore::locked_current_matches_for_test() > exact_matches {
            LOCKED_RETAINED_MATCHES.with(|count| {
                let (before, after) = count.get();
                count.set((before, after + 1));
            });
        }
        Ok((run, contexts, actual))
    }
    #[cfg(test)]
    pub(crate) fn run_one_locked_retained_scene_for_test(
        &self, store: &ProductStore, expected: &ProjectSnapshot, decision: &ScopedDecision,
    ) -> Result<RunEvidence> {
        let scenes = self.archive.accepted_scenes(decision)?;
        let context = ScopedExecutionContext::committed(expected)?;
        store.with_locked_current_for_test(|locked, current| {
            assert_eq!(current, expected);
            self.execute_retained_owned_scene(
                decision, &scenes[0], current.program()?, &current.decisions, "retained-boundary-test",
                &context, 0, &scenes, &mut None, Some(locked),
            ).map(|(run, _, _)| run)
        })
    }
    fn capture_mapped_scene(
        &self,
        source: &CapturedProgram,
        original: &ScenarioSpec,
        target: &CapturedProgram,
        mapped: &ScenarioSpec,
        disclosure: Disclosure,
        limits: RuntimeLimits,
    ) -> Result<(AcceptedScene, Vec<ScopeContext>)> {
        let (run, contexts, actual) = self.execute_mapped_scene(
            source,
            original,
            target,
            mapped,
            &empty_graph(),
            limits,
            "accepted",
        )?;
        if run.state != EvidenceState::Observed {
            return Err(invalid("mapped accepted scene must execute completely"));
        }
        Ok((
            AcceptedScene {
                program: target.clone(),
                scenario: actual,
                evidence: run,
                disclosure,
                bind_outcome: true,
            },
            contexts,
        ))
    }
    pub fn accept_current_scene(
        &self,
        current: &ProjectSnapshot,
        scenario: &ScenarioSpec,
        disclosure: Disclosure,
    ) -> Result<AcceptedScene> {
        if matches!(
            &current.scope,
            crate::product_store::scope::ScopeEnvelope::OwnedV2(_)
        ) {
            if !self.pending_correspondences.borrow().is_empty() {
                return Err(invalid(
                    "retained replay context does not match the committed snapshot",
                ));
            }
            let context = self.retained_replay_context(current)?;
            context.require_current_scene_snapshot(current)?;
            let program = current.program()?;
            context.verify_seed(program, &scenario.seed, scenario.clock_day)?;
            let (run, _) = execute_admitted(
                &self.runtime,
                program,
                scenario,
                &current.decisions,
                self.limits.clone(),
                "accepted",
                Some(&context),
            )?;
            if run.state != EvidenceState::Observed {
                return Err(invalid("accepted scene must execute completely"));
            }
            if self.archive.snapshot()? != *current {
                return Err(invalid("saved work changed during current scene replay"));
            }
            return Ok(AcceptedScene {
                program: program.clone(),
                scenario: scenario.clone(),
                evidence: run,
                disclosure,
                bind_outcome: true,
            });
        }
        ScopedExecutionContext::committed(current)?.verify_seed(
            current.program()?,
            &scenario.seed,
            scenario.clock_day,
        )?;
        Ok(self
            .capture_admitted_scene(
                current.program()?,
                scenario,
                disclosure,
                self.limits.clone(),
            )?
            .0)
    }
    fn capture_admitted_scene(
        &self,
        program: &CapturedProgram,
        scenario: &ScenarioSpec,
        disclosure: Disclosure,
        limits: RuntimeLimits,
    ) -> Result<(AcceptedScene, Vec<ScopeContext>)> {
        let (run, contexts) =
            self.execute_scene(program, scenario, &empty_graph(), limits, "accepted")?;
        if run.state != EvidenceState::Observed {
            return Err(invalid("accepted scene must execute completely"));
        }
        Ok((
            AcceptedScene {
                program: program.clone(),
                scenario: scenario.clone(),
                evidence: run,
                disclosure,
                bind_outcome: true,
            },
            contexts,
        ))
    }
    fn with_correspondences<T>(
        &self,
        proofs: BTreeMap<Digest, ScopeCorrespondence>,
        f: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        self.clear_admission_cache();
        let old = self.pending_correspondences.replace(proofs);
        let result = f();
        self.pending_correspondences.replace(old);
        self.clear_admission_cache();
        result
    }
    fn with_scoped<T>(
        &self,
        prepared: Option<PreparedScopedChange>,
        f: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let proofs = prepared
            .as_ref()
            .map(|p| p.correspondences.clone())
            .unwrap_or_default();
        let old = self.pending_scope.replace(prepared);
        let result = self.with_correspondences(proofs, f);
        self.pending_scope.replace(old);
        result
    }
    fn with_rehearsal<T>(
        &self,
        rehearsal: Option<(Vec<PreparedScopedChange>, Vec<Id>)>,
        f: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let mut proofs = self.pending_correspondences.borrow().clone();
        if let Some((prepared, _)) = &rehearsal {
            for p in prepared {
                for (id, proof) in &p.correspondences {
                    if proofs.get(id).is_some_and(|prior| prior != proof) {
                        return Err(invalid("conflicting rehearsal correspondence"));
                    }
                    proofs.insert(id.clone(), proof.clone());
                }
            }
        }
        let old = self.pending_rehearsal.replace(rehearsal);
        let result = self.with_correspondences(proofs, f);
        self.pending_rehearsal.replace(old);
        result
    }
    /// Record a nonbinary preference about two actually experienced verified
    /// implementations. Pending scope stays descriptive; no effect is adopted.
    pub fn prepare_rehearsed_choice(
        &self,
        store: &ProductStore,
        prepared: PreparedScopedChange,
        choice: Choice,
        scenes: Vec<AcceptedScene>,
        resolves: &[Id],
        id: &str,
    ) -> Result<VerifiedChange> {
        let current = store.load()?;
        ScopedExecutionContext::rehearsed(&current, &prepared)?;
        if !matches!(
            choice.outcome,
            DecisionOutcome::EitherAcceptable
                | DecisionOutcome::BothNeeded
                | DecisionOutcome::NeitherFits
                | DecisionOutcome::Deferred
        ) || prepared.target().artifact == current.program()?.artifact
            || !scenes
                .iter()
                .any(|scene| scene.program == *current.program().expect("validated source"))
            || !scenes
                .iter()
                .any(|scene| scene.program == *prepared.target())
            || scenes.iter().any(|scene| {
                scene.program != *current.program().expect("validated source")
                    && scene.program != *prepared.target()
            })
        {
            return Err(invalid("retained nonbinary rehearsal needs both exact experienced source-qualified alternatives"));
        }
        let recorded = vec![choice.id.clone()];
        self.with_rehearsal(Some((vec![prepared], recorded)), || {
            self.prepare_choice_resolving(store, current.program()?, choice, scenes, resolves, id)
        })
    }
    /// Experience two prospective managed designs without installing either.
    /// The shared scene uses one authenticated current business seed. Runtime
    /// start independently performs each target's checked additive schema merge.
    pub fn accept_paired_scoped_scenes(
        &self,
        store: &ProductStore,
        first: &PreparedScopedChange,
        second: &PreparedScopedChange,
        scenario: &ScenarioSpec,
        disclosure: Disclosure,
    ) -> Result<[AcceptedScene; 2]> {
        let current = store.load()?;
        let context = ScopedExecutionContext::rehearsed_pair(&current, first, second)?;
        if scenario.seed != current.data || scenario.clock_day != current.clock_day {
            return Err(invalid(
                "paired experience needs the exact frozen business seed and day",
            ));
        }
        for target in [first.target(), second.target()] {
            scenario.validate(&target.program)?;
            context.verify_seed(target, &scenario.seed, scenario.clock_day)?;
        }
        self.with_rehearsal(Some((vec![first.clone(), second.clone()], vec![])), || {
            Ok([
                self.capture_admitted_scene(
                    first.target(),
                    scenario,
                    disclosure,
                    self.limits.clone(),
                )?
                .0,
                self.capture_admitted_scene(
                    second.target(),
                    scenario,
                    disclosure,
                    self.limits.clone(),
                )?
                .0,
            ])
        })
    }
    pub fn prepare_paired_rehearsed_choice(
        &self,
        store: &ProductStore,
        first: PreparedScopedChange,
        second: PreparedScopedChange,
        choice: Choice,
        scenes: Vec<AcceptedScene>,
        resolves: &[Id],
        id: &str,
    ) -> Result<VerifiedChange> {
        let current = store.load()?;
        ScopedExecutionContext::rehearsed_pair(&current, &first, &second)?;
        if !matches!(
            choice.outcome,
            DecisionOutcome::EitherAcceptable
                | DecisionOutcome::BothNeeded
                | DecisionOutcome::NeitherFits
                | DecisionOutcome::Deferred
        ) || scenes.len() != 2
            || scenes[0].program != *first.target()
            || scenes[1].program != *second.target()
            || scenes[0].scenario != scenes[1].scenario
            || scenes[0].scenario.seed != current.data
            || scenes[0].scenario.clock_day != current.clock_day
        {
            return Err(invalid("paired nonbinary choice needs both exact prospective outcomes on the same frozen input"));
        }
        let recorded = vec![choice.id.clone()];
        self.with_rehearsal(Some((vec![first, second], recorded)), || {
            self.prepare_choice_resolving(store, current.program()?, choice, scenes, resolves, id)
        })
    }
    /// Experience the current executable on the same authenticated copied
    /// input as a prospective scoped alternative; no live data is initialized.
    pub fn accept_prepared_current_scene(
        &self,
        store: &ProductStore,
        prepared: &PreparedScopedChange,
        scenario: &ScenarioSpec,
        disclosure: Disclosure,
    ) -> Result<AcceptedScene> {
        let current = store.load()?;
        ScopedExecutionContext::prepared(&current, prepared)?;
        self.with_scoped(Some(prepared.clone()), || {
            Ok(self
                .capture_admitted_scene(
                    current.program()?,
                    scenario,
                    disclosure,
                    self.limits.clone(),
                )?
                .0)
        })
    }
    pub fn accept_scoped_scene(
        &self,
        store: &ProductStore,
        prepared: &PreparedScopedChange,
        scenario: &ScenarioSpec,
        disclosure: Disclosure,
    ) -> Result<AcceptedScene> {
        ScopedExecutionContext::prepared(&store.load()?, prepared)?;
        self.with_scoped(Some(prepared.clone()), || {
            Ok(self
                .capture_admitted_scene(
                    prepared.target(),
                    scenario,
                    disclosure,
                    self.limits.clone(),
                )?
                .0)
        })
    }
    pub fn prepare_scoped_choice(
        &self,
        store: &ProductStore,
        prepared: PreparedScopedChange,
        choice: Choice,
        scenes: Vec<AcceptedScene>,
        id: &str,
    ) -> Result<VerifiedChange> {
        self.prepare_scoped_choice_resolving(store, prepared, choice, scenes, &[], id)
    }
    /// Resolve exact pending choices through the same frozen scoped target.
    /// Historical decisions are superseded only by the unchanged resolution gate.
    pub fn prepare_scoped_resolution(
        &self,
        store: &ProductStore,
        prepared: PreparedScopedChange,
        choice: Choice,
        scenes: Vec<AcceptedScene>,
        resolves: &[Id],
        id: &str,
    ) -> Result<VerifiedChange> {
        if resolves.is_empty() {
            return Err(invalid("resolution needs exact pending decision IDs"));
        }
        self.prepare_scoped_choice_resolving(store, prepared, choice, scenes, resolves, id)
    }
    fn prepare_scoped_choice_resolving(
        &self,
        store: &ProductStore,
        prepared: PreparedScopedChange,
        choice: Choice,
        scenes: Vec<AcceptedScene>,
        resolves: &[Id],
        id: &str,
    ) -> Result<VerifiedChange> {
        if prepared.operation_id() != id
            || choice.scope != *prepared.scope()
            || !matches!(&choice.outcome,DecisionOutcome::Accept{artifact} if artifact==&prepared.target().artifact.program_digest)
        {
            return Err(invalid(
                "scoped choice must name the exact experienced compiled result and frozen scope",
            ));
        }
        let target = prepared.target().clone();
        self.with_scoped(Some(prepared), || {
            self.prepare_choice_resolving(store, &target, choice, scenes, resolves, id)
        })
    }
    pub fn prepare_managed_change(
        &self,
        store: &ProductStore,
        prepared: PreparedScopedChange,
        mappings: &[SemanticMapping],
        id: &str,
    ) -> Result<VerifiedChange> {
        if prepared.operation_id() != id {
            return Err(invalid("managed preparation operation mismatch"));
        }
        let target = prepared.target().clone();
        self.with_scoped(Some(prepared), || {
            self.prepare_change(store, &target, mappings, id)
        })
    }
    pub fn check_current(&self, current: &ProjectSnapshot) -> Result<CheckReport> {
        validate_withdrawal_history(current)?;
        self.check_bound(
            &current.decisions,
            current.program()?,
            &self.current_mappings(current)?,
        )
    }
    pub fn check_all(
        &self,
        graph: &DecisionGraph,
        target: &CapturedProgram,
        mappings: &[SemanticMapping],
    ) -> Result<CheckReport> {
        let mappings = self.bind_mappings(graph, target, mappings)?;
        self.check_bound(graph, target, &mappings)
    }
    fn bind_mappings(
        &self,
        graph: &DecisionGraph,
        target: &CapturedProgram,
        proposed: &[SemanticMapping],
    ) -> Result<Vec<ImplementationMapping>> {
        let sources = self.accepted_sources(graph)?;
        let mut seen = BTreeSet::new();
        for m in proposed {
            if m.from.kind != m.to.kind
                || !m.to.exists_in(&target.program)
                || !seen.insert(canonical_bytes(&m.from)?)
                || !sources.iter().any(|p| m.from.exists_in(&p.program))
            {
                return Err(invalid(
                    "mapping is ambiguous or not bound to accepted source and target semantics",
                ));
            }
        }
        Ok(sources
            .iter()
            .filter(|p| p.artifact.program_digest != target.artifact.program_digest)
            .filter_map(|p| {
                let mappings: Vec<_> = proposed
                    .iter()
                    .filter(|m| m.from.exists_in(&p.program))
                    .cloned()
                    .collect();
                (!mappings.is_empty()).then(|| ImplementationMapping {
                    source_program: p.artifact.program_digest.clone(),
                    mappings,
                    scenarios: vec![],
                })
            })
            .collect())
    }
    fn accepted_sources(&self, graph: &DecisionGraph) -> Result<Vec<CapturedProgram>> {
        let mut sources = vec![];
        for d in &graph.decisions {
            let scenes = self.archive.load(&d.witness)?;
            validate_scene_bindings(d, &scenes)?;
            for scene in scenes {
                if !sources.iter().any(|p: &CapturedProgram| {
                    p.artifact.program_digest == scene.program.artifact.program_digest
                }) {
                    sources.push(scene.program);
                }
            }
        }
        Ok(sources)
    }
    fn check_bound(
        &self,
        graph: &DecisionGraph,
        target: &CapturedProgram,
        mappings: &[ImplementationMapping],
    ) -> Result<CheckReport> {
        self.check_bound_at_current(graph, target, mappings, None)
    }

    fn check_bound_at_current(
        &self, graph: &DecisionGraph, target: &CapturedProgram,
        mappings: &[ImplementationMapping],
        locked: Option<&crate::product_store::LockedCurrent<'_>>,
    ) -> Result<CheckReport> {
        let mut scoped = self.scope_context()?;
        scoped.admit_target(target)?;
        graph.validate()?;
        target.validate()?;
        self.runtime.validate(target)?;
        // Reuse each immutable witness bundle across mapping checks and the
        // active-decision replay below.
        let mut scenes_by_witness = BTreeMap::new();
        let mut sources = vec![];
        for decision in &graph.decisions {
            if !scenes_by_witness.contains_key(&decision.witness) {
                scenes_by_witness.insert(
                    decision.witness.clone(),
                    self.archive.load(&decision.witness)?,
                );
            }
            let scenes = scenes_by_witness
                .get(&decision.witness)
                .expect("witness scenes were just loaded");
            validate_scene_bindings(decision, scenes)?;
            for scene in scenes {
                if !sources.iter().any(|p: &CapturedProgram| {
                    p.artifact.program_digest == scene.program.artifact.program_digest
                }) {
                    sources.push(scene.program.clone());
                }
            }
        }
        let mut seen = BTreeSet::new();
        for bound in mappings {
            if !seen.insert(&bound.source_program) {
                return Err(invalid("ambiguous accepted source mapping"));
            }
            let source = sources
                .iter()
                .find(|p| p.artifact.program_digest == bound.source_program)
                .ok_or_else(|| invalid("mapping has no accepted source program"))?;
            Mapping::new(&source.program, &target.program, &bound.mappings)?;
            let mut seen_scenes = BTreeSet::new();
            for replacement in &bound.scenarios {
                if replacement
                    .source_program
                    .as_ref()
                    .is_some_and(|p| p != &bound.source_program)
                {
                    return Err(invalid(
                        "stored scenario mapping disagrees with its accepted source program",
                    ));
                }
                if !seen_scenes.insert(&replacement.original) {
                    return Err(invalid("ambiguous scenario replacement"));
                }
                let mut original = None;
                for d in &graph.decisions {
                    let scenes = scenes_by_witness
                        .get(&d.witness)
                        .expect("decision witness scenes were preloaded");
                    for scene in scenes {
                        if scene.program.artifact.program_digest == bound.source_program
                            && scene.scenario.identity()? == replacement.original
                        {
                            original = Some(scene.scenario.clone());
                        }
                    }
                }
                original.ok_or_else(|| invalid("replacement has no accepted source scenario"))?;
                // Target inputs are checked when the scoped obligation applies.
                // An obsolete bridge cannot impose requirements on retired/outside scenes.
            }
        }
        let mut report = CheckReport::empty();
        for decision in graph
            .decisions
            .iter()
            .filter(|d| d.status == DecisionStatus::Active)
        {
            let scenes = scenes_by_witness
                .get(&decision.witness)
                .expect("active decision witness scenes were preloaded");
            if scenes
                .iter()
                .map(|s| s.scenario.identity())
                .collect::<std::result::Result<Vec<_>, _>>()?
                != decision.scenarios
            {
                return Err(invalid(
                    "accepted scene identities differ from the decision",
                ));
            }
            let start = report.checks.len();
            let mut exercised = BTreeSet::new();
            let mut boundaries = BTreeSet::new();
            let mut retained_archive = None;
            for (index, scene) in scenes.iter().enumerate() {
                let relevant = mappings.iter().find(|m| {
                    m.source_program == scene.program.artifact.program_digest
                        && m.source_program != target.artifact.program_digest
                });
                let coverage = self.check_scene(
                    graph,
                    decision,
                    scene,
                    target,
                    relevant,
                    index,
                    &mut report,
                    &mut scoped,
                    &scenes,
                    &mut retained_archive,
                    locked,
                )?;
                if coverage.refresh_admission {
                    scoped = self.scope_context()?;
                    retained_archive = None;
                }
                exercised.extend(coverage.applicable);
                boundaries.extend(coverage.boundary.operations().iter().cloned());
            }
            let demonstrated: BTreeSet<_> = exercised.union(&boundaries).cloned().collect();
            let missing: Vec<_> = decision
                .scope
                .operations
                .difference(&demonstrated)
                .cloned()
                .collect();
            if !missing.is_empty() {
                let mut uncovered = report.checks[start].clone();
                uncovered.scope = ScopeMatch::Unknown;
                uncovered.state = CheckState::Unknown;
                uncovered.evidence = None;
                uncovered.property_digest = canonical_digest(
                    IdentityDomain::Decision,
                    &(&decision.scope, "operation-coverage"),
                )?;
                uncovered.explanation = format!(
                    "No applicable independently replayed accepted scene covers operation(s): {}",
                    missing.join(", ")
                );
                report.add(uncovered);
            }
        }
        Ok(report)
    }
    fn check_scene<'a>(
        &self,
        graph: &DecisionGraph,
        decision: &ScopedDecision,
        scene: &'a AcceptedScene,
        target: &CapturedProgram,
        bound: Option<&ImplementationMapping>,
        index: usize,
        report: &mut CheckReport,
        scoped: &mut ScopedExecutionContext,
        decision_scenes: &'a [AcceptedScene],
        retained_archive: &mut Option<archive::RetainedArchive<'a>>,
        locked: Option<&crate::product_store::LockedCurrent<'_>>,
    ) -> Result<SceneCoverage> {
        let relevant: Vec<_> = bound
            .map(|m| m.mappings.as_slice())
            .unwrap_or(&[])
            .iter()
            .filter(|m| m.from.exists_in(&scene.program.program))
            .cloned()
            .collect();
        let mapping = Mapping::new(&scene.program.program, &target.program, &relevant)?;
        if self.refresh_scope_context(scoped, locked)? {
            *retained_archive = None;
        }
        let (prior, contexts) = self.execute_scene_in_context(
            &scene.program,
            &scene.scenario,
            graph,
            self.limits.clone(),
            &format!(
                "old-{}",
                &canonical_digest(IdentityDomain::Decision, &(&decision.id, index))?.as_str()[..32]
            ),
            scoped,
        )?;
        if self.refresh_scope_context(scoped, locked)? {
            *retained_archive = None;
        }
        let applicability = scoped.applicability(
            &scene.program,
            target,
            &decision.scope,
            Some(decision),
            false,
        )?;
        let scope = assess_scope(&decision.scope, &contexts, &applicability);
        let mut check = DecisionCheck {
            decision: decision.id.clone(),
            decision_digest: decision.identity()?,
            property_digest: canonical_digest(
                IdentityDomain::Decision,
                &(&decision.obligations, scene.observations()),
            )?,
            scope,
            state: CheckState::Unknown,
            binding: RunBinding {
                source: target.binding.clone(),
                artifact: target.artifact.clone(),
                runtime_version: self.runtime.capabilities().version,
                ..prior.binding.clone()
            },
            evidence: None,
            explanation: String::new(),
        };
        if prior.state != EvidenceState::Observed
            || scene.observations() != prior.observations.as_slice()
        {
            check.state = CheckState::Stale;
            check.explanation="Accepted scene no longer reproduces in the current runtime; review its execution, not the settled preference".into();
            report.add(check);
            return Ok(SceneCoverage::default());
        }
        let exercised: BTreeSet<_> = contexts
            .iter()
            .filter(|c| {
                bound_scope_match(&decision.scope, c, &applicability).state == ScopeMatch::Applies
            })
            .map(|c| c.operation.clone())
            .collect();
        if self.refresh_scope_context(scoped, locked)? {
            *retained_archive = None;
        }
        let boundary = scoped.owned_boundary_coverage(
            &scene.program,
            target,
            &decision.scope,
            &contexts,
            self.runtime
                .cancellation_token()
                .unwrap_or_else(|| std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false))),
        )?;
        let mut coverage = SceneCoverage {
            applicable: exercised.clone(),
            boundary,
            refresh_admission: false,
        };
        if scope != ScopeMatch::Applies {
            check.state = if scope == ScopeMatch::Outside {
                CheckState::Outside
            } else {
                CheckState::Unknown
            };
            check.explanation = if scope == ScopeMatch::Outside {
                "Accepted scene is outside this explicit scope".into()
            } else {
                contexts
                    .iter()
                    .map(|c| bound_scope_match(&decision.scope, c, &applicability))
                    .filter(|a| a.state == ScopeMatch::Unknown)
                    .map(|a| a.reason)
                    .collect::<Vec<_>>()
                    .join("; ")
            };
            if !coverage.boundary.operations().is_empty() {
                check.binding = prior.binding.clone();
                check.evidence = Some(prior.identity()?);
                if scope == ScopeMatch::Outside {
                    check.explanation = "Independently replayed an unchanged pure creation outside the exact selected-existing population".into();
                }
                report.runs.push(prior);
            }
            report.add(check);
            return Ok(coverage);
        }
        let explicit = bound.and_then(|b| {
            b.scenarios
                .iter()
                .find(|s| s.original == scene.scenario.identity().expect("validated scene"))
        });
        if self.refresh_scope_context(scoped, locked)? {
            *retained_archive = None;
        }
        let mapped = match if scoped.uses_owned_replay_recipe(target) {
            // Required owned cells must come from the verified isolated recipe,
            // before ordinary target-schema mapping can validate this old seed.
            if !relevant.is_empty() || explicit.is_some() {
                Err(invalid(
                    "owned replay does not support altered semantic/input mappings",
                ))
            } else {
                Ok(scene.scenario.clone())
            }
        } else {
            explicit.map_or_else(
                || mapping.scenario(&scene.scenario, &target.program),
                |replacement| {
                    mapping.replacement(&scene.scenario, &target.program, &replacement.replacement)
                },
            )
        } {
            Ok(s) => s,
            Err(e) => {
                check.state = CheckState::Unsupported;
                check.explanation =
                    format!("Accepted scene cannot be mapped to this implementation: {e}");
                report.add(check);
                return Ok(coverage);
            }
        };
        let run_id = format!(
            "check-{}",
            &canonical_digest(IdentityDomain::Decision, &(&decision.id, index))?.as_str()[..32]
        );
        if self.refresh_scope_context(scoped, locked)? {
            *retained_archive = None;
        }
        let use_owned_recipe = scoped.uses_owned_replay_recipe(target) && scene.program != *target;
        let execution =
            if use_owned_recipe {
                self.execute_retained_owned_scene(
                    decision,
                    scene,
                    target,
                    graph,
                    &run_id,
                    scoped,
                    index,
                    decision_scenes,
                    retained_archive,
                    locked,
                )
            } else {
                coverage.refresh_admission = true;
                self.execute_mapped_scene(
                    &scene.program,
                    &scene.scenario,
                    target,
                    &mapped,
                    graph,
                    self.limits.clone(),
                    &run_id,
                )
            };
        let (run, target_contexts, mapped) = match execution {
            Ok(r) => r,
            Err(e) => {
                check.state = CheckState::Unsupported;
                check.explanation =
                    format!("Actual implementation cannot execute the mapped requirement: {e}");
                report.add(check);
                return Ok(coverage);
            }
        };
        if run.state == EvidenceState::Observed {
            let scope_check = evolution::mapped_operations(
                &exercised,
                &scene.scenario,
                &mapped,
                &mapping,
                &scene.program.program,
                &target.program,
            )
            .and_then(|operations| {
                verify_target_scope(
                    &decision.scope,
                    &operations,
                    &mapping,
                    &target_contexts,
                    &applicability,
                )
            });
            if let Err(error) = scope_check {
                check.binding = run.binding.clone();
                check.evidence = Some(run.identity()?);
                check.state = CheckState::Unknown;
                check.explanation =
                    format!("Mapped target operation or scope is unverified: {error}");
                report.runs.push(run);
                report.add(check);
                return Ok(coverage);
            }
        }
        check.binding = run.binding.clone();
        check.evidence = Some(run.identity()?);
        if run.state != EvidenceState::Observed {
            check.state = match run.state {
                EvidenceState::Failed => CheckState::Failed,
                EvidenceState::Stale => CheckState::Stale,
                EvidenceState::Unsupported => CheckState::Unsupported,
                _ => CheckState::Unknown,
            };
            check.explanation = format!("Replacement execution is {:?}; only a completed independent check can establish this intention", run.state);
        } else {
            let mut result = Some(true);
            // Choosing a concrete outcome still binds its observed consequences when no
            // separately authored predicate list exists. Empty is never vacuous proof.
            if decision.obligations.is_empty() || scene.bind_outcome {
                result = self.compare_outcome(scene, target, &run.observations, &mapping)?;
            }
            if result != Some(false) {
                for p in &decision.obligations {
                    match mapping.property(p).evaluate(&run.observations) {
                        Some(false) => {
                            result = Some(false);
                            break;
                        }
                        None => result = None,
                        Some(true) => {}
                    }
                }
            }
            check.state = match result {
                Some(true) => CheckState::Satisfied,
                Some(false) => CheckState::Violated,
                None => CheckState::Unknown,
            };
            check.explanation=match result{Some(true)=>"Independently replayed the accepted business outcome on this implementation",Some(false)=>"Replacement violates an accepted intention; repair it without re-asking the settled business choice",None=>"Required observable is unmapped or unsupported; this is not a pass"}.into();
        }
        report.runs.push(run);
        report.add(check);
        Ok(coverage)
    }
    fn reproduce_scene(
        &self,
        scene: &AcceptedScene,
        graph: &DecisionGraph,
    ) -> Result<(RunEvidence, Vec<ScopeContext>)> {
        scene.validate()?;
        let result = self.execute_scene(
            &scene.program,
            &scene.scenario,
            graph,
            self.limits.clone(),
            "reproduce-history",
        )?;
        if result.0.state != EvidenceState::Observed
            || scene.observations() != result.0.observations.as_slice()
        {
            return Err(DecisionError::Unverified(
                "Supplied accepted history does not reproduce in the production runtime".into(),
            ));
        }
        Ok(result)
    }
    pub fn prepare_choice(
        &self,
        store: &ProductStore,
        target: &CapturedProgram,
        choice: Choice,
        scenes: Vec<AcceptedScene>,
        id: &str,
    ) -> Result<VerifiedChange> {
        self.prepare_choice_resolving(store, target, choice, scenes, &[], id)
    }
    /// Resolve only these exact pending choices after the person chooses. Active
    /// promises require an explicit evolution or withdrawal, never this path.
    pub fn prepare_resolution(
        &self,
        store: &ProductStore,
        target: &CapturedProgram,
        choice: Choice,
        scenes: Vec<AcceptedScene>,
        resolves: &[Id],
        id: &str,
    ) -> Result<VerifiedChange> {
        if resolves.is_empty() {
            return Err(invalid("resolution needs exact pending decision IDs"));
        }
        self.prepare_choice_resolving(store, target, choice, scenes, resolves, id)
    }
    fn prepare_choice_resolving(
        &self,
        store: &ProductStore,
        target: &CapturedProgram,
        choice: Choice,
        mut scenes: Vec<AcceptedScene>,
        resolves: &[Id],
        id: &str,
    ) -> Result<VerifiedChange> {
        let current = store.load()?;
        if choice.binding == IntentionBinding::PropertiesOnly && choice.obligations.is_empty() {
            return Err(invalid(
                "explicit property-only intentions require nonempty verified predicates",
            ));
        }
        let mut verified_properties = false;

        let active = matches!(
            choice.outcome,
            DecisionOutcome::Accept { .. } | DecisionOutcome::KeepCurrent
        );
        if let DecisionOutcome::Accept { artifact } = &choice.outcome {
            if artifact != &target.artifact.program_digest {
                return Err(invalid("chosen artifact differs from adoption target"));
            }
        }
        if (!active || matches!(choice.outcome, DecisionOutcome::KeepCurrent))
            && target != current.program()?
        {
            return Err(invalid(
                "this choice must retain the current executable behavior",
            ));
        }
        if active && scenes.iter().any(|s| s.program.artifact != target.artifact) {
            return Err(invalid(
                "chosen scenes belong to another executable outcome",
            ));
        }
        for scene in &scenes {
            if scene.program.binding.project_id != current.data.project_id {
                return Err(invalid("chosen scene belongs to another project"));
            }
            let (actual, contexts) = self.reproduce_scene(scene, &current.decisions)?;
            // The property witness is the source actually reproduced, including
            // candidate scenes in a nonbinary recording whose save target is Current.
            let applicability = self.scope_context()?.applicability(
                &scene.program,
                &scene.program,
                &choice.scope,
                None,
                self.pending_owned.borrow().is_some(),
            )?;
            if assess_scope(&choice.scope, &contexts, &applicability) != ScopeMatch::Applies {
                continue;
            }
            verified_properties = true;
            for p in &choice.obligations {
                if p.evaluate(&actual.observations) != Some(true) {
                    return Err(invalid(
                        "accepted property is not demonstrated by the chosen scene",
                    ));
                }
            }
        }
        if choice.binding == IntentionBinding::PropertiesOnly && !verified_properties {
            return Err(DecisionError::Unverified(
                "No applicable scene verifies the property-only intention".into(),
            ));
        }
        for scene in &mut scenes {
            scene.bind_outcome = choice.binding == IntentionBinding::ObservedOutcome;
        }
        let mut next = current.decisions.clone();
        if resolves.iter().collect::<BTreeSet<_>>().len() != resolves.len() {
            return Err(invalid("duplicate pending resolution"));
        }
        for prior in resolves {
            let old = next
                .decisions
                .iter_mut()
                .find(|d| &d.id == prior && d.status == DecisionStatus::Pending)
                .ok_or_else(|| invalid("resolution must name a current pending decision"))?;
            old.status = DecisionStatus::Superseded {
                by: choice.id.clone(),
            };
            old.revision = old
                .revision
                .checked_add(1)
                .ok_or_else(|| invalid("decision revision overflow"))?;
        }
        if next.decisions.iter().any(|d| d.id == choice.id) {
            return Err(invalid("decision ID already exists; preserve its history"));
        }
        let decision = ScopedDecision {
            id: choice.id,
            revision: 1,
            request: choice.request,
            rationale: choice.rationale,
            scope: choice.scope,
            outcome: choice.outcome,
            status: if active {
                DecisionStatus::Active
            } else {
                DecisionStatus::Pending
            },
            obligations: choice.obligations,
            scenarios: scenes
                .iter()
                .map(|s| s.scenario.identity())
                .collect::<std::result::Result<_, _>>()?,
            witness: self.archive.stage(&scenes)?,
            supersedes: resolves.to_vec(),
        };
        decision.validate()?;
        next.decisions.push(decision);
        next.revision = next
            .revision
            .checked_add(1)
            .ok_or_else(|| invalid("decision revision overflow"))?;
        let owned = self.pending_owned.borrow().clone();
        if let Some(mut owned) = owned {
            owned.next = Some(next.clone());
            self.with_owned(owned, || {
                self.prepare(
                    store,
                    &current,
                    target,
                    next,
                    self.current_mappings(&current)?,
                    resolves.to_vec(),
                    id,
                )
            })
        } else {
            self.prepare(
                store,
                &current,
                target,
                next,
                self.current_mappings(&current)?,
                resolves.to_vec(),
                id,
            )
        }
    }
    pub fn prepare_change(
        &self,
        store: &ProductStore,
        target: &CapturedProgram,
        mappings: &[SemanticMapping],
        id: &str,
    ) -> Result<VerifiedChange> {
        let current = store.load()?;
        let mappings = self.compose_for_current(&current, target, mappings)?;
        self.prepare(
            store,
            &current,
            target,
            current.decisions.clone(),
            mappings,
            vec![],
            id,
        )
    }
    fn compose_for_current(
        &self,
        current: &ProjectSnapshot,
        target: &CapturedProgram,
        added: &[SemanticMapping],
    ) -> Result<Vec<ImplementationMapping>> {
        self.compose_sources(
            &current.decisions,
            current.program()?,
            target,
            &self.current_mappings(current)?,
            added,
            &[],
        )
    }
    fn compose_sources(
        &self,
        graph: &DecisionGraph,
        current: &CapturedProgram,
        target: &CapturedProgram,
        prior: &[ImplementationMapping],
        added: &[SemanticMapping],
        requested_needs: &[Id],
    ) -> Result<Vec<ImplementationMapping>> {
        let origins = self.accepted_sources(graph)?;
        // Historical receipts remain reachable, but their unused recipes must
        // not constrain the next executable's session/schema. Determine demand
        // from actual source applicability, before attempting target composition.
        let mut required_scenes = BTreeSet::new();
        for decision in graph.decisions.iter().filter(|decision| {
            decision.status == DecisionStatus::Active || requested_needs.contains(&decision.id)
        }) {
            for scene in self.archive.load(&decision.witness)? {
                let (_, contexts) = self.reproduce_scene(&scene, graph)?;
                let applicability = self.scope_context()?.applicability(
                    &scene.program,
                    &scene.program,
                    &decision.scope,
                    Some(decision),
                    false,
                )?;
                if assess_scope(&decision.scope, &contexts, &applicability) == ScopeMatch::Applies {
                    required_scenes.insert((
                        scene.program.artifact.program_digest,
                        scene.scenario.identity()?,
                    ));
                }
            }
        }
        let mut seen = BTreeSet::new();
        for m in added {
            if m.from.kind != m.to.kind
                || !m.to.exists_in(&target.program)
                || !seen.insert(canonical_bytes(&m.from)?)
                || (!m.from.exists_in(&current.program)
                    && !origins.iter().any(|p| m.from.exists_in(&p.program)))
            {
                return Err(invalid(
                    "new mapping is ambiguous or not bound to actual source and target semantics",
                ));
            }
        }
        let mut result = vec![];
        for source in origins {
            if source.artifact.program_digest == target.artifact.program_digest {
                continue;
            }
            let old = prior
                .iter()
                .find(|m| m.source_program == source.artifact.program_digest)
                .map(|m| m.mappings.clone())
                .unwrap_or_default();
            let mut mappings = old.clone();
            for entry in &mut mappings {
                if let Some(new) = added.iter().find(|m| m.from == entry.to) {
                    entry.to = new.to.clone();
                }
            }
            for new in added {
                if new.from.exists_in(&source.program)
                    && (source.artifact.program_digest == current.artifact.program_digest
                        || !new.from.exists_in(&current.program)
                        || !old.iter().any(|m| m.from == new.from))
                {
                    if let Some(entry) = mappings.iter_mut().find(|m| m.from == new.from) {
                        *entry = new.clone();
                    } else {
                        mappings.push(new.clone());
                    }
                }
            }
            mappings.retain(|m| m.from != m.to && m.to.exists_in(&target.program));
            let mut scenarios = prior
                .iter()
                .find(|m| m.source_program == source.artifact.program_digest)
                .map(|m| {
                    m.scenarios
                        .iter()
                        .filter(|scenario| {
                            required_scenes.contains(&(
                                source.artifact.program_digest.clone(),
                                scenario.original.clone(),
                            ))
                        })
                        .cloned()
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            if !scenarios.is_empty() {
                let current_maps: Vec<_> = added
                    .iter()
                    .filter(|m| m.from.exists_in(&current.program))
                    .cloned()
                    .collect();
                let bridge = Mapping::new(&current.program, &target.program, &current_maps)?;
                for scenario in &mut scenarios {
                    let mut replacement = bridge.context(&scenario.replacement, &target.program)?;
                    replacement.inputs = replacement
                        .inputs
                        .iter()
                        .map(|input| bridge.input(input))
                        .collect();
                    // Explicit reconciliation inputs can override obsolete arguments.
                    // Final selected scenes are validated before independent execution.
                    scenario.replacement = replacement;
                }
            }
            if !mappings.is_empty() || !scenarios.is_empty() {
                result.push(ImplementationMapping {
                    source_program: source.artifact.program_digest,
                    mappings,
                    scenarios,
                });
            }
        }
        Ok(result)
    }
    pub fn prepare_recovery(
        &self,
        store: &ProductStore,
        target: &CapturedProgram,
        id: &str,
    ) -> Result<VerifiedChange> {
        let current = store.load()?;
        if !current.programs.contains(target) {
            return Err(invalid(
                "recovery target must be an actual retained program revision",
            ));
        }
        let result = self.prepare(
            store,
            &current,
            target,
            current.decisions.clone(),
            self.mappings_for(&current, target)?,
            vec![],
            id,
        )?;
        let recovery = RecoveryPlan {
            adoption: result.prepared.plan().clone(),
            withdraw_decisions: vec![],
            preserve_current_data: current.data.identity()?,
            preserve_current_events: canonical_digest(IdentityDomain::Data, &current.data.events)?,
        };
        store.prepare_recovery(&recovery, target)?;
        Ok(result)
    }
    fn verify_destination_packages(
        &self,
        store: &ProductStore,
        current: &ProjectSnapshot,
        next: &DecisionGraph,
        plan: &AdoptionPlan,
    ) -> Result<()> {
        let destination = IntentArchive::new(store.clone());
        for decision in &next.decisions {
            let scenes = destination.load(&decision.witness)?;
            validate_scene_bindings(decision, &scenes)?;
            if scenes
                .iter()
                .map(|s| s.scenario.identity())
                .collect::<std::result::Result<Vec<_>, _>>()?
                != decision.scenarios
                || scenes
                    .iter()
                    .any(|s| s.program.binding.project_id != current.data.project_id)
            {
                return Err(invalid(
                    "destination intention package differs from its project/decision references",
                ));
            }
        }
        for receipt in &current.adoptions {
            if let Some(digest) = receipt.plan.evidence.first() {
                destination.load_mappings(digest, &receipt.plan.target)?;
            }
        }
        if let Some(digest) = plan.evidence.first() {
            destination.load_mappings(digest, &plan.target)?;
        }
        Ok(())
    }
    fn prepare(
        &self,
        store: &ProductStore,
        current: &ProjectSnapshot,
        target: &CapturedProgram,
        next: DecisionGraph,
        mut mappings: Vec<ImplementationMapping>,
        retire: Vec<Id>,
        id: &str,
    ) -> Result<VerifiedChange> {
        validate_withdrawal_history(current)?;
        let report = self.check_bound(&next, target, &mappings)?;
        if report.disposition != CheckDisposition::Ready {
            return Err(DecisionError::Unverified(format!(
                "Adoption blocked: {:?}: {:?}",
                report.disposition, report.checks
            )));
        }
        // Only after every active scoped scene passes may obsolete, unused
        // recipes be omitted from this target's receipt. Their historical
        // receipts and decision witnesses remain immutable and reachable.
        for bound in &mut mappings {
            let mut kept = vec![];
            for replacement in &bound.scenarios {
                let mut valid = false;
                for decision in &next.decisions {
                    for scene in self.archive.load(&decision.witness)? {
                        if scene.program.artifact.program_digest == bound.source_program
                            && scene.scenario.identity()? == replacement.original
                        {
                            let mapping = Mapping::new(
                                &scene.program.program,
                                &target.program,
                                &bound.mappings,
                            )?;
                            valid = mapping
                                .replacement(
                                    &scene.scenario,
                                    &target.program,
                                    &replacement.replacement,
                                )
                                .is_ok();
                        }
                    }
                }
                if valid {
                    kept.push(replacement.clone());
                }
            }
            bound.scenarios = kept;
        }
        mappings.retain(|m| !m.mappings.is_empty() || !m.scenarios.is_empty());
        let compatibility =
            LocalRuntime::default().compatibility_at(target, &current.data, current.clock_day)?;
        let mut plan = AdoptionPlan {
            version: CONTRACT_VERSION,
            id: id.into(),
            project_id: current.data.project_id.clone(),
            expected_generation: current.data.generation,
            expected_data: current.data.identity()?,
            expected_decisions: current.decisions.identity()?,
            expected_session: current.session.identity()?,
            current_source: current.program()?.binding.clone(),
            target: target.artifact.clone(),
            scope: self
                .pending_scope
                .borrow()
                .as_ref()
                .map(|p| p.scope().clone())
                .or_else(|| {
                    self.pending_owned
                        .borrow()
                        .as_ref()
                        .map(|o| o.prepared.scope())
                })
                .or_else(|| self.pending_owned_transition.borrow().as_ref().map(|o|o.prepared.scope()))
                .unwrap_or_else(|| DecisionScope {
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
                }),
            compatibility,
            required_decisions: next
                .decisions
                .iter()
                .filter(|d| d.status == DecisionStatus::Active)
                .map(|d| d.id.clone())
                .collect(),
            checks: report.checks.clone(),
            evidence: std::iter::once(Ok(self
                .archive
                .stage_mappings(&target.artifact, &mappings)?))
            .chain(report.runs.iter().map(RunEvidence::identity))
            .collect::<std::result::Result<_, _>>()?,
            retire_decisions: retire,
        };
        if let Some((proofs, ids)) = self.pending_rehearsal.borrow().as_ref() {
            if let Some(evidence) =
                crate::product_store::scope::pair_recording_evidence(proofs, ids)?
            {
                plan.evidence.extend(evidence);
            }
        }
        validate_withdrawal_delta(current, &next, &plan)?;
        self.verify_destination_packages(store, current, &next, &plan)?;
        let owned = self.pending_owned.borrow().clone();
        let transition = self.pending_owned_transition.borrow().clone();
        let prepared = if let Some(transition) = &transition {
            store.prepare_owned_transition_adoption(plan,&transition.prepared,&next)?
        } else if let Some(owned) = &owned {
            store.prepare_owned_adoption(plan, &owned.prepared, &owned.mode)?
        } else {
            match self.pending_scope.borrow().as_ref() {
                Some(scoped) => store.prepare_scoped_adoption(plan, target, scoped)?,
                None => store.prepare_adoption(plan, target)?,
            }
        };
        let state = current.scalar_scope().ok();
        let correspondences: BTreeMap<_, _> = self
            .pending_correspondences
            .borrow()
            .iter()
            .filter(|(id, _)| !state.is_some_and(|s| s.correspondences.contains_key(*id)))
            .map(|(id, proof)| (id.clone(), proof.clone()))
            .collect();
        let mut scoped = self.pending_scope.borrow().clone();
        if let Some(scoped) = &mut scoped {
            scoped.correspondences = correspondences.clone();
        }
        Ok(VerifiedChange {
            authority: if let Some(transition) = transition {
                ChangeAuthority::OwnedTransition(transition)
            } else if let Some(owned) = owned {
                ChangeAuthority::Owned(owned)
            } else if let Some(scoped) = scoped {
                ChangeAuthority::ScalarActivation(scoped)
            } else if let Some((prepared, ids)) = self.pending_rehearsal.borrow().clone() {
                ChangeAuthority::ScalarRecording(prepared, ids)
            } else {
                ChangeAuthority::Ordinary
            },
            correspondences,
            prepared,
            revision: current.revision,
            target: target.clone(),
            decisions: next,
            mappings,
            report,
            expected_snapshot: canonical_digest(IdentityDomain::Data, current)?,
            runtime: self.runtime.capabilities(),
            limits: self.limits.clone(),
        })
    }
    #[cfg(test)]
    pub(crate) fn adopt_with_writer_allocations_for_test(
        &self, store: &ProductStore, change: &VerifiedChange,
        writer_allocations: &mut crate::product_alloc::AllocationContext,
    ) -> Result<ProjectSnapshot> {
        match &change.authority {
            ChangeAuthority::Owned(owned) =>
                self.adopt_owned(store, change, owned, writer_allocations, None),
            ChangeAuthority::OwnedTransition(context) =>
                self.adopt_owned_transition(store, change, context, writer_allocations, &mut crate::product_alloc::AllocationContext::new(), &mut crate::product_alloc::AllocationContext::new(), &mut crate::product_alloc::AllocationContext::new(), &mut crate::product_alloc::AllocationContext::new(),&mut crate::product_alloc::AllocationContext::new(),None),
            _ => Err(invalid("writer allocation helper requires verified owned authority")),
        }
    }
    #[cfg(test)]
    pub(crate) fn adopt_with_registry_allocations_for_test(
        &self, store:&ProductStore, change:&VerifiedChange, registry_allocations:&mut crate::product_alloc::AllocationContext,
    )->Result<ProjectSnapshot>{
        let ChangeAuthority::OwnedTransition(context)=&change.authority else {return Err(invalid("registry allocation helper requires verified transition"));};
        self.adopt_owned_transition(store,change,context,&mut crate::product_alloc::AllocationContext::new(),registry_allocations,&mut crate::product_alloc::AllocationContext::new(),&mut crate::product_alloc::AllocationContext::new(),&mut crate::product_alloc::AllocationContext::new(),&mut crate::product_alloc::AllocationContext::new(),None)
    }
    #[cfg(test)]
    pub(crate) fn adopt_with_recipe_allocations_for_test(
        &self, store:&ProductStore, change:&VerifiedChange, registry_allocations:&mut crate::product_alloc::AllocationContext,
        recipe_allocations:&mut crate::product_alloc::AllocationContext,
    )->Result<ProjectSnapshot>{
        let ChangeAuthority::OwnedTransition(context)=&change.authority else {return Err(invalid("recipe allocation helper requires verified transition"));};
        self.adopt_owned_transition(store,change,context,&mut crate::product_alloc::AllocationContext::new(),registry_allocations,recipe_allocations,&mut crate::product_alloc::AllocationContext::new(),&mut crate::product_alloc::AllocationContext::new(),&mut crate::product_alloc::AllocationContext::new(),None)
    }
    #[cfg(test)]
    pub(crate) fn adopt_with_initialization_allocations_for_test(
        &self, store:&ProductStore, change:&VerifiedChange, registry_allocations:&mut crate::product_alloc::AllocationContext,
        recipe_allocations:&mut crate::product_alloc::AllocationContext,initialization_allocations:&mut crate::product_alloc::AllocationContext,
    )->Result<ProjectSnapshot>{
        let ChangeAuthority::OwnedTransition(context)=&change.authority else {return Err(invalid("initialization allocation helper requires verified transition"));};
        self.adopt_owned_transition(store,change,context,&mut crate::product_alloc::AllocationContext::new(),registry_allocations,recipe_allocations,initialization_allocations,&mut crate::product_alloc::AllocationContext::new(),&mut crate::product_alloc::AllocationContext::new(),None)
    }
    #[cfg(test)]
    pub(crate) fn adopt_with_epoch_allocations_for_test(
        &self, store:&ProductStore, change:&VerifiedChange, registry_allocations:&mut crate::product_alloc::AllocationContext,
        recipe_allocations:&mut crate::product_alloc::AllocationContext,initialization_allocations:&mut crate::product_alloc::AllocationContext,epoch_allocations:&mut crate::product_alloc::AllocationContext,
    )->Result<ProjectSnapshot>{
        let ChangeAuthority::OwnedTransition(context)=&change.authority else {return Err(invalid("epoch allocation helper requires verified transition"));};
        self.adopt_owned_transition(store,change,context,&mut crate::product_alloc::AllocationContext::new(),registry_allocations,recipe_allocations,initialization_allocations,epoch_allocations,&mut crate::product_alloc::AllocationContext::new(),None)
    }
    #[cfg(test)]
    pub(crate) fn adopt_with_manifest_allocations_for_test(
        &self, store:&ProductStore, change:&VerifiedChange, registry_allocations:&mut crate::product_alloc::AllocationContext,
        recipe_allocations:&mut crate::product_alloc::AllocationContext,initialization_allocations:&mut crate::product_alloc::AllocationContext,epoch_allocations:&mut crate::product_alloc::AllocationContext,manifest_allocations:&mut crate::product_alloc::AllocationContext,
    )->Result<ProjectSnapshot>{
        let ChangeAuthority::OwnedTransition(context)=&change.authority else {return Err(invalid("manifest allocation helper requires verified transition"));};
        self.adopt_owned_transition(store,change,context,&mut crate::product_alloc::AllocationContext::new(),registry_allocations,recipe_allocations,initialization_allocations,epoch_allocations,manifest_allocations,None)
    }
    #[cfg(test)]
    fn report_fresh_writer_growths_for_test(
        &self, route: &str, allocations: &crate::product_alloc::AllocationContext,
        result: &Result<ProjectSnapshot>,
    ) {
        if matches!(std::thread::current().name(), Some(
            "two_prospectives_survive_later_work_and_exact_pending_resolution"
            | "combined_transition_reuse_genuine_route"
        )) && result.is_ok() {
            eprintln!("FRESH_WRITER_GROWTHS route={route} count={}", allocations.growth_requests());
        }
    }
    pub fn adopt(&self, store: &ProductStore, change: &VerifiedChange) -> Result<ProjectSnapshot> {
        if let ChangeAuthority::OwnedTransition(transition) = &change.authority {
            let mut writer_allocations = crate::product_alloc::AllocationContext::new();
            let result = self.adopt_owned_transition(store,change,transition,
                &mut writer_allocations, &mut crate::product_alloc::AllocationContext::new(), &mut crate::product_alloc::AllocationContext::new(), &mut crate::product_alloc::AllocationContext::new(), &mut crate::product_alloc::AllocationContext::new(), &mut crate::product_alloc::AllocationContext::new(), #[cfg(test)]None);
            #[cfg(test)]
            self.report_fresh_writer_growths_for_test("transition", &writer_allocations, &result);
            return result;
        }
        if let ChangeAuthority::Owned(owned) = &change.authority {
            let mut writer_allocations = crate::product_alloc::AllocationContext::new();
            let result = self.adopt_owned(
                store,
                change,
                owned,
                &mut writer_allocations,
                #[cfg(test)]
                None,
            );
            #[cfg(test)]
            self.report_fresh_writer_growths_for_test(
                if matches!(&owned.mode, OwnedChoiceMode::Activate) { "activate" } else { "record" },
                &writer_allocations, &result);
            return result;
        }
        let scoped = match &change.authority {
            ChangeAuthority::ScalarActivation(p) => Some(p.clone()),
            _ => None,
        };
        let rehearsal = match &change.authority {
            ChangeAuthority::ScalarRecording(p, ids) => Some((p.clone(), ids.clone())),
            _ => None,
        };
        self.with_scoped(scoped.clone(), || {
            self.with_rehearsal(rehearsal.clone(), || {
                self.with_correspondences(change.correspondences.clone(), || {
                    let verify =
                        |current: &ProjectSnapshot,
                         target: &CapturedProgram,
                         next: &DecisionGraph,
                         plan: &AdoptionPlan| {
                            if canonical_digest(IdentityDomain::Data, current)?
                                != change.expected_snapshot
                                || self.runtime.capabilities() != change.runtime
                                || self.limits != change.limits
                                || next != &change.decisions
                                || target != &change.target
                                || plan != change.prepared.plan()
                            {
                                return Err(StoreError::Conflict(
                            "Intention rehearsal changed; recheck current source, data and runtime"
                                .into(),
                        ));
                            }
                            validate_withdrawal_history(current)
                                .and_then(|_| validate_withdrawal_delta(current, next, plan))
                                .map_err(|e| StoreError::Invalid(e.to_string()))?;
                            self.verify_destination_packages(store, current, next, plan)
                                .map_err(|e| StoreError::Invalid(e.to_string()))?;
                            for decision in &next.decisions {
                                if !current.decisions.decisions.iter().any(|old| {
                                    old.id == decision.id && old.witness == decision.witness
                                }) {
                                    for scene in self
                                        .archive
                                        .load(&decision.witness)
                                        .map_err(|e| StoreError::Invalid(e.to_string()))?
                                    {
                                        self.reproduce_scene(&scene, next)
                                            .map_err(|e| StoreError::Invalid(e.to_string()))?;
                                    }
                                }
                            }
                            let report = self
                                .check_bound(next, target, &change.mappings)
                                .map_err(|e| StoreError::Invalid(e.to_string()))?;
                            if report.disposition != CheckDisposition::Ready {
                                return Err(StoreError::Invalid(
                                    "Current implementation fails independent intention replay"
                                        .into(),
                                ));
                            }
                            Ok(())
                        };
                    Ok(if let Some(scoped) = &scoped {
                        store.adopt_scoped_verified(
                            change.revision,
                            scoped,
                            &change.prepared,
                            &change.decisions,
                            verify,
                        )?
                    } else if let Some((proof, ids)) = &rehearsal {
                        store.adopt_rehearsals_verified(
                            change.revision,
                            &change.prepared,
                            &change.target,
                            &change.decisions,
                            proof,
                            ids,
                            &change.correspondences,
                            verify,
                        )?
                    } else {
                        store.adopt_correspondence_verified(
                            change.revision,
                            &change.prepared,
                            &change.target,
                            &change.decisions,
                            &change.correspondences,
                            verify,
                        )?
                    })
                })
            })
        })
    }
}
