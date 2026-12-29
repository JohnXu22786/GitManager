//! A non-serializable admission context, reconstructed from verified retained
//! sources/receipts or an exact fresh preparation. It is never provider input.
use super::*;
use crate::product_runtime::ReplayAdmission;

/// Comparison-only projection derived from an independently regenerated source.
/// Raw observations, artifacts and visible provenance are never rewritten.
#[derive(Default)]
pub(crate) struct ProvenanceColumns {
    pub outputs: BTreeMap<Id, BTreeSet<Id>>,
    pub views: BTreeMap<Id, BTreeSet<Id>>,
}
impl ProvenanceColumns {
    pub fn output(&self, output: &str, column: &str) -> bool {
        self.outputs
            .get(output)
            .is_some_and(|ids| ids.contains(column))
    }
    pub fn view(&self, view: &str, column: &str) -> bool {
        self.views.get(view).is_some_and(|ids| ids.contains(column))
    }
}

/// Nonserializable retained-scene capability. The checked archive is its only
/// production mint; the constructor also binds the entire witness package and
/// exact source/input fields, so arbitrary scenarios cannot supply this token.
pub(crate) struct RetainedScene<'scene> {
    snapshot: Digest,
    decision: &'scene ScopedDecision,
    program: &'scene CapturedProgram,
    scenario: &'scene ScenarioSpec,
}
impl<'scene> RetainedScene<'scene> {
    pub(crate) fn from_verified_archive_parts(
        current: &ProjectSnapshot,
        decision: &'scene ScopedDecision,
        scene: &'scene crate::product_decisions::AcceptedScene,
        witness: &Digest,
    ) -> Result<Self> {
        if !current.decisions.decisions.contains(decision)
            || &decision.witness != witness
            || !decision.scenarios.contains(&scene.scenario().identity()?)
        {
            return Err(compiler::error(
                "retained scene differs from its exact witness/source/frame",
            ));
        }
        let token = Self {
            snapshot: canonical_digest(IdentityDomain::Data, current)?,
            decision,
            program: scene.program(),
            scenario: scene.scenario(),
        };
        #[cfg(test)]
        observe_retained_scene_mint(RetainedSceneMintKind::Parts, &token, current, decision, scene.program(), scene.scenario());
        Ok(token)
    }

