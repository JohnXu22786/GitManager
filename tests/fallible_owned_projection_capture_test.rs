//! Focused fixture assembly for the private decoded OwnedV2 capture tests.
#[path = "fixtures/common_fact/mod.rs"]
mod common;
#[path = "fixtures/product_runtime/mod.rs"]
mod runtime_fixture;
#[path = "fixtures/product_scope/mod.rs"]
mod scope_fixture;
#[path = "fixtures/owned_recovery/mod.rs"]
mod owned_recovery_fixture;

mod fixture {
    use crate::product_contract::{AppDefinition, CapturedProgram};

    pub trait CaptureInput { fn capture(self) -> CapturedProgram; }
    impl CaptureInput for AppDefinition {
        fn capture(self) -> CapturedProgram { crate::common::capture(&self) }
    }
    impl CaptureInput for serde_json::Value {
        fn capture(self) -> CapturedProgram { crate::runtime_fixture::capture(self) }
    }
    pub fn capture<T: CaptureInput>(value: T) -> CapturedProgram { value.capture() }
    pub fn organizer() -> serde_json::Value { crate::runtime_fixture::organizer() }
    pub fn program(pause: bool) -> CapturedProgram { crate::scope_fixture::program(pause) }
    pub fn query(entity: &str) -> serde_json::Value { crate::runtime_fixture::query(entity) }
    pub fn seed(program: &CapturedProgram) -> crate::product_contract::DataSnapshot { crate::runtime_fixture::seed(program) }
    pub fn decisions() -> crate::product_contract::DecisionGraph { crate::runtime_fixture::decisions() }
    pub fn add(name: &str) -> crate::product_contract::SemanticInput { crate::runtime_fixture::add(name) }
}

#[path = "../src/product_alloc.rs"]
mod product_alloc;
#[path = "../src/product_json.rs"]
mod product_json;
#[path = "../src/product_app.rs"]
mod product_app;
#[path = "../src/product_backup.rs"]
mod product_backup;
#[path = "../src/product_contract.rs"]
mod product_contract;
#[path = "../src/product_decisions/mod.rs"]
mod product_decisions;
#[path = "../src/product_locations.rs"]
mod product_locations;
#[path = "../src/product_protocol.rs"]
mod product_protocol;
#[path = "../src/product_runtime/mod.rs"]
mod product_runtime;
#[path = "../src/product_store/mod.rs"]
mod product_store;

use product_contract::*;
use product_store::{ProductStore, scope::*};
use std::sync::{Arc, atomic::AtomicBool};

fn cancel() -> Arc<AtomicBool> { Arc::new(AtomicBool::new(false)) }
fn witnesses(store: &ProductStore) -> Vec<LifecycleWitness> {
    let snapshot = store.load().unwrap();
    let row = |done: bool| {
        let record = snapshot.data.records.iter().find(|record| {
            record.entity == "job" && (record.values.get("status") == Some(&DataValue::Text { value: "done".into() })) == done
        }).unwrap();
        RecordRef { entity: record.entity.clone(), record: record.id.clone() }
    };
    [OwnedSourceSide::Before, OwnedSourceSide::After].into_iter().map(|side| LifecycleWitness {
        side,
        scenario: ScenarioSpec {
            version: 1, id: "capture-fixture".into(), label: "Capture fixture".into(),
            seed: snapshot.data.clone(), session: snapshot.session.clone(), clock_day: snapshot.clock_day,
            random_seed: 0, inputs: vec![SemanticInput::Observe { point: "capture".into() }], validity: vec![],
        },
        completed: row(true), unfinished: row(false),
    }).collect()
}

