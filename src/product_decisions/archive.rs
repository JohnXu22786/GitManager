use super::*;
#[path = "../tool_proposal_input.rs"]
mod bounded_input;

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Content {
    Scenes {
        scenes: Vec<AcceptedScene>,
    },
    Mappings {
        target: ArtifactRef,
        mappings: Vec<ImplementationMapping>,
    },
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Object {
    pub(super) version: u32,
    pub(super) content: Content,
}
/// Immutable scene and mapping objects, referenced by the store's atomically
/// committed graph/adoption receipt. Staging never activates an intention.
#[derive(Clone)]
pub struct IntentArchive {
    store: ProductStore,
}
impl IntentArchive {
    pub(super) fn retained_archive<'a>(
        &self,
        current: &ProjectSnapshot,
        decision: &ScopedDecision,
        scenes: &'a [AcceptedScene],
    ) -> Result<RetainedArchive<'a>> {
        if self.snapshot()? != *current {
            return Err(invalid("retained scene snapshot changed"));
        }
        if !current.decisions.decisions.contains(decision) {
            return Err(invalid("retained scene decision changed"));
        }
        let bytes = self.store.read_extension(&decision.witness)?;
        let Content::Scenes { scenes: archived } = decode(&bytes, &decision.witness)? else {
            return Err(invalid("expected accepted scenes, found another object"));
        };
        if archived != scenes {
            return Err(invalid("retained scenes differ from their exact witness package"));
        }
        for scene in &archived {
            scene.validate()?;
        }
        validate_scene_bindings(decision, &archived)?;
        if archived
            .iter()
            .map(|scene| scene.scenario.identity())
            .collect::<std::result::Result<Vec<_>, _>>()?
            != decision.scenarios
            || archived.iter().any(|scene| {
                scene.program.binding.project_id != current.data.project_id
                    || scene.scenario.seed.project_id != current.data.project_id
            })
        {
            return Err(invalid("accepted scenes differ from their exact stored intention"));
        }
        validate_rehearsal_scenes(&self.store.load()?, &decision.witness, &archived)?;
        if self.snapshot()? != *current {
            return Err(invalid("retained scene snapshot changed"));
        }
        Ok(RetainedArchive {
            witness: decision.witness.clone(),
            bytes,
            decision: decision.clone(),
            scenes,
        })
    }

    pub(crate) fn retained_scene_from_archive<'scene>(
        &self,
        current: &ProjectSnapshot,
        decision: &'scene ScopedDecision,
        scene: &'scene AcceptedScene,
        scene_index: usize,
        archive: &RetainedArchive<'_>,
    ) -> Result<RetainedScene<'scene>> {
        if archive.witness != decision.witness
            || archive.decision != *decision
            || !archive.scenes.get(scene_index).is_some_and(|stored| std::ptr::eq(stored, scene))
            || !current.decisions.decisions.contains(decision)
            || self.snapshot()? != *current
        {
            return Err(invalid("retained scene differs from its exact witness/source/frame"));
        }
        #[cfg(test)]
        super::locked_retained_boundary_for_test(super::LockedRetainedBoundaryForTest::WitnessRead);
        if self.store.read_extension(&archive.witness)? != archive.bytes {
            return Err(invalid("retained scene witness changed"));
        }
        if self.snapshot()? != *current {
            return Err(invalid("retained scene snapshot changed"));
        }
        Ok(RetainedScene::from_verified_archive_parts(
            current,
            decision,
            scene,
            &archive.witness,
        )?)
    }

    pub(crate) fn retained_scene<'scene>(
        &self,
        current: &ProjectSnapshot,
        decision: &'scene ScopedDecision,
        scene: &'scene AcceptedScene,
    ) -> Result<RetainedScene<'scene>> {
        if self.snapshot()? != *current {
            return Err(invalid("retained scene snapshot changed"));
        }
        let scenes = self.accepted_scenes(decision)?;
        if !scenes.contains(scene) || self.snapshot()? != *current {
            return Err(invalid(
                "scene differs from its exact retained witness package",
            ));
        }
        let package = serde_json::to_value(Object {
            version: 1,
            content: Content::Scenes { scenes },
        })
        .map_err(|e| invalid(&e.to_string()))?;
        let archived = serde_json::to_value(scene).map_err(|e| invalid(&e.to_string()))?;
        Ok(RetainedScene::from_verified_archive(
            current,
            decision,
            scene.program(),
            scene.scenario(),
            &archived,
            &package,
        )?)
    }

    pub(super) fn matches_locked_current(
        &self, locked: &crate::product_store::LockedCurrent<'_>,
        expected: &ProjectSnapshot,
    ) -> Result<bool> {
        Ok(locked.matches(&self.store, expected)?)
    }
    pub(super) fn matches_current(
        &self, expected: &ProjectSnapshot,
        locked: Option<&crate::product_store::LockedCurrent<'_>>,
    ) -> Result<bool> {
        match locked {
            Some(locked) => self.matches_locked_current(locked, expected),
            None => Ok(self.snapshot()? == *expected),
        }
    }
    pub(super) fn snapshot(&self) -> Result<ProjectSnapshot> {
        Ok(self.store.load()?)
    }
    pub(super) fn snapshot_with_validated_registry(
        &self,
    ) -> Result<(ProjectSnapshot, Option<crate::product_store::scope::ValidatedOwnedSnapshot>)> {
        Ok(self.store.load_with_retained_snapshot()?)
    }
    #[cfg(test)]
    pub(crate) fn assert_retained_snapshot_owner_move_for_test(&self, expected: &ProjectSnapshot) {
        let expect_owned = expected.owned_scope().is_ok();
        let check = || {
            let (mut returned, retained) = ProductStore::assert_returned_snapshot_pair_owner_move_for_test(
                || self.snapshot_with_validated_registry()
            ).unwrap();
            assert_eq!(&returned, expected);
            assert_eq!(retained.is_some(), expect_owned);
            if let Some(retained) = retained {
                assert!(retained.belongs_to(&returned));
                assert_eq!(retained.snapshot(), expected);
                // Test-only mutation of the independent caller DTO cannot
                // mutate the retained proof's own snapshot or authority.
                returned.magic.push('!');
                assert!(!retained.belongs_to(&returned));
                assert_eq!(retained.snapshot(), expected);
            }
        };
        let initial = self.store.validation_cache_stats();
        check();
        let cold = self.store.validation_cache_stats();
        assert_eq!(cold, (initial.0, initial.1 + 1));
        check();
        let warm = self.store.validation_cache_stats();
        assert_eq!(warm, (cold.0 + 1, cold.1));

        let refused = self.store.with_verified_snapshot(|snapshot, archive| {
            assert_eq!(snapshot, expected);
            assert_eq!(archive.is_some(), expect_owned);
            if let Some(archive) = archive { assert!(archive.belongs_to(snapshot)); }
            Err::<(), _>(crate::product_store::StoreError::Conflict("retained snapshot invalidation control".into()))
        });
        assert!(matches!(refused, Err(crate::product_store::StoreError::Conflict(ref reason))
            if reason == "retained snapshot invalidation control"));
        let before_retry = self.store.validation_cache_stats();
        check();
        assert_eq!(self.store.validation_cache_stats(), (before_retry.0, before_retry.1 + 1));
        eprintln!("RETAINED_SNAPSHOT_OWNER_MOVE owned={expect_owned} cold=true warm=true retry=true");
    }
    pub fn new(store: ProductStore) -> Self {
        Self { store }
    }
    /// Checked historical scene bodies for a decision still present in this
    /// store. Integrity and exact graph bindings are verified; this read does
    /// not claim that historical observations are fresh execution evidence.
    pub fn accepted_scenes(&self, decision: &ScopedDecision) -> Result<Vec<AcceptedScene>> {
        let current = self.store.load()?;
        if !current.decisions.decisions.contains(decision) {
            return Err(DecisionError::Unverified(
                "The selected intention changed or is not in this saved tool".into(),
            ));
        }
        let scenes = self.load(&decision.witness)?;
        validate_scene_bindings(decision, &scenes)?;
        if scenes
            .iter()
            .map(|scene| scene.scenario.identity())
            .collect::<std::result::Result<Vec<_>, _>>()?
            != decision.scenarios
            || scenes.iter().any(|scene| {
                scene.program.binding.project_id != current.data.project_id
                    || scene.scenario.seed.project_id != current.data.project_id
            })
        {
            return Err(invalid(
                "accepted scenes differ from their exact stored intention",
            ));
        }
        if self.store.load()? != current {
            return Err(DecisionError::Unverified(
                "Saved work changed while reading intention history".into(),
            ));
        }
        Ok(scenes)
    }
    pub(super) fn stage(&self, scenes: &[AcceptedScene]) -> Result<Digest> {
        if scenes.is_empty() || scenes.len() > MAX_ITEMS {
            return Err(invalid("accepted scene count is outside limits"));
        }
        for scene in scenes {
            scene.validate()?;
        }
        self.write(Content::Scenes {
            scenes: scenes.to_vec(),
        })
    }
    pub(super) fn stage_mappings(
        &self,
        target: &ArtifactRef,
        mappings: &[ImplementationMapping],
    ) -> Result<Digest> {
        target.validate()?;
        if mappings.len() > MAX_ITEMS {
            return Err(invalid("mapping count exceeds limits"));
        }
        self.write(Content::Mappings {
            target: target.clone(),
            mappings: mappings.to_vec(),
        })
    }
    pub(super) fn write(&self, content: Content) -> Result<Digest> {
        let object = Object {
            version: 1,
            content,
        };
        let bytes = canonical_bytes(&object)?;
        if bytes.len() > crate::product_store::MAX_INTENTION_OBJECT_BYTES {
            return Err(invalid("intention object exceeds archive byte limit"));
        }
        let digest = canonical_digest(IdentityDomain::Evidence, &object)?;
        if self.store.stage_extension(&bytes)? != digest {
            return Err(invalid(
                "store extension identity differs from typed intention object",
            ));
        }
        Ok(digest)
    }
    pub(super) fn read(&self, digest: &Digest) -> Result<Content> {
        decode(&self.store.read_extension(digest)?, digest)
    }
    pub(super) fn load(&self, digest: &Digest) -> Result<Vec<AcceptedScene>> {
        let snapshot = self.store.load()?;
        self.load_for_snapshot(&snapshot, digest)
    }
    /// Validate an archived witness against a caller's already authenticated
    /// immutable snapshot. Locked transition verification has loaded and
    /// authenticated this exact basis before it enters policy callbacks, so
    /// reloading CURRENT here would repeat the entire OwnedV2 history proof.
    pub(super) fn load_for_snapshot(
        &self,
        snapshot: &ProjectSnapshot,
        digest: &Digest,
    ) -> Result<Vec<AcceptedScene>> {
        let Content::Scenes { scenes } = self.read(digest)? else {
            return Err(invalid("expected accepted scenes, found another object"));
        };
        if scenes.is_empty() || scenes.len() > MAX_ITEMS {
            return Err(invalid("accepted scene count invalid"));
        }
        for s in &scenes {
            s.validate()?;
        }
        validate_rehearsal_scenes(snapshot, digest, &scenes)?;
        Ok(scenes)
    }
    pub(super) fn load_mappings(
        &self,
        digest: &Digest,
        target: &ArtifactRef,
    ) -> Result<Vec<ImplementationMapping>> {
        let Content::Mappings {
            target: bound,
            mappings,
        } = self.read(digest)?
        else {
            return Err(invalid("adoption mapping receipt is missing"));
        };
        if bound != *target || mappings.len() > MAX_ITEMS {
            return Err(invalid("mapping receipt belongs to another program"));
        }
        Ok(mappings)
    }
}
pub(super) struct RetainedArchive<'a> {
    witness: Digest,
    bytes: Vec<u8>,
    decision: ScopedDecision,
    scenes: &'a [AcceptedScene],
}
/// Link already validated, immutable scenes to the exact prospective proof
/// recorded with their decision. The store verifies those decision births;
/// the archive supplies the independently checksummed scene bytes.
pub(super) fn validate_rehearsal_scenes(
    snapshot: &ProjectSnapshot,
    witness: &Digest,
    scenes: &[AcceptedScene],
) -> Result<()> {
    if let crate::product_store::scope::ScopeEnvelope::OwnedV2(state) = &snapshot.scope {
        return validate_owned_rehearsal_scenes(snapshot, state, witness, scenes);
    }
    let proofs: Vec<_> = snapshot
        .scalar_scope()?
        .rehearsals
        .values()
        .filter(|proof| proof.witnesses.values().any(|digest| digest == witness))
        .collect();
    if proofs.is_empty() {
        return Ok(());
    }
    let sources: BTreeMap<_, _> = snapshot
        .programs
        .iter()
        .map(|source| Ok((canonical_digest(IdentityDomain::Source, source)?, source)))
        .collect::<Result<_>>()?;
    let identities = scenes
        .iter()
        .map(|scene| scene.scenario.identity())
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let mut recordings: BTreeMap<&Id, Vec<_>> = BTreeMap::new();
    for proof in proofs {
        recordings
            .entry(&proof.recorded_by)
            .or_default()
            .push(proof);
    }
    for proofs in recordings.values() {
        let first = proofs[0];
        let expected: Vec<_> = match proofs.as_slice() {
            [single] => vec![&single.manifest.basis.active, &single.manifest.output],
            [a, b]
                if a.manifest.basis == b.manifest.basis
                    && a.witnesses == b.witnesses
                    && a.recorded_revision == b.recorded_revision =>
            {
                vec![&a.manifest.output, &b.manifest.output]
            }
            _ => {
                return Err(invalid(
                    "rehearsal package has an ambiguous recording inventory",
                ))
            }
        };
        let expected: Vec<_> = expected
            .into_iter()
            .map(|id| {
                sources
                    .get(id)
                    .copied()
                    .ok_or_else(|| invalid("rehearsal experienced capture is missing"))
            })
            .collect::<Result<_>>()?;
        if expected
            .iter()
            .any(|source| !scenes.iter().any(|scene| &scene.program == *source))
            || scenes
                .iter()
                .any(|scene| !expected.contains(&&scene.program))
        {
            return Err(invalid(
                "rehearsal witness differs from its exact experienced source pair",
            ));
        }
        if proofs.len() == 2
            && (scenes.len() != 2
                || scenes[0].scenario != scenes[1].scenario
                || scenes[0].scenario.seed != first.manifest.basis.data
                || scenes[0].scenario.clock_day != first.manifest.basis.day)
        {
            return Err(invalid(
                "paired rehearsal witness changed its shared frozen business input",
            ));
        }
        for (id, digest) in &first.witnesses {
            if digest != witness {
                continue;
            }
            let decision = snapshot
                .decisions
                .decisions
                .iter()
                .find(|decision| &decision.id == id)
                .ok_or_else(|| invalid("rehearsal decision is missing"))?;
            if decision.witness != *witness || decision.scenarios != identities {
                return Err(invalid(
                    "rehearsal scene identities differ from their recorded decision",
                ));
            }
        }
    }
    Ok(())
}
pub(super) fn decode(bytes: &[u8], digest: &Digest) -> Result<Content> {
    let value = bounded_input::parse_json_bytes_with_limit(
        bytes,
        crate::product_store::MAX_INTENTION_OBJECT_BYTES,
    )
    .map_err(|e| invalid(&e.to_string()))?;
    let object: Object = serde_json::from_value(value).map_err(|e| invalid(&e.to_string()))?;
    if bytes != canonical_bytes(&object)?
        || object.version != 1
        || canonical_digest(IdentityDomain::Evidence, &object)? != *digest
    {
        return Err(invalid("intention object version or identity mismatch"));
    }
    Ok(object.content)
}