    pub(crate) fn from_verified_archive(
        current: &ProjectSnapshot,
        decision: &'scene ScopedDecision,
        program: &'scene CapturedProgram,
        scenario: &'scene ScenarioSpec,
        scene: &serde_json::Value,
        package: &serde_json::Value,
    ) -> Result<Self> {
        if !current.decisions.decisions.contains(decision)
            || canonical_digest(IdentityDomain::Evidence, package)? != decision.witness
            || package["version"] != 1
            || package["content"]["kind"] != "scenes"
            || !package["content"]["scenes"]
                .as_array()
                .is_some_and(|scenes| scenes.contains(scene))
            || scene["program"]
                != serde_json::to_value(program).map_err(|e| compiler::error(&e.to_string()))?
            || scene["scenario"]
                != serde_json::to_value(scenario).map_err(|e| compiler::error(&e.to_string()))?
            || !decision.scenarios.contains(&scenario.identity()?)
        {
            return Err(compiler::error(
                "retained scene differs from its exact witness/source/frame",
            ));
        }
        let token = Self {
            snapshot: canonical_digest(IdentityDomain::Data, current)?,
            decision,
            program,
            scenario,
        };
        #[cfg(test)]
        observe_retained_scene_mint(RetainedSceneMintKind::Fallback, &token, current, decision, program, scenario);
        Ok(token)
    }
    pub(super) fn snapshot(&self) -> &Digest {
        &self.snapshot
    }
    pub(super) fn decision(&self) -> &ScopedDecision {
        self.decision
    }
    pub(super) fn program(&self) -> &CapturedProgram {
        self.program
    }
    pub(super) fn scenario(&self) -> &ScenarioSpec {
        self.scenario
    }
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RetainedSceneMintKind { Parts, Fallback }
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RetainedSceneMintObservation {
    pub kind: RetainedSceneMintKind,
    pub same_decision: bool,
    pub same_program: bool,
    pub same_scenario: bool,
    pub snapshot_matches: bool,
    // Decisions' obligations/scenarios, program actions/views/source bytes,
    // and original scenario records/events/inputs.
    pub shape: (usize,usize,usize,usize,usize,usize,usize,usize),
    pub current_shape: (usize,usize,usize,Option<usize>,usize),
}
#[cfg(test)]
thread_local! {
    static RETAINED_SCENE_MINTS: std::cell::RefCell<Option<Vec<RetainedSceneMintObservation>>> =
        const { std::cell::RefCell::new(None) };
}
#[cfg(test)]
pub(crate) fn with_retained_scene_mints_for_test<T>(run: impl FnOnce()->T)->(T,Vec<RetainedSceneMintObservation>) {
    struct Clear;
    impl Drop for Clear {
        fn drop(&mut self) { RETAINED_SCENE_MINTS.with(|v| {v.borrow_mut().take();}); }
    }
    RETAINED_SCENE_MINTS.with(|v| {
        assert!(v.borrow().is_none());
        v.replace(Some(Vec::new()));
    });
    let _clear=Clear;
    let result=run();
    let observations=RETAINED_SCENE_MINTS.with(|v|v.borrow_mut().take().unwrap());
    (result,observations)
}
#[cfg(test)]
fn observe_retained_scene_mint(
    kind:RetainedSceneMintKind, token:&RetainedScene<'_>, current:&ProjectSnapshot,
    decision:&ScopedDecision, program:&CapturedProgram, scenario:&ScenarioSpec,
) {
    RETAINED_SCENE_MINTS.with(|v| {
        if let Some(observations)=v.borrow_mut().as_mut() {
            // Only opted-in tests recheck the already minted canonical digest.
            // No new production hash or pointer-based authority.
            let snapshot_matches=canonical_digest(IdentityDomain::Data,current).is_ok_and(|digest| &digest==token.snapshot());
            let layers=match &current.scope {ScopeEnvelope::OwnedV2(state)=>Some(state.layers.len()),_=>None};
            observations.push(RetainedSceneMintObservation {
                kind, same_decision:std::ptr::eq(token.decision(),decision),
                same_program:std::ptr::eq(token.program(),program),
                same_scenario:std::ptr::eq(token.scenario(),scenario), snapshot_matches,
                shape:(decision.obligations.len(),decision.scenarios.len(),program.program.actions.len(),
                    program.program.views.len(),program.source_bytes.len(),scenario.seed.records.len(),
                    scenario.seed.events.len(),scenario.inputs.len()),
                current_shape:(current.programs.len(),current.adoptions.len(),current.data.events.len(),layers,current.decisions.decisions.len()),
            });
        }
    });
}

#[derive(Clone)]
pub struct ScopedExecutionContext {
    pub(super) snapshot: ProjectSnapshot,
    owned: Option<owned_replay::OwnedExecutionContext>,
    adoption_target: Digest,
    projected_seeds: BTreeSet<Digest>,
    correspondences: BTreeMap<Digest, correspondence::VerifiedCorrespondence>,
}
impl ScopedExecutionContext {
    pub(crate) fn current_snapshot(&self) -> &ProjectSnapshot {
        &self.snapshot
    }
    pub(crate) fn require_current_scene_snapshot(&self, expected: &ProjectSnapshot) -> Result<()> {
        if self.snapshot != *expected {
            return Err(StoreError::Invalid(
                "current scene replay context differs from supplied snapshot".into(),
            ));
        }
        Ok(())
    }
    pub(crate) fn applicability(
        &self,
        source: &CapturedProgram,
        target: &CapturedProgram,
        scope: &DecisionScope,
        decision: Option<&ScopedDecision>,
        require_owned: bool,
    ) -> Result<ScopeApplicability> {
        match &self.owned {
            Some(owned) => owned.applicability(
                source,
                target,
                scope,
                require_owned || decision.is_some_and(|d| owned.owns_decision(d)),
            ),
            None => Ok(if require_owned {
                ScopeApplicability::UnverifiedOwned
            } else {
                ScopeApplicability::Ordinary
            }),
        }
    }
    pub(crate) fn owned_boundary_coverage(
        &self,
        source: &CapturedProgram,
        target: &CapturedProgram,
        scope: &DecisionScope,
        contexts: &[ScopeContext],
        cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<OwnedBoundaryCoverage> {
        // A historical pure-create source cannot authorize a different target.
        if source != target {
            return Ok(OwnedBoundaryCoverage::default());
        }
        match &self.owned {
            Some(owned) => owned.boundary_coverage(target, scope, contexts, cancelled),
            None => Ok(OwnedBoundaryCoverage::default()),
        }
    }
    pub fn committed(snapshot: &ProjectSnapshot) -> Result<Self> {
        snapshot.validate()?;
        if matches!(&snapshot.scope, ScopeEnvelope::OwnedV2(_)) {
            return Ok(Self {
                snapshot: snapshot.clone(),
                owned: Some(owned_replay::OwnedExecutionContext::new(snapshot)?),
                adoption_target: snapshot.active_revision.clone(),
                projected_seeds: BTreeSet::new(),
                correspondences: BTreeMap::new(),
            });
        }
        Self::registry(snapshot)?.with_correspondences(
            &snapshot
                .scalar_scope()?
                .correspondences
                .iter()
                .map(|(id, receipt)| (id.clone(), receipt.proof.clone()))
                .collect(),
        )
    }
    pub(crate) fn committed_with_validated_registry(
        validated: &super::ValidatedOwnedSnapshot,
    ) -> Result<Self> {
        let snapshot = validated.snapshot();
        if !matches!(&snapshot.scope, ScopeEnvelope::OwnedV2(_)) {
            return Self::committed(snapshot);
        }
        snapshot.validate_container()?;
        Ok(Self {
            snapshot: snapshot.clone(),
            owned: Some(owned_replay::OwnedExecutionContext::from_validated_registry(validated)?),
            adoption_target: snapshot.active_revision.clone(),
            projected_seeds: BTreeSet::new(),
            correspondences: BTreeMap::new(),
        })
    }
    pub(crate) fn owned_prepared(
        snapshot: &ProjectSnapshot,
        prepared: &PreparedOwnedScopedChangeV2,
        graph: Option<&DecisionGraph>,
        mode: &OwnedChoiceMode,
    ) -> Result<Self> {
        Ok(Self {
            snapshot: snapshot.clone(),
            owned: Some(owned_replay::OwnedExecutionContext::for_prepared(
                snapshot, prepared, graph,
            )?),
            adoption_target: match mode {
                OwnedChoiceMode::Activate => revision(prepared.target())?,
                OwnedChoiceMode::Record(_) => snapshot.active_revision.clone(),
            },
            projected_seeds: BTreeSet::new(),
            correspondences: BTreeMap::new(),
        })
    }
    pub(crate) fn owned_transition_prepared(
        snapshot: &ProjectSnapshot,
        prepared: &PreparedOwnedTransitionV2,
        graph: Option<&DecisionGraph>,
    ) -> Result<Self> {
        Ok(Self {
            snapshot: snapshot.clone(),
            owned: Some(owned_replay::OwnedExecutionContext::for_transition(
                snapshot, prepared, graph,
            )?),
            adoption_target: revision(prepared.target())?,
            projected_seeds: BTreeSet::new(),
            correspondences: BTreeMap::new(),
        })
    }
    pub(crate) fn owned_transition_current(
        snapshot: &ProjectSnapshot,
        prepared: &PreparedOwnedTransitionV2,
        graph: Option<&DecisionGraph>,
    ) -> Result<Self> {
        let mut context = Self::owned_transition_prepared(snapshot, prepared, graph)?;
        context.adoption_target = snapshot.active_revision.clone();
        Ok(context)
    }
    pub(super) fn registry(snapshot: &ProjectSnapshot) -> Result<Self> {
        Ok(Self {
            snapshot: rehearsal::replay_snapshot(snapshot)?,
            owned: None,
            adoption_target: snapshot.active_revision.clone(),
            projected_seeds: snapshot
                .scalar_scope()?
                .rehearsals
                .values()
                .map(|proof| proof.seed.clone())
                .collect(),
            correspondences: BTreeMap::new(),
        })
    }
    pub(crate) fn with_correspondences(
        mut self,
        proofs: &BTreeMap<Digest, ScopeCorrespondence>,
    ) -> Result<Self> {
        if self.owned.is_some() {
            if proofs.is_empty() {
                return Ok(self);
            }
            return Err(compiler::error(
                "scalar correspondence cannot enter owned family",
            ));
        }
        if proofs.len() > MAX_ITEMS {
            return Err(compiler::error("correspondence inventory exceeds bounds"));
        }
        let mut pending: BTreeMap<_, _> = proofs
            .iter()
            .filter(|(id, _)| !self.correspondences.contains_key(*id))
            .map(|(id, proof)| (id.clone(), proof.clone()))
            .collect();
        while !pending.is_empty() {
            let mut progressed = false;
            for (id, proof) in pending.clone() {
                if proof.identity()? != id {
                    return Err(compiler::error("correspondence digest changed"));
                }
                let source = &proof.source;
                let target = program(&self.snapshot, &proof.target)?;
                let checked = if let Some(pair) = &proof.scenario {
                    if pair.original.seed != proof.original || pair.original.clock_day != proof.day
                    {
                        return Err(compiler::error(
                            "correspondence scenario differs from its original input",
                        ));
                    }
                    let mut mapped = pair.projected.clone();
                    mapped.seed = merged_data(target, &proof.original)?;
                    let Ok((checked, actual)) =
                        self.project_scenario(source, &pair.original, target, &mapped)
                    else {
                        continue;
                    };
                    if actual != pair.projected {
                        return Err(compiler::error("projected scenario does not regenerate"));
                    }
                    checked
                } else {
                    let mapped = merged_data(target, &proof.original)?;
                    let Ok((checked, _)) =
                        self.project_seed(source, &proof.original, target, &mapped, proof.day)
                    else {
                        continue;
                    };
                    checked
                };
                let Some(derived) = checked.correspondences.get(&id) else {
                    continue;
                };
                if derived.proof != proof {
                    return Err(compiler::error(
                        "correspondence does not independently regenerate",
                    ));
                }
                self.insert_correspondence(derived.clone())?;
                pending.remove(&id);
                progressed = true;
            }
            if !progressed {
                return Err(compiler::error("historical correspondence is forged, cyclic or lacks an authenticated original input"));
            }
        }
        Ok(self)
    }
    fn insert_correspondence(
        &mut self,
        checked: correspondence::VerifiedCorrespondence,
    ) -> Result<()> {
        let id = checked.proof.identity()?;
        if self.correspondences.len() >= MAX_ITEMS && !self.correspondences.contains_key(&id) {
            return Err(compiler::error("correspondence inventory exceeds bounds"));
        }
        if self.correspondences.values().any(|prior| {
            prior.proof.projected == checked.proof.projected
                && ((prior.proof.target == checked.proof.target && prior.frames != checked.frames)
                    || (prior.proof.scenario.is_some()
                        && prior.proof.scenario.as_ref().map(|s| &s.projected)
                            == checked.proof.scenario.as_ref().map(|s| &s.projected)
                        && prior.proof.operation_seed != checked.proof.operation_seed))
        }) {
            return Err(compiler::error("ambiguous historical correspondence"));
        }
        self.projected_seeds.insert(checked.proof.projected.clone());
        self.correspondences.insert(id, checked);
        Ok(())
    }
    pub(crate) fn correspondence_proofs(&self) -> BTreeMap<Digest, ScopeCorrespondence> {
        self.correspondences
            .iter()
            .map(|(id, checked)| (id.clone(), checked.proof.clone()))
            .collect()
    }
    pub(super) fn frames_for(
        &self,
        source: &CapturedProgram,
        seed: &DataSnapshot,
    ) -> Result<Vec<history::ReplayFrame>> {
        let source = revision(source)?;
        let seed = seed.identity()?;
        Ok(self
            .correspondences
            .values()
            .find(|c| c.proof.target == source && c.proof.projected == seed)
            .map(|c| c.frames.clone())
            .unwrap_or_default())
    }
    pub(crate) fn has_scenario_correspondence(&self, scenario: &ScenarioSpec) -> bool {
        self.correspondences.values().any(|c| {
            c.proof
                .scenario
                .as_ref()
                .is_some_and(|pair| pair.matches_frame(scenario))
        })
    }
    fn operation_seed<'a>(
        &'a self,
        source: &CapturedProgram,
        scenario: &'a ScenarioSpec,
    ) -> Result<&'a DataSnapshot> {
        source.validate()?;
        if let Some(checked) = self.correspondences.values().find(|c| {
            c.proof
                .scenario
                .as_ref()
                .is_some_and(|pair| pair.matches_frame(scenario))
        }) {
            return Ok(&checked.operation_seed);
        }
        if self.correspondences.values().any(|c| {
            c.proof
                .scenario
                .as_ref()
                .is_some_and(|pair| pair.projected.id == scenario.id)
        }) {
            return Err(compiler::error("projected scenario changed its authenticated input frame; operation identity is unverified"));
        }
        Ok(&scenario.seed)
    }
    /// Owned initializers add required protected cells that ordinary schema
    /// merging cannot supply. The original scenario remains the replay namespace.
    pub fn project_owned_scenario(
        &self,
        source: &CapturedProgram,
        original: &ScenarioSpec,
        target: &CapturedProgram,
    ) -> Result<(Self, ScenarioSpec)> {
        let owned = self
            .owned
            .as_ref()
            .ok_or_else(|| compiler::error("owned scenario projection requires owned family"))?;
        Ok((
            self.clone(),
            owned.project_scenario(source, original, target, original)?,
        ))
    }
    pub(crate) fn project_retained_scene(
        &self,
        token: &RetainedScene<'_>,
        target: &CapturedProgram,
        graph: &DecisionGraph,
        cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<(ScenarioSpec, Box<dyn ReplayAdmission>)> {
        self.owned
            .as_ref()
            .ok_or_else(|| compiler::error("retained owned scene requires owned family"))?
            .project_retained_scene(token, target, graph, cancelled)
    }
    pub(crate) fn project_scenario(
        &self,
        source: &CapturedProgram,
        original: &ScenarioSpec,
        target: &CapturedProgram,
        mapped: &ScenarioSpec,
    ) -> Result<(Self, ScenarioSpec)> {
        if let Some(owned) = &self.owned {
            return Ok((
                self.clone(),
                owned.project_scenario(source, original, target, mapped)?,
            ));
        }
        original.validate(&source.program)?;
        mapped.validate(&target.program)?;
        if original.clock_day != mapped.clock_day || original.random_seed != mapped.random_seed {
            return Err(compiler::error(
                "historical correspondence changed the replay clock or seed",
            ));
        }
        let (mut context, seed) = self.project_seed(
            source,
            &original.seed,
            target,
            &mapped.seed,
            mapped.clock_day,
        )?;
        let mut actual = mapped.clone();
        actual.seed = seed;
        let target_id = revision(target)?;
        let original_id = original.seed.identity()?;
        let projected_id = actual.seed.identity()?;
        if let Some(derived) = context
            .correspondences
            .values()
            .find(|c| {
                c.proof.target == target_id
                    && c.proof.projected == projected_id
                    && c.proof.original.identity().ok().as_ref() == Some(&original_id)
                    && c.proof.source == *source
            })
            .cloned()
        {
            let namespace = canonical_digest(
                IdentityDomain::Scenario,
                &(
                    "scope-replay/1",
                    &source.binding,
                    &target.binding,
                    original.identity()?,
                    &mapped.session,
                    &mapped.inputs,
                    &mapped.validity,
                ),
            )?;
            actual.id = format!("scope-replay-{}", &namespace.as_str()[..40]);
            let mut bound = derived;
            bound.operation_seed = self.operation_seed(source, original)?.clone();
            bound.proof.operation_seed = bound.operation_seed.identity()?;
            bound.proof.scenario = Some(ScopeScenarioCorrespondence {
                original: original.clone(),
                projected: actual.clone(),
            });
            context.insert_correspondence(bound)?;
        }
        Ok((context, actual))
    }
    pub fn prepared(snapshot: &ProjectSnapshot, prepared: &PreparedScopedChange) -> Result<Self> {
        if canonical_digest(IdentityDomain::Data, snapshot)? != prepared.basis {
            return Err(StoreError::Conflict("scope rehearsal basis changed".into()));
        }
        let checked = if let Some(layer) = &prepared.layer {
            prepare(
                snapshot,
                &prepared.candidate,
                &layer.request,
                &layer.operation,
            )?
        } else if let Some(mappings) = &prepared.evolution {
            prepare_evolution(
                snapshot,
                &prepared.candidate,
                mappings,
                &prepared.manifest.operation,
            )?
        } else {
            let previous = snapshot
                .scalar_scope()?
                .compositions
                .get(&snapshot.active_revision)
                .ok_or_else(|| compiler::error("scope predecessor missing"))?;
            let ids: Vec<_> = previous
                .active
                .difference(&prepared.manifest.active)
                .cloned()
                .collect();
            prepare_withdrawal(snapshot, &ids, &prepared.manifest.operation)?
        };
        if checked.target != prepared.target
            || checked.manifest != prepared.manifest
            || checked.initialized != prepared.initialized
            || checked.receipt != prepared.receipt
        {
            return Err(compiler::error(
                "scope preparation does not independently regenerate",
            ));
        }
        let mut working = rehearsal::replay_snapshot(snapshot)?;
        retain(&mut working, &prepared.candidate)?;
        retain(&mut working, &prepared.target)?;
        if let Some(layer) = &prepared.layer {
            working
                .scalar_scope_mut()?
                .layers
                .insert(layer.identity()?, layer.clone());
        }
        if let Some(receipt) = &prepared.receipt {
            working
                .scalar_scope_mut()?
                .initializations
                .push(receipt.clone());
        }
        working
            .scalar_scope_mut()?
            .compositions
            .insert(prepared.manifest.output.clone(), prepared.manifest.clone());
        // No adoption/decision receipt is invented for this isolated context.
        let mut seeds: BTreeSet<_> = snapshot
            .scalar_scope()?
            .rehearsals
            .values()
            .map(|proof| proof.seed.clone())
            .collect();
        seeds.insert(checked.initialized.identity()?);
        let mut proofs: BTreeMap<_, _> = snapshot
            .scalar_scope()?
            .correspondences
            .iter()
            .map(|(id, receipt)| (id.clone(), receipt.proof.clone()))
            .collect();
        proofs.extend(prepared.correspondences.clone());
        Self {
            owned: None,
            snapshot: working,
            adoption_target: prepared.manifest.output.clone(),
            projected_seeds: seeds,
            correspondences: BTreeMap::new(),
        }
        .with_correspondences(&proofs)
    }
    /// Replay a verified prospective implementation while retaining current
    /// adoption authority. Prospective cohort data stays inside this context.
    pub fn rehearsed(snapshot: &ProjectSnapshot, prepared: &PreparedScopedChange) -> Result<Self> {
        rehearsal::eligible(prepared)?;
        let mut context = Self::prepared(snapshot, prepared)?;
        context.adoption_target = snapshot.active_revision.clone();
        Ok(context)
    }
    /// Two prospective managed evolutions over one exact live basis. Only
    /// independently regenerated manifests/captures are inserted; no cohort
    /// metadata, schema or authority from arbitrary contexts is combined.
    pub fn rehearsed_pair(
        snapshot: &ProjectSnapshot,
        first: &PreparedScopedChange,
        second: &PreparedScopedChange,
    ) -> Result<Self> {
        for prepared in [first, second] {
            rehearsal::eligible(prepared)?;
            if prepared.manifest.transition != ScopeTransition::Evolution {
                return Err(compiler::error(
                    "paired rehearsal supports managed evolutions only",
                ));
            }
        }
        if first.manifest.output == second.manifest.output
            || first.target.artifact == second.target.artifact
        {
            return Err(compiler::error(
                "paired rehearsal needs two distinct prospective executables",
            ));
        }
        let mut context = Self::rehearsed(snapshot, first)?;
        // Validate the second separately against the unchanged live snapshot.
        Self::rehearsed(snapshot, second)?;
        if first.manifest.basis != second.manifest.basis
            || first.manifest.layers != second.manifest.layers
            || first.manifest.active != second.manifest.active
        {
            return Err(compiler::error(
                "paired evolutions do not preserve the same frozen layer basis",
            ));
        }
        retain(&mut context.snapshot, second.candidate())?;
        retain(&mut context.snapshot, second.target())?;
        context
            .snapshot
            .scalar_scope_mut()?
            .compositions
            .insert(second.manifest.output.clone(), second.manifest.clone());
        context
            .projected_seeds
            .insert(second.initialized.identity()?);
        // Every correspondence is regenerated in the combined, bounded source
        // registry. Equal IDs with unequal proofs are an error, never last-win.
        let mut proofs = first.correspondences.clone();
        for (id, proof) in &second.correspondences {
            if proofs.get(id).is_some_and(|prior| prior != proof) {
                return Err(compiler::error("paired correspondence identity collision"));
            }
            proofs.insert(id.clone(), proof.clone());
        }
        context = context.with_correspondences(&proofs)?;
        for prepared in [first, second] {
            context.verify_seed(prepared.target(), &snapshot.data, snapshot.clock_day)?;
            if merged_data(prepared.target(), &snapshot.data)? != prepared.initialized {
                return Err(compiler::error("paired evolution seed is not an additive projection of the frozen business input"));
            }
        }
        Ok(context)
    }
    pub(crate) fn rehearsals(
        snapshot: &ProjectSnapshot,
        prepared: &[PreparedScopedChange],
    ) -> Result<Self> {
        match prepared {
            [single] => Self::rehearsed(snapshot, single),
            [first, second] => Self::rehearsed_pair(snapshot, first, second),
            _ => Err(compiler::error(
                "rehearsal must name one prepared target or two managed evolutions",
            )),
        }
    }
    pub(crate) fn provenance_columns(&self, source: &CapturedProgram) -> Result<ProvenanceColumns> {
        if let Some(owned) = &self.owned {
            if owned.contains(source) {
                return Ok(ProvenanceColumns::default());
            }
            compiler::reject_reserved(&source.program)?;
            return Ok(ProvenanceColumns::default());
        }
        source.validate()?;
        let id = revision(source)?;
        let Some(manifest) = self.snapshot.scalar_scope()?.compositions.get(&id) else {
            compiler::reject_reserved(&source.program)?;
            return Ok(ProvenanceColumns::default());
        };
        if program(&self.snapshot, &id)? != source
            || compiler::compile(&self.snapshot, manifest)? != *source
        {
            return Err(compiler::error(
                "comparison source does not regenerate from its trusted manifest",
            ));
        }
        let business = program(&self.snapshot, &manifest.business)?;
        compiler::reject_reserved(&business.program)?;
        let mut result = ProvenanceColumns::default();
        for output in &source.program.outputs {
            let original = business
                .program
                .outputs
                .iter()
                .find(|o| o.id == output.id)
                .ok_or_else(|| compiler::error("compiler introduced an unrecognized output"))?;
            result.outputs.insert(
                output.id.clone(),
                output
                    .columns
                    .iter()
                    .filter(|c| !original.columns.iter().any(|old| old.id == c.id))
                    .map(|c| c.id.clone())
                    .collect(),
            );
        }
        fn columns(view: &ViewDefinition) -> &[Column] {
            match &view.kind {
                ViewKind::List { columns, .. } | ViewKind::Detail { columns, .. } => columns,
                _ => &[],
            }
        }
        for view in &source.program.views {
            let original = business
                .program
                .views
                .iter()
                .find(|v| v.id == view.id)
                .ok_or_else(|| compiler::error("compiler introduced an unrecognized view"))?;
            result.views.insert(
                view.id.clone(),
                columns(view)
                    .iter()
                    .filter(|c| !columns(original).iter().any(|old| old.id == c.id))
                    .map(|c| c.id.clone())
                    .collect(),
            );
        }
        Ok(result)
    }
    pub fn contains_managed_source(&self, source: &CapturedProgram) -> bool {
        if let Some(owned) = &self.owned {
            return owned.contains(source);
        }
        self.snapshot.scalar_scope().is_ok_and(|state| {
            revision(source).ok().is_some_and(|id| {
                state.compositions.contains_key(&id)
                    && program(&self.snapshot, &id).is_ok_and(|p| p == source)
            })
        })
    }
    pub(crate) fn uses_owned_replay_recipe(&self, target: &CapturedProgram) -> bool {
        self.owned
            .as_ref()
            .is_some_and(|owned| owned.contains(target))
    }
    pub fn admit_target(&self, target: &CapturedProgram) -> Result<()> {
        if self.owned.is_some() {
            target.validate()?;
            if revision(target)? == self.adoption_target
                && self
                    .owned
                    .as_ref()
                    .expect("owned context")
                    .permits_target(target)?
            {
                return Ok(());
            }
            return Err(compiler::error(
                "owned read checks require the exact current executable",
            ));
        }
        target.validate()?;
        let id = revision(target)?;
        if self.snapshot.scalar_scope()?.compositions.is_empty() {
            return compiler::reject_reserved(&target.program);
        }
        if id == self.adoption_target
            && !self.snapshot.scalar_scope()?.compositions.contains_key(&id)
            && program(&self.snapshot, &id)? == target
        {
            return compiler::reject_reserved(&target.program);
        }
        if id != self.adoption_target
            || !self.snapshot.scalar_scope()?.compositions.contains_key(&id)
            || program(&self.snapshot, &id)? != target
        {
            return Err(compiler::error(
                "managed work needs a freshly verified preserved-history envelope",
            ));
        }
        Ok(())
    }
    /// Authenticate the ordinary additive mapping, then apply only exact
    /// retained initialization transitions whose frozen input equals this seed.
    /// Business values, identities and events remain unchanged. Return the
    /// actual replay seed so evidence never names a different scenario.
    pub fn project_seed(
        &self,
        source: &CapturedProgram,
        original: &DataSnapshot,
        target: &CapturedProgram,
        mapped: &DataSnapshot,
        day: i32,
    ) -> Result<(Self, DataSnapshot)> {
        if let Some(owned) = &self.owned {
            return Ok((
                self.clone(),
                owned.project_seed(source, original, target, mapped, day)?,
            ));
        }
        self.verify_seed(source, original, day)?;
        let authenticated = self.known_seed(&original.identity()?)?;
        if crate::product_runtime::has_protected_fields(target) && !authenticated {
            return Err(compiler::error(
                "an unverified raw seed cannot grant scope metadata authority",
            ));
        }
        // Use the interpreter's exact typed additive merge, including active
        // entity labels and constraints, while preserving every business fact.
        let expected = merged_data(target, original)?;
        if expected != *mapped {
            return Err(compiler::error(
                "scope scene mapping changed protected seed facts",
            ));
        }
        let mut initialized = original.clone();
        let mut lineage = vec![];
        let mut seen = BTreeSet::new();
        let mut next = Some(revision(target)?);
        while let Some(id) = next {
            if !seen.insert(id.clone()) {
                return Err(compiler::error("cyclic scope projection lineage"));
            }
            let Some(manifest) = self.snapshot.scalar_scope()?.compositions.get(&id) else {
                break;
            };
            lineage.push(manifest);
            next = manifest.previous.clone();
        }
        for manifest in lineage.into_iter().rev() {
            if initialized.identity()? != manifest.basis.data.identity()?
                || (manifest.transition == ScopeTransition::Adoption && day != manifest.basis.day)
            {
                continue;
            }
            let target = program(&self.snapshot, &manifest.output)?;
            initialized = if manifest.transition == ScopeTransition::Adoption {
                let id = manifest
                    .layers
                    .last()
                    .ok_or_else(|| compiler::error("initialization layer missing"))?;
                let layer = &self.snapshot.scalar_scope()?.layers[id];
                let (data, receipt) = history::initialize(&self.snapshot, layer, target)?;
                if !self
                    .snapshot
                    .scalar_scope()?
                    .initializations
                    .contains(&receipt)
                {
                    return Err(compiler::error(
                        "initialization projection differs from retained receipt",
                    ));
                }
                data
            } else {
                merged_data(target, &initialized)?
            };
        }
        // Keep the authenticated input frame unless an exact retained
        // transition above changed it. The interpreter already merges ordinary
        // target schemas on start; manufacturing another schema-only seed here
        // would lose durable provenance when an older scene is captured again.
        let mut result = self.clone();
        // Ordinary synthetic scenes remain usable as ordinary scenes, but
        // projecting one does not manufacture authority for a later layer.
        if authenticated {
            result.projected_seeds.insert(initialized.identity()?);
        }
        if result.verify_seed(target, &initialized, day).is_err() {
            let derived =
                correspondence::derive(self, source, original, target, day, &initialized)?;
            initialized = derived.seed.clone();
            result.insert_correspondence(derived)?;
        } else if initialized != *original {
            let operation_seed = original.clone();
            let checked = correspondence::VerifiedCorrespondence {
                proof: ScopeCorrespondence {
                    source: source.clone(),
                    original: original.clone(),
                    target: revision(target)?,
                    day,
                    projected: initialized.identity()?,
                    operation_seed: operation_seed.identity()?,
                    scenario: None,
                },
                seed: initialized.clone(),
                frames: result.frames_for(target, &initialized)?,
                operation_seed,
            };
            result.insert_correspondence(checked)?;
        }
        result.verify_seed(target, &initialized, day)?;
        Ok((result, initialized))
    }
    pub fn verify_seed(
        &self,
        target: &CapturedProgram,
        data: &DataSnapshot,
        day: i32,
    ) -> Result<()> {
        if let Some(owned) = &self.owned {
            return owned.verify_seed(target, data, day);
        }
        if crate::product_runtime::has_protected_fields(target) {
            let digest = data.identity()?;
            let known = self.known_seed(&digest)?;
            if !known {
                return Err(compiler::error("metadata-bearing scene seed lacks an authenticated frozen snapshot or exact initialization receipt"));
            }
        }
        self.verify_state(target, data, day)
    }
    fn known_seed(&self, digest: &Digest) -> Result<bool> {
        // Evolution and withdrawal add no layer initialization receipt. Their
        // exact initialized seeds remain reproducible from verified immutable
        // basis/source pairs after restart and subsequent business writes.
        for manifest in self.snapshot.scalar_scope()?.compositions.values() {
            if matches!(
                manifest.transition,
                ScopeTransition::Evolution | ScopeTransition::Withdrawal
            ) && merged_data(
                program(&self.snapshot, &manifest.output)?,
                &manifest.basis.data,
            )?
            .identity()?
                == *digest
            {
                return Ok(true);
            }
        }
        Ok(self.projected_seeds.contains(digest)
            || self.snapshot.data.identity()? == *digest
            || self
                .snapshot
                .scalar_scope()?
                .initializations
                .iter()
                .any(|r| r.after_data == *digest)
            || self
                .snapshot
                .scalar_scope()?
                .compositions
                .values()
                .any(|m| m.basis.data.identity().ok().as_ref() == Some(digest))
            || self
                .snapshot
                .adoptions
                .iter()
                .any(|a| a.plan.expected_data == *digest))
    }
    fn verify_state(&self, target: &CapturedProgram, data: &DataSnapshot, day: i32) -> Result<()> {
        if let Some(owned) = &self.owned {
            return owned.verify_state(target, data, day);
        }
        target.validate()?;
        data.validate()?;
        validate_day(day)?;
        let id = revision(target)?;
        if target.binding.project_id != self.snapshot.data.project_id
            || data.project_id != self.snapshot.data.project_id
        {
            return Err(compiler::error("scope replay belongs to another project"));
        }
        let Some(manifest) = self.snapshot.scalar_scope()?.compositions.get(&id) else {
            return compiler::reject_reserved(&target.program);
        };
        if program(&self.snapshot, &id)? != target
            || data.project_id != self.snapshot.data.project_id
        {
            return Err(compiler::error("scope source or project identity mismatch"));
        }
        let mut projected = self.snapshot.clone();
        projected.active_revision = id.clone();
        projected.data = data.clone();
        projected.clock_day = day;
        // Live receipt validation is unchanged. A historical replay may use
        // only a separately authenticated, independently derived input frame.
        let live = history::verify_history_layers(&projected, &manifest.layers);
        if live.is_ok() {
            return live;
        }
        for checked in self
            .correspondences
            .values()
            .filter(|c| c.proof.target == id)
        {
            if day >= checked.proof.day
                && data.generation >= checked.seed.generation
                && data.events.starts_with(&checked.seed.events)
                && history::verify_history_frames(&projected, &manifest.layers, &checked.frames)
                    .is_ok()
            {
                return Ok(());
            }
        }
        live
    }
}
impl ReplayAdmission for ScopedExecutionContext {
    fn begin_replay(
        &self,
        target: &CapturedProgram,
        scenario: &ScenarioSpec,
        graph: &DecisionGraph,
        cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) -> std::result::Result<Option<Box<dyn ReplayAdmission>>, AdapterError> {
        self.owned
            .as_ref()
            .map(|owned| owned.begin_replay(target, scenario, graph, cancelled))
            .transpose()
            .map_err(|e| AdapterError::Unsupported(e.to_string()))
    }