#[test]
fn committed_owned_lineage_can_continue_common_fact_recording() {
    let (_dir, store, a, b) = owned_recovery_fixture::setup_unrecorded_basis();
    let first = owned_recovery_fixture::prepare_with_operation(&store, &a, &b, "initial-owned");
    let choice = owned_recovery_fixture::policy_choice(&first);
    let scenes = owned_recovery_fixture::action_scenes(&store, &first);
    let change = owned_recovery_fixture::engine(&store)
        .prepare_owned_choice(&store, first, choice, scenes, "initial-owned")
        .unwrap();
    let committed = owned_recovery_fixture::engine(&store).adopt(&store, &change).unwrap();
    assert!(matches!(&committed.scope, ScopeEnvelope::OwnedV2(state) if !state.layers.is_empty()));

    let before = store.load().unwrap();
    let first_owned = before.owned_scope().unwrap().clone();
    // A new independent layer is authored on the exact active output of the
    // committed predecessor. The next compiler must carry its protected
    // metadata and behavior forward while adding this layer's own gates.
    let baseline = before.program().unwrap().clone();
    let mut app = baseline.program.clone();
    let add = app.actions.iter_mut().find(|action| action.id == "add").unwrap();
    add.steps.push(Statement::SetState {
        state: owned_recovery_fixture::MARKER.into(),
        value: crate::common::text(""),
    });
    let candidate = crate::common::capture(&app);
    let request = OwnedPreviewRequest {
        inventory: CommonFactInventoryRequest {
            snapshot: canonical_digest(IdentityDomain::Data, &before).unwrap(),
            sources: OwnedSourceRequest {
                before: canonical_digest(IdentityDomain::Source, &baseline).unwrap(),
                after: canonical_digest(IdentityDomain::Source, &candidate).unwrap(),
                root_entity: "job".into(),
                edits: vec![OwnedSpanEdit {
                    id: "continue-add".into(),
                    before: crate::common::endpoint(
                        &baseline,
                        "add",
                        vec![],
                        baseline.program.actions.iter().find(|action| action.id == "add").unwrap().steps.len(),
                        0,
                        None,
                    ),
                    after: crate::common::endpoint(
                        &candidate,
                        "add",
                        vec![],
                        baseline.program.actions.iter().find(|action| action.id == "add").unwrap().steps.len(),
                        1,
                        None,
                    ),
                }],
            },
            lifecycle: CommonFactLifecycleSuggestion {
                entity: "job".into(),
                before: crate::common::done("record"),
                after: crate::common::done("record"),
                meaning: "Done jobs remain completed history; other jobs remain unfinished".into(),
            },
        },
        auxiliary: vec![],
        population: ScopePopulation::All,
        excluded_records: vec![],
        operations: baseline.program.actions.iter().map(|action| action.id.clone()).collect(),
        availability: OwnedPreviewAvailability::NullableAddedBoolean,
        purpose: "Continue a committed OwnedV2 lineage".into(),
    };
    let mut host = LifecycleAcceptanceHost::prepare(
        &store,
        &candidate,
        &request,
        &witnesses(&store),
        ProofBudget::default(),
        cancel(),
    )
    .unwrap();
    let accepted = host.synthetic_operator_accept_for_test(&store).unwrap();
    let live_path = _dir.path().join("store");
    let original_pointer = std::fs::read(live_path.join("CURRENT")).unwrap();
    let engine = owned_recovery_fixture::engine(&store);
    let stopped = Arc::new(AtomicBool::new(true));
    let cancelled = engine.prepare_owned_change(
        &store, &candidate, &request, &accepted, "owned-continuation",
        ProofBudget::default(), stopped.clone(),
    );
    assert!(matches!(cancelled, Err(product_decisions::DecisionError::Store(
        product_store::StoreError::Invalid(ref cause)))
        if cause == "Common factual admission: budget: cancelled or cumulative elapsed budget exhausted"));
    assert_eq!(std::fs::read(live_path.join("CURRENT")).unwrap(), original_pointer);
    assert_eq!(ProductStore::open(&live_path).unwrap().load().unwrap(), before);
    stopped.store(false, std::sync::atomic::Ordering::Release);
    let (continuation, report) = engine
        .prepare_owned_change(
            &store,
            &candidate,
            &request,
            &accepted,
            "owned-continuation",
            ProofBudget::default(),
            stopped,
        )
        .unwrap();
    // Existing committed decisions replay against the validated candidate.
    // Still require fresh operation-level action scenes below before adoption.
    assert_eq!(report.disposition, product_decisions::CheckDisposition::Ready);
    assert_eq!(store.load().unwrap(), before);
    assert_eq!(continuation.operation_id(), "owned-continuation");
    let scenes = owned_recovery_fixture::action_scenes(&store, &continuation);
    let mut choice = owned_recovery_fixture::policy_choice(&continuation);
    choice.id = "owned-policy-continuation".into();
    let decision = owned_recovery_fixture::engine(&store)
        .prepare_owned_choice(&store, continuation.clone(), choice, scenes, "owned-continuation")
        .unwrap();
    let committed = owned_recovery_fixture::engine(&store).adopt(&store, &decision).unwrap();
    let ScopeEnvelope::OwnedV2(second_owned) = &committed.scope else {
        panic!("expected cumulative OwnedV2 state");
    };
    assert_eq!(second_owned.layers.len(), 2);
    assert!(second_owned.rehearsals.is_empty(), "the magic-only reconstruction fixture has no rehearsal IDs");
    for (id, layer) in &first_owned.layers {
        assert_eq!(second_owned.layers.get(id), Some(layer), "second-layer adoption must preserve the first layer's stored metadata and behavior");
    }
    assert_eq!(
        &second_owned.initializations[..first_owned.initializations.len()],
        first_owned.initializations.as_slice(),
        "second-layer adoption must preserve the first layer's initialization credential",
    );
    for (id, composition) in &first_owned.compositions {
        assert_eq!(second_owned.compositions.get(id), Some(composition), "second-layer adoption must retain the first cumulative recipe");
    }
    assert_eq!(
        &second_owned.adoptions[..first_owned.adoptions.len()],
        first_owned.adoptions.as_slice(),
        "second-layer adoption must preserve the first adoption receipt",
    );
    assert_eq!(store.load().unwrap(), committed);

    // Initialization receipts are positional credentials for their adoption
    // epochs. Reordering them must not preserve authority merely because each
    // receipt still names a valid layer.
    let mut reordered_initializations = committed.clone();
    let ScopeEnvelope::OwnedV2(reordered) = &mut reordered_initializations.scope else {
        unreachable!("committed snapshot was checked as OwnedV2 above");
    };
    reordered.initializations.swap(0, 1);
    assert!(
        reordered_initializations.validate().is_err(),
        "cold reconstruction must reject initialization credentials in the wrong adoption order"
    );

    // Refuse a reused operation ID atomically, and prove first-layer and
    // cumulative-manifest tampering is rejected before continuation admission.
    let retry_before = store.load().unwrap();
    assert!(store
        .apply(
            retry_before.revision,
            "owned-continuation",
            &owned_recovery_fixture::invoke(
                "add",
                [("title".into(), owned_recovery_fixture::value("duplicate retry"))].into(),
            ),
            RuntimeLimits::default(),
        )
        .is_err());
    assert_eq!(store.load().unwrap(), retry_before);
    for tamper in ["first-layer-operation", "latest-previous"] {
        let mut forged = committed.clone();
        let ScopeEnvelope::OwnedV2(state) = &mut forged.scope else { panic!("expected OwnedV2") };
        match tamper {
            "first-layer-operation" => {
                let first_id = state.compositions.values()
                    .find(|manifest| manifest.layers.len() == 1)
                    .unwrap().layers[0].clone();
                state.layers.get_mut(&first_id).unwrap().operation.push_str("-forged");
            }
            "latest-previous" => {
                state.compositions.values_mut()
                    .find(|manifest| manifest.layers.len() == 2)
                    .unwrap().previous = None;
            }
            _ => unreachable!(),
        }
        let untouched = forged.clone();
        assert!(forged.validate().is_err(),
            "tampered {tamper} must fail complete cold validation before admission");
        assert_eq!(forged, untouched);
        assert_eq!(store.load().unwrap(), committed);
    }

    let encoded = product_backup::VerifiedBackup::capture(&store)
        .unwrap()
        .to_bytes()
        .unwrap();
    let backup = product_backup::VerifiedBackup::from_bytes(&encoded).unwrap();
    assert_eq!(backup.snapshot(), &committed);
    let recovery = tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
    let recent = product_locations::RecentTools::open(recovery.path()).unwrap();
    let created = backup
        .recover_tool(&recovery.path().join("recovered"), &recent, 1)
        .unwrap();
    assert!(created.registration.is_ok());
    drop(created);
    let recovered = product_backup::open_verified(&recovery.path().join("recovered"), None)
        .unwrap()
        .store;
    assert_eq!(recovered.load().unwrap(), committed);
    // Fail every allocation admitted by the real OwnedV2 ProductStore
    // reconstruction path. A refusal must leave the persisted pointer intact,
    // and a fresh attempt must still reconstruct the exact cumulative history.
    let current_path = recovery.path().join("recovered").join("CURRENT");
    let current_before = std::fs::read(&current_path).unwrap();
    let mut baseline = product_alloc::AllocationContext::new();
    assert_eq!(
        recovered.load_with_allocation_context(&mut baseline).unwrap(),
        committed,
    );
    let growths = baseline.growth_requests();
    assert!(growths > 0);
    for nth in 1..=growths {
        let mut failing = product_alloc::AllocationContext::fail_nth_growth(
            std::num::NonZeroUsize::new(nth).unwrap(),
            true,
        );
        assert!(matches!(
            recovered.load_with_allocation_context(&mut failing),
            Err(product_store::StoreError::PointerCodec(
                product_store::PointerCodecFailure::Allocation(failure)
            )) if failure.kind == product_alloc::AllocationFailureKind::Injected
        ), "allocation growth {nth}/{growths}");
        assert_eq!(std::fs::read(&current_path).unwrap(), current_before);
        assert_eq!(recovered.load().unwrap(), committed);
    }
    // A new handle cannot use the verified registry from open_verified.
    let cold = || ProductStore::open(recovery.path().join("recovered")).unwrap();
    let mut cold_context = product_alloc::AllocationContext::new();
    let (cold_loaded, receipt_growth) = observe_historical_receipt_growth_for_test(|| {
        cold().load_with_allocation_context(&mut cold_context)
    });
    assert_eq!(cold_loaded.unwrap(), committed);
    let receipt_growth = receipt_growth.expect("cold reconstruction grows historical project receipts");
    let pointer_json: serde_json::Value = serde_json::from_slice(&current_before).unwrap();
    let object_path = current_path.with_file_name(format!(
        "object-{}.json", pointer_json["object"].as_str().unwrap(),
    ));
    let object_before = std::fs::read(&object_path).unwrap();
    let visit = cold();
    let mut refusal = product_alloc::AllocationContext::fail_nth_growth(
        std::num::NonZeroUsize::new(receipt_growth).unwrap(), false,
    );
    let (result, observed) = observe_historical_receipt_growth_for_test(|| {
        visit.load_with_allocation_context(&mut refusal)
    });
    assert_eq!(observed, Some(receipt_growth), "refusal must reach the actual historical receipt Vec");
    assert_eq!(refusal.growth_requests(), receipt_growth);
    assert!(matches!(
        result,
        Err(product_store::StoreError::PointerCodec(
            product_store::PointerCodecFailure::Allocation(failure)
        )) if failure.kind == product_alloc::AllocationFailureKind::Injected
            && failure.site == product_alloc::AllocationSite::Vector
    ));
    assert_eq!(std::fs::read(&current_path).unwrap(), current_before);
    assert_eq!(std::fs::read(&object_path).unwrap(), object_before);
    assert_eq!(visit.load_with_allocation_context(&mut refusal).unwrap(), committed);
    assert_eq!(cold().load().unwrap(), committed);
    assert_eq!(std::fs::read(&current_path).unwrap(), current_before);
    assert_eq!(std::fs::read(&object_path).unwrap(), object_before);
    let cold_growths = cold_context.growth_requests();
    assert!(cold_growths > growths, "cold reconstruction must reserve producer epochs");
    for nth in growths + 1..=cold_growths {
        let mut failing = product_alloc::AllocationContext::fail_nth_growth(
            std::num::NonZeroUsize::new(nth).unwrap(), true,
        );
        let handle = cold();
        assert!(matches!(
            handle.load_with_allocation_context(&mut failing),
            Err(product_store::StoreError::PointerCodec(
                product_store::PointerCodecFailure::Allocation(failure)
            )) if failure.kind == product_alloc::AllocationFailureKind::Injected
                && failure.site == product_alloc::AllocationSite::Vector
        ));
        assert_eq!(std::fs::read(&current_path).unwrap(), current_before);
        assert_eq!(handle.load().unwrap(), committed);
    }
    // Independent fixed digest key owner cursor: do not perturb the legacy
    // Vector or nested JSON growth streams. Each fresh handle really rebuilds
    // this recovered two-layer registry.
    let mut owner_context = product_alloc::AllocationContext::new();
    let mut owner_baseline_history = product_alloc::AllocationContext::new();
    let (((baseline_owned, [composition_ordinal, layer_ordinal, _], baseline_refusal),
        [composition_vec_ordinal, composition_digest_ordinal], composition_refused),
        basis_ordinals, basis_refused) =
        observe_historical_basis_sources_for_test(|| observe_historical_composition_layers_for_test(|| observe_retained_key_growths_for_test(|| {
            cold().load_with_owner_allocation_contexts(
                &mut owner_baseline_history, &mut product_alloc::AllocationContext::new(),
                &mut owner_context,
            )
        })));
    assert_eq!(basis_refused, None);
    assert_eq!(composition_refused, None);
    assert_eq!(baseline_owned.unwrap(), committed);
    assert_eq!(baseline_refusal, None);
    let composition_ordinal = composition_ordinal.expect("real historical composition key growth");
    let layer_ordinal = layer_ordinal.expect("real historical layer key growth");
    assert!(composition_ordinal < layer_ordinal);
    assert_eq!(owner_baseline_history.growth_requests(), cold_growths);
    let owner_growths = owner_context.growth_requests();
    assert!(owner_growths > 0, "cold rebuild must copy registry digest keys");
    assert!(layer_ordinal <= owner_growths);

    // The independently injected variable-owner stream must reach the real
    // historical snapshot string, not a fixed Digest or an input JSON owner.
    let mut baseline_history = product_alloc::AllocationContext::new();
    let mut baseline_json = product_alloc::AllocationContext::new();
    let mut baseline_owner = product_alloc::AllocationContext::new();
    assert_eq!(cold().load_with_owner_allocation_contexts(
        &mut baseline_history, &mut baseline_json, &mut baseline_owner,
    ).unwrap(), committed);
    assert_eq!(baseline_history.growth_requests(), cold_growths);
    assert_eq!(baseline_owner.growth_requests(), owner_growths);

    let mut measured_history = product_alloc::AllocationContext::new();
    let mut measured_json = product_alloc::AllocationContext::new();
    let mut measured_owner = product_alloc::AllocationContext::new();
    let mut measured_heterogeneous = product_alloc::AllocationContext::new();
    assert_eq!(cold().load_with_heterogeneous_allocation_contexts(
        &mut measured_history, &mut measured_json, &mut measured_owner,
        &mut measured_heterogeneous,
    ).unwrap(), committed);
    assert_eq!(measured_history.growth_requests(), baseline_history.growth_requests());
    assert_eq!(measured_json.growth_requests(), baseline_json.growth_requests());
    assert_eq!(measured_owner.growth_requests(), baseline_owner.growth_requests());
    let heterogeneous_growths = measured_heterogeneous.growth_requests();
    assert!(heterogeneous_growths > 0, "cold reconstruction must copy historical magic");
    assert_eq!(measured_heterogeneous.first_failure(), None);
    assert!(!committed.magic.is_empty());
    assert_eq!(std::fs::read(&current_path).unwrap(), current_before);
    assert_eq!(std::fs::read(&object_path).unwrap(), object_before);

    let handle = cold();
    let mut heterogeneous = product_alloc::AllocationContext::fail_nth_growth(
        std::num::NonZeroUsize::new(1).unwrap(), false,
    );
    let failure = match handle.load_with_heterogeneous_allocation_contexts(
        &mut product_alloc::AllocationContext::new(),
        &mut product_alloc::AllocationContext::new(),
        &mut product_alloc::AllocationContext::new(), &mut heterogeneous,
    ) {
        Err(product_store::StoreError::PointerCodec(
            product_store::PointerCodecFailure::Allocation(failure)
        )) => failure,
        other => panic!("historical magic did not refuse: {other:?}"),
    };
    assert_eq!(failure.kind, product_alloc::AllocationFailureKind::Injected);
    assert_eq!(failure.site, product_alloc::AllocationSite::String);
    assert_eq!(failure.requested_bytes, Some(committed.magic.len()));
    assert_eq!(heterogeneous.growth_requests(), 1);
    assert_eq!(heterogeneous.first_failure(), Some(failure));
    assert_eq!(std::fs::read(&current_path).unwrap(), current_before);
    assert_eq!(std::fs::read(&object_path).unwrap(), object_before);
    assert_eq!(handle.load_with_heterogeneous_allocation_contexts(
        &mut product_alloc::AllocationContext::new(),
        &mut product_alloc::AllocationContext::new(),
        &mut product_alloc::AllocationContext::new(), &mut heterogeneous,
    ).unwrap(), committed);
    assert_eq!(heterogeneous.growth_requests(), 1 + heterogeneous_growths);
    assert_eq!(heterogeneous.first_failure(), Some(failure));
    assert_eq!(cold().load().unwrap(), committed);
    assert_eq!(std::fs::read(&current_path).unwrap(), current_before);
    assert_eq!(std::fs::read(&object_path).unwrap(), object_before);

    for nth in 1..=heterogeneous_growths {
        let handle = cold();
        let mut failing = product_alloc::AllocationContext::fail_nth_growth(
            std::num::NonZeroUsize::new(nth).unwrap(), true,
        );
        let failure = match handle.load_with_heterogeneous_allocation_contexts(
            &mut product_alloc::AllocationContext::new(),
            &mut product_alloc::AllocationContext::new(),
            &mut product_alloc::AllocationContext::new(), &mut failing,
        ) {
            Err(product_store::StoreError::PointerCodec(
                product_store::PointerCodecFailure::Allocation(failure)
            )) => failure,
            other => panic!("heterogeneous growth {nth}/{heterogeneous_growths} did not refuse: {other:?}"),
        };
        assert_eq!(failure.kind, product_alloc::AllocationFailureKind::Injected);
        assert_eq!(failure.site, product_alloc::AllocationSite::String);
        assert_eq!(failure.requested_bytes, Some(committed.magic.len()));
        assert_eq!(failing.growth_requests(), nth);
        assert_eq!(failing.first_failure(), Some(failure));
        assert_eq!(std::fs::read(&current_path).unwrap(), current_before);
        assert_eq!(std::fs::read(&object_path).unwrap(), object_before);
        assert_eq!(handle.load().unwrap(), committed);
        assert_eq!(std::fs::read(&current_path).unwrap(), current_before);
        assert_eq!(std::fs::read(&object_path).unwrap(), object_before);
    }
    eprintln!("HISTORICAL_MAGIC first_ordinal=1 heterogeneous_growths={heterogeneous_growths} bytes={} history_growths={cold_growths} json_growths={} owner_growths={owner_growths}",
        committed.magic.len(), measured_json.growth_requests());

    let composition_vec_ordinal = composition_vec_ordinal.expect("actual historical composition layers vector");
    let composition_digest_ordinal = composition_digest_ordinal.expect("actual historical composition layer digest");
    assert!(composition_vec_ordinal <= cold_growths);
    assert!(composition_ordinal < composition_digest_ordinal && composition_digest_ordinal < layer_ordinal);
    // The genuine second adoption freezes the first one-layer manifest.
    let retained_manifest = committed.owned_scope().unwrap().compositions.values()
        .find(|manifest| manifest.layers.len() == 1).expect("first genuine manifest");
    let mut vec_owner = product_alloc::AllocationContext::fail_nth_growth(
        std::num::NonZeroUsize::new(composition_vec_ordinal).unwrap(), false);
    let handle = cold();
    let (refused, observed, marker) = observe_historical_composition_layers_for_test(|| {
        handle.load_with_allocation_context(&mut vec_owner)
    });
    assert_eq!(observed[0], Some(composition_vec_ordinal));
    assert_eq!(marker, Some((0, composition_vec_ordinal)));
    let vec_failure = match refused {
        Err(product_store::StoreError::PointerCodec(product_store::PointerCodecFailure::Allocation(failure))) => failure,
        other => panic!("historical composition layers Vec did not refuse: {other:?}"),
    };
    assert_eq!(vec_failure.kind, product_alloc::AllocationFailureKind::Injected);
    assert_eq!(vec_failure.site, product_alloc::AllocationSite::Vector);
    assert_eq!(vec_failure.requested_bytes, Some(retained_manifest.layers.len() * std::mem::size_of::<Digest>()));
    assert_eq!(vec_owner.growth_requests(), composition_vec_ordinal);
    assert_eq!(vec_owner.first_failure(), Some(vec_failure));
    assert_eq!(std::fs::read(&current_path).unwrap(), current_before);
    assert_eq!(std::fs::read(&object_path).unwrap(), object_before);
    assert_eq!(handle.load_with_allocation_context(&mut vec_owner).unwrap(), committed);
    assert_eq!(vec_owner.growth_requests(), composition_vec_ordinal + cold_growths);
    assert_eq!(vec_owner.first_failure(), Some(vec_failure));
    assert_eq!(cold().load().unwrap(), committed);
    assert_eq!(std::fs::read(&current_path).unwrap(), current_before);
    assert_eq!(std::fs::read(&object_path).unwrap(), object_before);
    eprintln!("HISTORICAL_COMPOSITION_LAYERS vec_ordinal={composition_vec_ordinal} history_growths={cold_growths} digest_ordinal={composition_digest_ordinal} owner_growths={owner_growths}");
    let [composition_basis_vec, composition_basis_digest, layer_basis_vec, layer_basis_digest] =
        basis_ordinals.map(|ordinal| ordinal.expect("actual retained basis source allocation"));
    assert!(composition_basis_vec < composition_vec_ordinal && composition_vec_ordinal < layer_basis_vec);
    assert!(composition_ordinal < composition_basis_digest && composition_basis_digest < composition_digest_ordinal);
    assert!(layer_ordinal < layer_basis_digest && layer_basis_digest <= owner_growths);
    let retained_layer = &committed.owned_scope().unwrap().layers[&retained_manifest.layers[0]];
    assert_eq!(retained_layer.basis, retained_manifest.basis);
    for basis in [&retained_manifest.basis, &retained_layer.basis] {
        assert!(!basis.sources.is_empty() && basis.sources.len() <= MAX_ITEMS);
        assert!(basis.sources.len() <= committed.programs.len());
        let prefix: Vec<_> = committed.programs.iter().take(basis.sources.len())
            .map(|source| canonical_digest(IdentityDomain::Source, source).unwrap()).collect();
        assert_eq!(basis.sources, prefix);
        assert_eq!(basis.graph.identity().unwrap(), basis.frozen.decisions);
    }
    for (slot, ordinal, basis) in [
        (0, composition_basis_vec, &retained_manifest.basis),
        (2, layer_basis_vec, &retained_layer.basis),
    ] {
        let mut history = product_alloc::AllocationContext::fail_nth_growth(
            std::num::NonZeroUsize::new(ordinal).unwrap(), false);
        let handle = cold();
        let (refused, observed, marker) = observe_historical_basis_sources_for_test(|| {
            handle.load_with_allocation_context(&mut history)
        });
        assert_eq!(observed[slot], Some(ordinal));
        assert_eq!(marker, Some((slot, ordinal)));
        let failure = match refused {
            Err(product_store::StoreError::PointerCodec(product_store::PointerCodecFailure::Allocation(failure))) => failure,
            other => panic!("historical basis sources Vec {slot} did not refuse: {other:?}"),
        };
        assert_eq!(failure.kind, product_alloc::AllocationFailureKind::Injected);
        assert_eq!(failure.site, product_alloc::AllocationSite::Vector);
        assert_eq!(failure.requested_bytes, Some(basis.sources.len() * std::mem::size_of::<Digest>()));
        assert_eq!(history.growth_requests(), ordinal);
        assert_eq!(history.first_failure(), Some(failure));
        assert_eq!(std::fs::read(&current_path).unwrap(), current_before);
        assert_eq!(std::fs::read(&object_path).unwrap(), object_before);
        assert_eq!(handle.load_with_allocation_context(&mut history).unwrap(), committed);
        assert_eq!(history.growth_requests(), ordinal + cold_growths);
        assert_eq!(history.first_failure(), Some(failure));
        assert_eq!(cold().load().unwrap(), committed);
        assert_eq!(std::fs::read(&current_path).unwrap(), current_before);
        assert_eq!(std::fs::read(&object_path).unwrap(), object_before);
    }
    eprintln!("HISTORICAL_BASIS_SOURCES composition_vec={composition_basis_vec} composition_digest={composition_basis_digest} layer_vec={layer_basis_vec} layer_digest={layer_basis_digest} history_growths={cold_growths} owner_growths={owner_growths} actual_sources={}", retained_manifest.basis.sources.len());
    for nth in 1..=owner_growths {
        let mut owner = product_alloc::AllocationContext::fail_nth_growth(
            std::num::NonZeroUsize::new(nth).unwrap(), false,
        );
        let handle = cold();
        let (((load_result, observed, refused), composition_observed, composition_marker),
            basis_observed, basis_marker) =
            observe_historical_basis_sources_for_test(|| observe_historical_composition_layers_for_test(|| observe_retained_key_growths_for_test(|| {
                handle.load_with_owner_allocation_contexts(
                    &mut product_alloc::AllocationContext::new(),
                    &mut product_alloc::AllocationContext::new(), &mut owner,
                )
            })));
        for (slot, ordinal) in [(1, composition_basis_digest), (3, layer_basis_digest)] {
            if nth == ordinal {
                assert_eq!(basis_observed[slot], Some(nth));
                assert_eq!(basis_marker, Some((slot, nth)),
                    "injected refusal must originate at the historical basis source digest");
            }
        }
        if nth == composition_digest_ordinal {
            assert_eq!(composition_observed[1], Some(nth));
            assert_eq!(composition_marker, Some((1, nth)),
                "injected refusal must originate at the historical composition layer digest copy");
        }
        if nth == composition_ordinal {
            assert_eq!(&observed[..2], &[Some(composition_ordinal), None],
                "must reach actual first historical composition key");
            assert_eq!(refused, Some((0, nth)),
                "injected refusal must originate at the historical composition key copy");
        }
        if nth == layer_ordinal {
            assert_eq!(&observed[..2], &[Some(composition_ordinal), Some(layer_ordinal)],
                "must reach actual first historical layer key");
            assert_eq!(refused, Some((1, nth)),
                "injected refusal must originate at the historical layer key copy");
        }
        let failure = match load_result {
            Err(product_store::StoreError::PointerCodec(
                product_store::PointerCodecFailure::Allocation(failure)
            )) => failure,
            other => panic!("owner growth {nth}/{owner_growths} did not refuse: {other:?}"),
        };
        assert_eq!(failure.kind, product_alloc::AllocationFailureKind::Injected);
        assert_eq!(failure.site, product_alloc::AllocationSite::String);
        assert_eq!(failure.requested_bytes, Some(64));
        assert_eq!(owner.growth_requests(), nth);
        assert_eq!(owner.first_failure(), Some(failure));
        assert_eq!(std::fs::read(&current_path).unwrap(), current_before);
        assert_eq!(std::fs::read(&object_path).unwrap(), object_before);
        assert_eq!(handle.load_with_owner_allocation_contexts(
            &mut product_alloc::AllocationContext::new(),
            &mut product_alloc::AllocationContext::new(), &mut owner,
        ).unwrap(), committed);
        assert_eq!(owner.growth_requests(), nth + owner_growths);
        assert_eq!(owner.first_failure(), Some(failure));
        assert_eq!(cold().load().unwrap(), committed);
        assert_eq!(std::fs::read(&current_path).unwrap(), current_before);
        assert_eq!(std::fs::read(&object_path).unwrap(), object_before);
    }
    // Make each malformed relationship on a detached copy of the genuinely
    // persisted two-layer store, never by writing a forged object or pointer.
    let authentic = cold().load().unwrap();
    assert_eq!(authentic, committed);
    let receipts = &authentic.owned_scope().unwrap().adoptions;
    let [first, later] = receipts.as_slice() else { panic!("two real owned receipts") };
    assert!(first.initialization.is_some() && later.initialization.is_some());
    assert_ne!(first.initialization, later.initialization);
    assert_ne!(first.composition, later.composition);
    assert_ne!(first.plan, later.plan);
    assert!(first.revision < later.revision);
    for receipt in [first, later] {
        let manifest = &authentic.owned_scope().unwrap().compositions[&receipt.composition];
        let ordinary = authentic.adoptions.iter().find(|r| r.revision == receipt.revision).unwrap();
        assert_eq!(ordinary.plan.id, manifest.operation);
        assert_eq!(ordinary.plan.identity().unwrap(), receipt.plan);
        assert_eq!(ordinary.active, manifest.output);
    }
    let first_manifest = &authentic.owned_scope().unwrap().compositions[&first.composition];
    assert!(first_manifest.basis.frozen.revision < first.revision,
        "the cloned duplicate cannot enter the first receipt's frozen history prefix");

    let pointer_json: serde_json::Value = serde_json::from_slice(&current_before).unwrap();
    let current_object = current_path.with_file_name(format!(
        "object-{}.json", pointer_json["object"].as_str().unwrap(),
    ));
    let current_object_before = std::fs::read(&current_object).unwrap();
    for (name, expected) in [
        ("swap-both-valid-receipts", "owned initialization credentials are not in adoption order"),
        ("duplicate-real-revision", "unknown, reordered or duplicate owned adoption receipt"),
        ("other-valid-plan", "owned plan identity differs"),
    ] {
        let mut changed = authentic.clone();
        let ScopeEnvelope::OwnedV2(state) = &mut changed.scope else { unreachable!() };
        match name {
            "swap-both-valid-receipts" => state.adoptions.swap(0, 1),
            "duplicate-real-revision" => state.adoptions[1].revision = first.revision,
            "other-valid-plan" => state.adoptions[1].plan = first.plan.clone(),
            _ => unreachable!(),
        }
        // A real swapped credential is rejected at initialization order first.
        // The duplicate-revision control separately reaches the order check.
        let message = format!("Common factual admission: owned persisted proof: {expected}");
        let refusal = changed.validate().expect_err("altered history unexpectedly validated");
        assert!(matches!(&refusal,
            product_store::StoreError::Invalid(actual) if *actual == message),
            "wrong first refusal for {name}: {refusal:?}");
        assert_eq!(std::fs::read(&current_path).unwrap(), current_before);
        assert_eq!(std::fs::read(&current_object).unwrap(), current_object_before);
    }
    assert_eq!(cold().load().unwrap(), authentic);

    let original_member_key = owned_recovery_fixture::member_key(&committed);
    owned_recovery_fixture::add(&recovered, "post-recovery-add", "cold-reopen-job");
    let applied = recovered.load().unwrap();
    assert!(matches!(&applied.scope, ScopeEnvelope::OwnedV2(state) if state.layers.len() == 2));
    owned_recovery_fixture::assert_member(&applied, "cold-reopen-job", &original_member_key, true);
    assert_eq!(
        applied.data.events.last().unwrap().program,
        applied.program().unwrap().artifact.program_digest,
        "the restored cumulative executable must produce the new event"
    );
    assert_eq!(
        product_backup::open_verified(&recovery.path().join("recovered"), None)
            .unwrap()
            .store
            .load()
            .unwrap(),
        applied
    );
    // A second restore isolates the unprimed production path from everything
    // above. In particular, do not call load() before apply(): both the
    // verified opener and the fixture add() helper would prime the registry.
    let cold_path = recovery.path().join("unprimed");
    let created = backup.recover_tool(&cold_path, &recent, 2).unwrap();
    assert!(created.registration.is_ok());
    drop(created);
    let pointer = cold_path.join("CURRENT");
    let initial_pointer = std::fs::read(&pointer).unwrap();
    let input = |title: &str| owned_recovery_fixture::invoke(
        "add", [("title".into(), owned_recovery_fixture::value(title))].into(),
    );
    // Decode on separate fresh handles so the first real action below still
    // starts cold. The JSON cursor belongs to the decoder, not CURRENT/epochs.
    let mut sizes = product_alloc::AllocationContext::new();
    assert_eq!(ProductStore::open(&cold_path).unwrap().load_with_decode_contexts(
        &mut product_alloc::AllocationContext::new(), &mut sizes).unwrap(), committed);
    let nested = sizes.growth_requests();
    assert!(nested > 3, "real multi-layer JSON must grow nested fields and arrays");
    for n in [1, nested / 2, nested] {
        let reader = ProductStore::open(&cold_path).unwrap();
        let mut refused = product_alloc::AllocationContext::fail_nth_growth(
            std::num::NonZeroUsize::new(n).unwrap(), false);
        assert!(matches!(reader.load_with_decode_contexts(
            &mut product_alloc::AllocationContext::new(), &mut refused),
            Err(product_store::StoreError::PointerCodec(
                product_store::PointerCodecFailure::Allocation(f))) if
                f.kind == product_alloc::AllocationFailureKind::Injected));
        assert_eq!(refused.growth_requests(), n);
        assert_eq!(std::fs::read(&pointer).unwrap(), initial_pointer);
        assert_eq!(reader.load_with_decode_contexts(
            &mut product_alloc::AllocationContext::new(), &mut refused).unwrap(), committed);
    }
    let handle = ProductStore::open(&cold_path).unwrap();
    let first = handle.apply(committed.revision, "unprimed-first",
        &input("unprimed-first-job"), RuntimeLimits::default()).unwrap();
    drop(handle);
    assert_ne!(std::fs::read(&pointer).unwrap(), initial_pointer);
    assert_eq!(&first.data.events[..committed.data.events.len()], committed.data.events.as_slice());
    assert!(first.data.events.len() > committed.data.events.len());
    assert_eq!(first.data.events.last().unwrap().program,
        first.program().unwrap().artifact.program_digest);
    assert_eq!(first.scope, committed.scope);
    assert_eq!(first.adoptions, committed.adoptions);
    assert_eq!(first.artifacts, committed.artifacts);
    assert!(first.operations.contains_key("unprimed-first"));
    owned_recovery_fixture::assert_member(&first, "unprimed-first-job", &original_member_key, true);

    assert_eq!(ProductStore::open(&cold_path).unwrap().load().unwrap(), first);
    let first_pointer = std::fs::read(&pointer).unwrap();
    let handle = ProductStore::open(&cold_path).unwrap();
    assert!(handle.apply(first.revision, "unprimed-first", &input("duplicate"),
        RuntimeLimits::default()).is_err());
    assert_eq!(std::fs::read(&pointer).unwrap(), first_pointer);
    assert_eq!(ProductStore::open(&cold_path).unwrap().load().unwrap(), first);
    let second = handle.apply(first.revision, "unprimed-next",
        &input("unprimed-next-job"), RuntimeLimits::default()).unwrap();
    drop(handle);
    assert_ne!(std::fs::read(&pointer).unwrap(), first_pointer);
    assert_eq!(&second.data.events[..first.data.events.len()], first.data.events.as_slice());
    assert!(second.data.events.len() > first.data.events.len());
    assert_eq!(second.scope, first.scope);
    assert_eq!(second.adoptions, first.adoptions);
    owned_recovery_fixture::assert_member(&second, "unprimed-next-job", &original_member_key, true);
    assert_eq!(ProductStore::open(&cold_path).unwrap().load().unwrap(), second);

    // Lose the caller's acknowledgement only after publishing the actual
    // third write. The writer and both retry handles start unprimed.
    const LOST: &str = "unprimed-ack-lost";
    const TITLE: &str = "unprimed-ack-lost-job";
    let lost_input = input(TITLE);
    let second_pointer = std::fs::read(&pointer).unwrap();
    let interrupted = ProductStore::open(&cold_path).unwrap().apply_with_fault(
        second.revision, LOST, &lost_input, RuntimeLimits::default(),
        product_store::FaultPoint::AfterPointer,
    );
    assert!(matches!(interrupted,
        Err(product_store::StoreError::Interrupted(product_store::FaultPoint::AfterPointer))),
        "the original write must reach its post-publication fault point");

    let published = ProductStore::open(&cold_path).unwrap().load().unwrap();
    let published_pointer = std::fs::read(&pointer).unwrap();
    assert_ne!(published_pointer, second_pointer);
    let pointer_json: serde_json::Value = serde_json::from_slice(&published_pointer).unwrap();
    let object = cold_path.join(format!("object-{}.json", pointer_json["object"].as_str().unwrap()));
    let published_object = std::fs::read(&object).unwrap();
    assert_eq!(published.revision, second.revision + 1);
    assert_eq!(published.scope, second.scope);
    assert_eq!(published.adoptions, second.adoptions);
    assert_eq!(published.artifacts, second.artifacts);
    assert_eq!(published.active_revision, second.active_revision);
    assert_eq!(published.data.events.len(), second.data.events.len() + 1);
    assert!(published.data.events.starts_with(&second.data.events));
    let event = published.data.events.last().unwrap();
    assert_eq!(event.operation_id, LOST);
    assert_eq!(event.program, second.program().unwrap().artifact.program_digest);
    assert_eq!(published.operations.len(), second.operations.len() + 1);
    assert!(second.operations.iter().all(|(id, receipt)|
        published.operations.get(id) == Some(receipt)));
    let receipt = &published.operations[LOST];
    assert_eq!(receipt.operation, LOST);
    assert_eq!(receipt.revision, published.revision);
    assert_eq!(receipt.request, canonical_digest(IdentityDomain::Input, &lost_input).unwrap());
    assert_eq!(published.data.records.len(), second.data.records.len() + 1);
    let title = owned_recovery_fixture::value(TITLE);
    assert_eq!(published.data.records.iter().filter(|record|
        record.entity == "job" && record.values.get("title") == Some(&title)).count(), 1);
    owned_recovery_fixture::assert_member(&published, TITLE, &original_member_key, true);

    // Retry with the original, now stale revision. It must find the matching
    // durable receipt before considering staleness, without another write.
    let retried = ProductStore::open(&cold_path).unwrap().apply(
        second.revision, LOST, &lost_input, RuntimeLimits::default(),
    ).unwrap();
    assert_eq!(retried, published);
    assert_eq!(std::fs::read(&pointer).unwrap(), published_pointer);
    assert_eq!(std::fs::read(&object).unwrap(), published_object);
    let conflicts = ProductStore::open(&cold_path).unwrap().apply(
        second.revision, LOST, &input("different-retry-input"), RuntimeLimits::default(),
    );
    assert!(matches!(conflicts, Err(product_store::StoreError::Conflict(reason))
        if reason == "operation ID was used for a different input"));
    assert_eq!(std::fs::read(&pointer).unwrap(), published_pointer);
    assert_eq!(std::fs::read(&object).unwrap(), published_object);
    assert_eq!(ProductStore::open(&cold_path).unwrap().load().unwrap(), published);
    assert_eq!(store.load().unwrap(), committed);
}

#[path = "fixtures/owned_legacy_b5283c4/cold_read.rs"]
mod legacy_b5283c4;

include!("fixtures/owned_legacy_b5283c4/inherited_epoch.rs");