/// Exact counterpart membership or the same closed business input with only
/// the separately authenticated seed omitted. No owner clone or new authority.
#[derive(Clone, Copy)]
pub(super) enum OwnedPairFrame<'a> {
    Exact(&'a ScenarioSpec),
    ExceptSeed(&'a ScenarioSpec),
}
impl OwnedPairFrame<'_> {
    fn matches(self, candidate: &ScenarioSpec) -> bool {
        match self {
            Self::Exact(expected) => candidate == expected,
            Self::ExceptSeed(expected) => {
                let ScenarioSpec {version,id,label,seed:_,session,clock_day,random_seed,inputs,validity} = expected;
                version == &candidate.version && id == &candidate.id && label == &candidate.label
                    && session == &candidate.session && clock_day == &candidate.clock_day
                    && random_seed == &candidate.random_seed && inputs == &candidate.inputs
                    && validity == &candidate.validity
            }
        }
    }
}
pub(super) fn find_owned_pair_counterpart<'scene>(
    scenes: &'scene [AcceptedScene], expected_program: &CapturedProgram, frame: OwnedPairFrame<'_>,
) -> Option<&'scene AcceptedScene> {
    let matched = scenes.iter().find(|other| &other.program == expected_program && frame.matches(&other.scenario));
    #[cfg(test)]
    observe_owned_pair_lookup(frame, matched.is_some());
    matched
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct OwnedPairLookupsForTest {
    pub exact_hits:usize, pub exact_misses:usize, pub except_seed_hits:usize, pub except_seed_misses:usize,
}
#[cfg(test)]
thread_local! {
    static OWNED_PAIR_LOOKUPS: std::cell::Cell<Option<OwnedPairLookupsForTest>> = const {std::cell::Cell::new(None)};
}
#[cfg(test)]
pub(crate) fn with_owned_pair_lookups_for_test<T>(run:impl FnOnce()->T)->(T,OwnedPairLookupsForTest) {
    struct Clear;
    impl Drop for Clear {fn drop(&mut self){OWNED_PAIR_LOOKUPS.with(|v|v.set(None));}}
    OWNED_PAIR_LOOKUPS.with(|v|{assert!(v.get().is_none());v.set(Some(OwnedPairLookupsForTest::default()));});
    let _clear=Clear;
    let result=run();
    (result,OWNED_PAIR_LOOKUPS.with(|v|v.get().unwrap()))
}
#[cfg(test)]
fn observe_owned_pair_lookup(frame:OwnedPairFrame<'_>,hit:bool){
    OWNED_PAIR_LOOKUPS.with(|v|if let Some(mut count)=v.get(){
        match (frame,hit){
            (OwnedPairFrame::Exact(_),true)=>count.exact_hits+=1,
            (OwnedPairFrame::Exact(_),false)=>count.exact_misses+=1,
            (OwnedPairFrame::ExceptSeed(_),true)=>count.except_seed_hits+=1,
            (OwnedPairFrame::ExceptSeed(_),false)=>count.except_seed_misses+=1,
        }
        v.set(Some(count));
    });
}
#[cfg(test)]
pub(crate) fn owned_pair_frozen_oracle_for_test(
    scenes:&[AcceptedScene],expected_program:&CapturedProgram,expected:&ScenarioSpec,
)->(Option<usize>,Option<usize>){
    let old_exact=scenes.iter().position(|other|&other.program==expected_program && &other.scenario==expected);
    let old_except_seed=scenes.iter().position(|other|{
        let mut frame=other.scenario.clone();
        frame.seed=expected.seed.clone();
        &other.program==expected_program && &frame==expected
    });
    let index=|matched:Option<&AcceptedScene>|matched.and_then(|scene|scenes.iter().position(|other|std::ptr::eq(other,scene)));
    let exact=index(find_owned_pair_counterpart(scenes,expected_program,OwnedPairFrame::Exact(expected)));
    let except_seed=index(find_owned_pair_counterpart(scenes,expected_program,OwnedPairFrame::ExceptSeed(expected)));
    assert_eq!(exact,old_exact);
    assert_eq!(except_seed,old_except_seed);
    (exact,except_seed)
}