    fn replay_operation_ids(
        &self,
        target: &CapturedProgram,
        scenario: &ScenarioSpec,
    ) -> std::result::Result<Vec<Id>, AdapterError> {
        if let Some(owned) = &self.owned {
            return owned
                .operation_ids(target, scenario)
                .map_err(|e| AdapterError::Unsupported(e.to_string()));
        }
        self.verify_seed(target, &scenario.seed, scenario.clock_day)
            .map_err(|e| AdapterError::Unsupported(e.to_string()))?;
        let mut original = scenario.clone();
        original.seed = self
            .operation_seed(target, scenario)
            .map_err(|e| AdapterError::Unsupported(e.to_string()))?
            .clone();
        Ok(original.replay_operation_ids()?)
    }

    fn validate_seed(
        &self,
        target: &CapturedProgram,
        data: &DataSnapshot,
        day: i32,
    ) -> std::result::Result<(), AdapterError> {
        self.verify_seed(target, data, day)
            .map_err(|e| AdapterError::Unsupported(e.to_string()))
    }
    fn validate_state(
        &self,
        target: &CapturedProgram,
        data: &DataSnapshot,
        day: i32,
    ) -> std::result::Result<(), AdapterError> {
        self.verify_state(target, data, day)
            .map_err(|e| AdapterError::Unsupported(e.to_string()))
    }
}

#[cfg(test)]
impl ScopedExecutionContext {
    pub(crate) fn owned_replay_budget_for_test(mut self, budget: ProofBudget) -> Self {
        self.owned.as_mut().expect("owned fixture").budget = budget;
        self
    }
}