fn validate_owned_rehearsal_scenes(
    snapshot: &ProjectSnapshot,
    state: &crate::product_store::scope::OwnedScopeStateV2,
    witness: &Digest,
    scenes: &[AcceptedScene],
) -> Result<()> {
    let identities = scenes
        .iter()
        .map(|s| s.scenario.identity())
        .collect::<std::result::Result<Vec<_>, _>>()?;
    for proof in state
        .rehearsals
        .values()
        .filter(|p| p.witnesses.values().any(|w| w == witness))
    {
        let basis = &proof.manifest.basis.frozen;
        let source = |id: &Digest| {
            snapshot
                .programs
                .iter()
                .find(|p| canonical_digest(IdentityDomain::Source, *p).ok().as_ref() == Some(id))
                .ok_or_else(|| invalid("owned rehearsal source missing"))
        };
        let before = source(&basis.active)?;
        let after = source(&proof.manifest.output)?;
        if scenes.len() < 2
            || !scenes.iter().any(|s| &s.program == before)
            || !scenes.iter().any(|s| &s.program == after)
            || scenes
                .iter()
                .any(|s| &s.program != before && &s.program != after)
        {
            return Err(invalid(
                "owned witness does not cover its exact experienced source pair",
            ));
        }
        for scene in scenes {
            let expected_seed = if &scene.program == before {
                basis.data.identity()?
            } else {
                proof.seed.clone()
            };
            if scene.scenario.seed.identity()? != expected_seed
                || scene.scenario.session != basis.session
                || scene.scenario.clock_day != basis.day
                || scene.scenario.random_seed != 0
            {
                return Err(invalid(
                    "owned witness changed its original/initialized frame",
                ));
            }
            let opposite = if &scene.program == before { after } else { before };
            // The preceding membership guard closed the program pair. An
            // identical before/after still cannot provide a distinct source.
            if opposite == &scene.program
                || find_owned_pair_counterpart(scenes, opposite, OwnedPairFrame::ExceptSeed(&scene.scenario)).is_none()
            {
                return Err(invalid("owned witness lacks its exact paired input frame"));
            }
        }
        for (id, digest) in &proof.witnesses {
            if digest != witness {
                continue;
            }
            let decision = snapshot
                .decisions
                .decisions
                .iter()
                .find(|d| &d.id == id)
                .ok_or_else(|| invalid("owned witness decision missing"))?;
            if decision.witness != *witness || decision.scenarios != identities {
                return Err(invalid(
                    "owned witness scenario inventory differs from recorded decision",
                ));
            }
        }
    }
    Ok(())
}
