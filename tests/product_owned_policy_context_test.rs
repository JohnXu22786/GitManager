//! Fresh synthetic acceptance. No native GUI/operator evidence is claimed.
#[path = "fixtures/common_fact/mod.rs"] mod common;
#[path = "fixtures/owned_recovery/mod.rs"] mod fixture;
#[path = "fixtures/common_fact/writer_allocations.rs"]
mod writer_allocations;
#[path = "../src/product_alloc.rs"] mod product_alloc;
#[path = "../src/product_json.rs"] mod product_json;
#[path = "../src/product_app.rs"] mod product_app;
#[path = "../src/product_backup.rs"] mod product_backup;
#[path = "../src/product_contract.rs"] mod product_contract;
#[path = "../src/product_decisions/mod.rs"] mod product_decisions;
#[path = "../src/product_locations.rs"] mod product_locations;
#[path = "../src/product_protocol.rs"] mod product_protocol;
#[path = "../src/product_runtime/mod.rs"] mod product_runtime;
#[path = "../src/product_store/mod.rs"] mod product_store;
use fixture::*;
use product_contract::*;
use product_decisions::*;
use product_store::{scope::*, ProductStore};

#[test]
fn policy_context_fixed_debits_keep_real_execution_borrows() {
    let (_dir, store, a, b) = setup();
    adopt(&store, &a, &b);
    store.assert_owned_policy_context_exact_costs_for_test();
}
#[test]
fn policy_context_constructors_refuse_before_callback_at_real_fuel_boundary() {
    let (_dir, store, a, b) = setup();
    adopt(&store, &a, &b);
    store.assert_owned_policy_context_constructor_fuel_for_test();
}
#[test]
fn policy_context_methods_preserve_both_tokens_and_real_fuel_refusal() {
    let (_dir, store, a, b) = setup();
    adopt(&store, &a, &b);
    store.assert_owned_policy_context_actual_refusals_for_test();
}

#[test]
fn policy_context_locked_adoption_keeps_fresh_registry_and_exact_dispatch() {
    let (_dir, store, a, b) = setup();
    adopt(&store, &a, &b);
    store.assert_owned_adoption_policy_context_exact_dispatch_for_test();
}
#[test]
fn policy_context_locked_adoption_preserves_actual_fuel_and_both_tokens() {
    let (_dir, store, a, b) = setup();
    adopt(&store, &a, &b);
    store.assert_owned_adoption_policy_context_actual_refusals_for_test();
}

// Bounded genuine policy fixture: three roots, seven independently accepted scenes.
fn archive_policy_small_basis() -> (tempfile::TempDir, ProductStore, CapturedProgram, CapturedProgram) {
    archive_policy_small_basis_with_pair(pair())
}
fn archive_policy_small_basis_with_pair((a,b):(CapturedProgram,CapturedProgram))->(tempfile::TempDir,ProductStore,CapturedProgram,CapturedProgram){
    let dir = tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
    let store = ProductStore::create(dir.path().join("store"), &a, 20000).unwrap();
    for title in ["live", "reserve", "finished"] {
        add(&store, &format!("add-{title}"), title);
    }
    job_action(&store, "finish-before-policy", "complete", "finished");
    for title in ["live", "reserve"] {
        let owner = row(&store.load().unwrap().data, title);
        apply(&store, &format!("register-{title}"), invoke("register", [
            ("owner".into(), reference(&owner)), ("name".into(), value("shared-material")),
        ].into()));
    }
    apply(&store, "material-arrived", material_input(&store, "arrive", "before policy"));
    let current = store.load().unwrap();
    assert_eq!(current.data.records.iter().filter(|r| r.entity == "job").count(), 3);
    assert!(current.decisions.decisions.is_empty());
    (dir, store, a, b)
}
fn archive_policy_seven_specs(store: &ProductStore, prefix: &str) -> Vec<ScenarioSpec> {
    let current = store.load().unwrap();
    let live = row(&current.data, "live");
    let reserve = row(&current.data, "reserve");
    let link = current.data.records.iter().find(|r| r.entity == "requirement").unwrap();
    let material = reference(&material(&current.data));
    let withdrawal = invoke("withdraw", [
        ("material".into(), material.clone()), ("note".into(), value("scene")),
    ].into());
    vec![
        ("add", vec![invoke("add", [("title".into(), value("scene-new"))].into())]),
        ("complete", vec![invoke("complete", [("job".into(), reference(&reserve))].into())]),
        ("register", vec![invoke("register", [("owner".into(), reference(&live)), ("name".into(), value("scene-material"))].into())]),
        ("remove", vec![invoke("remove", [("link".into(), DataValue::Reference { entity: "requirement".into(), record: link.id.clone() })].into())]),
        ("withdraw", vec![invoke("begin", [("job".into(), reference(&live))].into()), withdrawal.clone()]),
        ("begin", vec![invoke("begin", [("job".into(), reference(&live))].into())]),
        ("arrive", vec![invoke("begin", [("job".into(), reference(&live))].into()), withdrawal, invoke("arrive", [("material".into(), material), ("note".into(), value("scene"))].into())]),
    ].into_iter().map(|(id, inputs)| scenario(store, &format!("{prefix}-{id}"), inputs)).collect()
}
fn archive_policy_adopt_small(store: &ProductStore, a: &CapturedProgram, b: &CapturedProgram, hidden_common: bool) -> product_store::ProjectSnapshot {
    let before = store.load().unwrap();
    let prepared = prepare(store, a, b);
    assert_nonvacuity(store, &prepared);
    let mut choice = policy_choice(&prepared);
    if hidden_common {
        choice.obligations[0].predicate = PropertyPredicate::Or { values: vec![
            choice.obligations[0].predicate.clone(),
            PropertyPredicate::Less {
                left: PropertyTerm::Observed { point: "result".into(), observable: "ready_count".into(), value_type: Type::Integer },
                right: PropertyTerm::Literal { value_type: Type::Integer, value: DataValue::Integer { value: MAX_COLLECTION as i64 + 1 } },
            },
        ] };
    }
    let scenes: Vec<_> = archive_policy_seven_specs(store, "initial").iter().map(|spec| {
        let scene = engine(store).accept_owned_scene(store, &prepared, spec, Disclosure::Synthetic).unwrap();
        assert!(observed_count(&scene) < 2);
        scene
    }).collect();
    let change = engine(store).prepare_owned_choice(store, prepared.clone(), choice, scenes, prepared.operation_id()).unwrap();
    let adopted = engine(store).adopt(store, &change).unwrap();
    assert_eq!(adopted.data.events, before.data.events);
    assert_eq!(adopted.owned_scope().unwrap().adoptions[0].decisions, vec!["owned-policy"]);
    assert_eq!(engine(store).check_current(&adopted).unwrap().disposition, CheckDisposition::Ready);
    adopted
}

#[test]
fn archive_policy_locked_origin_and_selector() {
    let (_dir, store, a, b) = archive_policy_small_basis();
    archive_policy_adopt_small(&store, &a, &b, false);
    let pointer = std::fs::read(_dir.path().join("store/CURRENT")).unwrap();
    engine(&store).assert_locked_archive_policy_for_test(&store, "origin");
    assert_eq!(std::fs::read(_dir.path().join("store/CURRENT")).unwrap(), pointer);
}
#[test]
fn archive_policy_locked_payments_and_current() {
    let (_dir, store, a, b) = archive_policy_small_basis();
    archive_policy_adopt_small(&store, &a, &b, false);
    let pointer = std::fs::read(_dir.path().join("store/CURRENT")).unwrap();
    engine(&store).assert_locked_archive_policy_for_test(&store, "payments");
    assert_eq!(std::fs::read(_dir.path().join("store/CURRENT")).unwrap(), pointer);
}
#[test]
fn archive_policy_bundle_parity_and_error_order() {
    let (_dir, store, a, b) = archive_policy_small_basis();
    archive_policy_adopt_small(&store, &a, &b, false);
    let pointer = std::fs::read(_dir.path().join("store/CURRENT")).unwrap();
    engine(&store).assert_locked_archive_policy_for_test(&store, "bundle");
    assert_eq!(std::fs::read(_dir.path().join("store/CURRENT")).unwrap(), pointer);
}
#[test]
fn archive_policy_sources_and_history() {
    let (_dir, store, a, b) = archive_policy_small_basis();
    let initial = archive_policy_adopt_small(&store, &a, &b, false);
    let layer = initial.owned_scope().unwrap().layers.keys().next().unwrap();
    let (a, b) = evolved(&a, &b, "archive-second-source");
    let (prepared, report) = engine(&store).prepare_owned_evolution(&store, &a, &b, &sources(&a, &b), layer,
        "archive-evolution", ProofBudget::default(), cancel()).unwrap();
    assert_eq!(report.disposition, CheckDisposition::Ready);
    let change = engine(&store).prepare_owned_implementation_evolution(&store, prepared, "archive-evolution").unwrap();
    let evolved = engine(&store).adopt(&store, &change).unwrap();
    assert_eq!(evolved.decisions, initial.decisions);
    job_action(&store, "archive-live-begin", "begin", "live");
    assert_ne!(store.load().unwrap().data, evolved.data);
    let pointer = std::fs::read(_dir.path().join("store/CURRENT")).unwrap();
    engine(&store).assert_locked_archive_policy_for_test(&store, "history");
    assert_eq!(std::fs::read(_dir.path().join("store/CURRENT")).unwrap(), pointer);
}

#[test]
fn policy_frame_receipt_real_origin_and_parity() {
    let (dir, store, a, b) = archive_policy_small_basis();
    archive_policy_adopt_small(&store, &a, &b, false);
    let current = store.load().unwrap();
    let pointer = std::fs::read(dir.path().join("store/CURRENT")).unwrap();
    engine(&store).assert_policy_frame_locked_for_test(&store);
    assert_eq!(store.load().unwrap(), current);
    assert_eq!(std::fs::read(dir.path().join("store/CURRENT")).unwrap(), pointer);
}

#[test]
fn policy_frame_dominance_completed_default_donor() {
    let (dir, store, a, b) = archive_policy_small_basis();
    let initial = archive_policy_adopt_small(&store, &a, &b, false);
    job_action(&store, "frame-complete-original", "complete", "reserve");
    let completed_original = store.load().unwrap();
    assert_ne!(completed_original.data, initial.data);
    let layer = initial.owned_scope().unwrap().layers.keys().next().unwrap();
    let (a, b) = evolved(&a, &b, "frame-second-producer");
    let (prepared, report) = engine(&store).prepare_owned_evolution(&store, &a, &b, &sources(&a, &b), layer,
        "frame-evolution", ProofBudget::default(), cancel()).unwrap();
    assert_eq!(report.disposition, CheckDisposition::Ready);
    let change = engine(&store).prepare_owned_implementation_evolution(&store, prepared, "frame-evolution").unwrap();
    let evolved = engine(&store).adopt(&store, &change).unwrap();
    assert_eq!(evolved.data, completed_original.data);
    job_action(&store, "frame-complete-evolved", "complete", "live");
    let current = store.load().unwrap();
    assert_ne!(current.data, evolved.data);
    assert_eq!(current.decisions, initial.decisions);
    let pointer = std::fs::read(dir.path().join("store/CURRENT")).unwrap();
    engine(&store).assert_policy_frame_locked_for_test(&store);
    assert_eq!(store.load().unwrap(), current);
    assert_eq!(std::fs::read(dir.path().join("store/CURRENT")).unwrap(), pointer);
}

#[test]
fn policy_frame_receipt_actual_early_packet_boundaries() {
    let (dir, store, a, b) = archive_policy_small_basis();
    archive_policy_adopt_small(&store, &a, &b, false);
    let current = store.load().unwrap();
    let pointer = std::fs::read(dir.path().join("store/CURRENT")).unwrap();
    engine(&store).assert_policy_frame_control_for_test(&store, "early-payments");
    assert_eq!(store.load().unwrap(), current);
    assert_eq!(std::fs::read(dir.path().join("store/CURRENT")).unwrap(), pointer);
}
#[test]
fn policy_frame_receipt_repeated_decision_calls_and_early_errors() {
    let (dir, store, a, b) = archive_policy_small_basis();
    archive_policy_adopt_small(&store, &a, &b, false);
    let current = store.load().unwrap();
    let pointer = std::fs::read(dir.path().join("store/CURRENT")).unwrap();
    engine(&store).assert_policy_frame_control_for_test(&store, "decision-calls");
    assert_eq!(store.load().unwrap(), current);
    assert_eq!(std::fs::read(dir.path().join("store/CURRENT")).unwrap(), pointer);
}

#[test]
fn policy_frame_dominance_completed_clipped_donor_is_reusable() {
    let (dir, store, a, b) = archive_policy_small_basis();
    let initial = archive_policy_adopt_small(&store, &a, &b, false);
    job_action(&store, "frame-complete-original", "complete", "reserve");
    let completed_original = store.load().unwrap();
    assert_ne!(completed_original.data, initial.data);
    let layer = initial.owned_scope().unwrap().layers.keys().next().unwrap();
    let (a, b) = evolved(&a, &b, "frame-second-producer");
    let (prepared, report) = engine(&store).prepare_owned_evolution(&store, &a, &b, &sources(&a, &b), layer,
        "frame-evolution", ProofBudget::default(), cancel()).unwrap();
    assert_eq!(report.disposition, CheckDisposition::Ready);
    let change = engine(&store).prepare_owned_implementation_evolution(&store, prepared, "frame-evolution").unwrap();
    let evolved = engine(&store).adopt(&store, &change).unwrap();
    assert_eq!(evolved.data, completed_original.data);
    job_action(&store, "frame-complete-evolved", "complete", "live");
    let current = store.load().unwrap();
    assert_ne!(current.data, evolved.data);
    assert_eq!(current.decisions, initial.decisions);
    let pointer = std::fs::read(dir.path().join("store/CURRENT")).unwrap();
    engine(&store).assert_policy_frame_control_for_test(&store, "clipped-profile");
    assert_eq!(store.load().unwrap(), current);
    assert_eq!(std::fs::read(dir.path().join("store/CURRENT")).unwrap(), pointer);
}

#[test]
fn policy_frame_receipt_empty_and_surface_refusals() {
    let (dir, store, a, b) = archive_policy_small_basis();
    archive_policy_adopt_small(&store, &a, &b, false);
    let current = store.load().unwrap();
    let pointer = std::fs::read(dir.path().join("store/CURRENT")).unwrap();
    engine(&store).assert_policy_frame_control_for_test(&store, "empty-refusals");
    assert_eq!(store.load().unwrap(), current);
    assert_eq!(std::fs::read(dir.path().join("store/CURRENT")).unwrap(), pointer);
}

#[test]
fn policy_frame_receipt_actual_donor_cancellation() {
    let (dir, store, a, b) = archive_policy_small_basis();
    archive_policy_adopt_small(&store, &a, &b, false);
    let current = store.load().unwrap();
    let pointer = std::fs::read(dir.path().join("store/CURRENT")).unwrap();
    engine(&store).assert_policy_frame_control_for_test(&store, "donor-cancellation");
    assert_eq!(store.load().unwrap(), current);
    assert_eq!(std::fs::read(dir.path().join("store/CURRENT")).unwrap(), pointer);
}

#[test]
fn policy_frame_seed_actual_packet_boundaries() {
    let (dir, store, a, b) = archive_policy_small_basis();
    archive_policy_adopt_small(&store, &a, &b, false);
    let current = store.load().unwrap();
    let pointer = std::fs::read(dir.path().join("store/CURRENT")).unwrap();
    engine(&store).assert_policy_frame_control_for_test(&store, "seed-payments");
    assert_eq!(store.load().unwrap(), current);
    assert_eq!(std::fs::read(dir.path().join("store/CURRENT")).unwrap(), pointer);
}

// Final-predicate controls reuse exactly the admitted initial/evolved actions.
#[test]
fn policy_frame_final_predicate_initial() {
    let (dir, store, a, b) = archive_policy_small_basis();
    archive_policy_adopt_small(&store, &a, &b, false);
    let current = store.load().unwrap();
    let pointer = std::fs::read(dir.path().join("store/CURRENT")).unwrap();
    engine(&store).assert_policy_frame_control_for_test(&store, "final-predicate");
    assert_eq!(store.load().unwrap(), current);
    assert_eq!(std::fs::read(dir.path().join("store/CURRENT")).unwrap(), pointer);
}

#[test]
fn policy_frame_final_predicate_evolved() {
    let (dir, store, a, b) = archive_policy_small_basis();
    let initial = archive_policy_adopt_small(&store, &a, &b, false);
    job_action(&store, "frame-complete-original", "complete", "reserve");
    let completed_original = store.load().unwrap();
    assert_ne!(completed_original.data, initial.data);
    let layer = initial.owned_scope().unwrap().layers.keys().next().unwrap();
    let (a, b) = evolved(&a, &b, "frame-second-producer");
    let (prepared, report) = engine(&store).prepare_owned_evolution(&store, &a, &b, &sources(&a, &b), layer,
        "frame-evolution", ProofBudget::default(), cancel()).unwrap();
    assert_eq!(report.disposition, CheckDisposition::Ready);
    let change = engine(&store).prepare_owned_implementation_evolution(&store, prepared, "frame-evolution").unwrap();
    let evolved = engine(&store).adopt(&store, &change).unwrap();
    assert_eq!(evolved.data, completed_original.data);
    job_action(&store, "frame-complete-evolved", "complete", "live");
    let current = store.load().unwrap();
    assert_ne!(current.data, evolved.data);
    assert_eq!(current.decisions, initial.decisions);
    let pointer = std::fs::read(dir.path().join("store/CURRENT")).unwrap();
    engine(&store).assert_policy_frame_control_for_test(&store, "final-predicate");
    assert_eq!(store.load().unwrap(), current);
    assert_eq!(std::fs::read(dir.path().join("store/CURRENT")).unwrap(), pointer);
}


// The admitted evolved helper with only its two completion actions omitted.
#[test]
fn policy_frame_chronology_consecutive_zero_event_epochs() {
    let (dir, store, a, b) = archive_policy_small_basis();
    let initial = archive_policy_adopt_small(&store, &a, &b, false);
    let layer = initial.owned_scope().unwrap().layers.keys().next().unwrap();
    let (a, b) = evolved(&a, &b, "frame-second-producer");
    let (prepared, report) = engine(&store).prepare_owned_evolution(&store, &a, &b, &sources(&a, &b), layer,
        "frame-evolution", ProofBudget::default(), cancel()).unwrap();
    assert_eq!(report.disposition, CheckDisposition::Ready);
    let change = engine(&store).prepare_owned_implementation_evolution(&store, prepared, "frame-evolution").unwrap();
    let current = engine(&store).adopt(&store, &change).unwrap();
    assert_eq!(current.data, initial.data);
    assert_eq!(current.decisions, initial.decisions);
    let pointer = std::fs::read(dir.path().join("store/CURRENT")).unwrap();
    engine(&store).assert_policy_frame_control_for_test(&store, "chronology-zero");
    assert_eq!(store.load().unwrap(), current);
    assert_eq!(std::fs::read(dir.path().join("store/CURRENT")).unwrap(), pointer);
}

// Bounded ordinary-reconstruction controls. Existing policy helpers above are unchanged.
// Safe fixture assertions use the actual retained auxiliary schema identities.
fn assert_ordinary_prefix_material_state(
    current: &product_store::ProjectSnapshot, original: &product_store::ProjectSnapshot,
    received: bool, unfinished_status: &str,
) {
    let identities = |snapshot: &product_store::ProjectSnapshot, entity: &str| {
        snapshot.data.records.iter().filter(|r| r.entity == entity)
            .map(|r| (r.entity.clone(), r.id.clone())).collect::<Vec<_>>()
    };
    for (entity, count) in [("job", 3), ("material", 1), ("requirement", 2)] {
        assert_eq!(identities(current, entity), identities(original, entity));
        assert_eq!(identities(current, entity).len(), count);
    }
    for title in ["live", "reserve", "finished"] {
        let id = row(&current.data, title);
        let record = current.data.records.iter().find(|r| r.entity == id.entity && r.id == id.record).unwrap();
        assert!(!record.archived);
        assert_eq!(record.values["status"], value(if title == "finished" { "done" } else { unfinished_status }));
        if title == "finished" {
            assert_eq!(Some(record), original.data.records.iter().find(|r| r.entity == id.entity && r.id == id.record));
        } else {
            assert!(!flag(current, title));
        }
    }
    let material_ref = material(&current.data);
    let material_row = current.data.records.iter().find(|r| r.entity == material_ref.entity && r.id == material_ref.record).unwrap();
    assert!(!material_row.archived);
    assert_eq!(material_row.values["received"], DataValue::Boolean { value: received });
    for title in ["live", "reserve"] {
        let owner = reference(&row(&current.data, title));
        let links: Vec<_> = current.data.records.iter().filter(|r| r.entity == "requirement" && r.values["job"] == owner).collect();
        assert_eq!(links.len(), 1);
        assert!(!links[0].archived);
        assert_eq!(links[0].values["material"], reference(&material_ref));
        assert_eq!(links[0].values["required"], DataValue::Boolean { value: true });
        assert_eq!(Some(links[0]), original.data.records.iter().find(|r| r.entity == "requirement" && r.id == links[0].id));
    }
    let state = current.owned_scope().unwrap();
    assert_eq!(state.initializations.len(), 1);
    let auxiliary = &state.initializations[0].auxiliary;
    assert!(!auxiliary.is_empty());
    for entity in auxiliary {
        assert!(current.data.schema.iter().any(|e| e.id == entity.id));
        assert!(!current.data.records.iter().any(|r| r.entity == entity.id),
            "no auxiliary capture was created without an active root");
    }
}
fn ordinary_prefix_material_cycle(
    store: &ProductStore, initial: &product_store::ProjectSnapshot,
    operations: [(&str, &str); 2],
) {
    let before = store.load().unwrap();
    assert_ordinary_prefix_material_state(&before, initial, true, "ready");
    assert_eq!(before.decisions, initial.decisions);
    let state = before.owned_scope().unwrap();
    assert_eq!(state.compositions.values().find(|m| m.output == before.active_revision).unwrap().active.len(), 1);
    let ids: Vec<_> = before.data.records.iter().map(|r| (r.entity.clone(), r.id.clone())).collect();
    for (index, ((operation, note), action)) in operations.into_iter().zip(["withdraw", "arrive"]).enumerate() {
        assert!(!before.operations.contains_key(operation));
        apply(store, operation, material_input(store, action, note));
        let current = store.load().unwrap();
        assert_ordinary_prefix_material_state(&current, initial, index == 1,
            if index == 0 { "waiting" } else { "ready" });
        assert_eq!(current.active_revision, before.active_revision);
        assert_eq!(current.decisions, before.decisions);
        assert_eq!(current.data.schema, before.data.schema);
        assert_eq!(current.clock_day, before.clock_day);
        assert!(current.data.events.starts_with(&before.data.events));
        assert_eq!(current.data.events.len(), before.data.events.len() + index + 1);
        let event = current.data.events.last().unwrap();
        assert_eq!(event.operation_id, operation);
        assert_eq!(event.action, action);
        assert_eq!(event.program, before.program().unwrap().artifact.program_digest);
        assert_eq!(event.day, before.clock_day);
        let current_ids: Vec<_> = current.data.records.iter().map(|r| (r.entity.clone(), r.id.clone())).collect();
        assert!(current_ids.starts_with(&ids));
        assert_eq!(current_ids.len(), ids.len() + index + 1);
        let new_rows = &current.data.records[ids.len()..];
        assert!(new_rows.iter().all(|r| r.entity == "event" && !r.archived));
        let added = new_rows.last().unwrap();
        assert_eq!(added.values["material"], reference(&material(&before.data)));
        assert_eq!(added.values["note"], value(note));
        assert_eq!(current.revision, before.revision + (index as u64) + 1);
    }
}

#[derive(Clone, Copy)]
enum OrdinaryPrefixHistory {
    One, TwoZero, ThreeZero, MiddleZero, MiddleEvents,
}
struct OrdinaryPrefixFixture {
    dir: tempfile::TempDir,
    store: ProductStore,
    initial: product_store::ProjectSnapshot,
    historical: Vec<product_store::ProjectSnapshot>,
    current: product_store::ProjectSnapshot,
    pointer: Vec<u8>,
}
fn ordinary_prefix_history_fixture(mode: OrdinaryPrefixHistory) -> OrdinaryPrefixFixture {
    ordinary_prefix_history_fixture_with_writer_controls(mode, writer_allocations::WriterControls::None)
}

fn ordinary_prefix_history_fixture_with_writer_controls(
    mode: OrdinaryPrefixHistory, writer_controls: writer_allocations::WriterControls,
) -> OrdinaryPrefixFixture {
    let (dir, store, a, b) = archive_policy_small_basis();
    let initial = archive_policy_adopt_small(&store, &a, &b, false);
    let layer = initial.owned_scope().unwrap().layers.keys().next().unwrap().clone();
    let mut historical = Vec::new();
    if matches!(mode, OrdinaryPrefixHistory::MiddleZero) {
        ordinary_prefix_material_cycle(&store, &initial, [
            ("prefix-first-withdraw", "ordinary-prefix-first-withdraw"),
            ("prefix-first-arrive", "ordinary-prefix-first-arrive"),
        ]);
    }
    if !matches!(mode, OrdinaryPrefixHistory::One) {
        let before_evolution = store.load().unwrap();
        historical.push(before_evolution.clone());
        let (next_a, next_b) = evolved(&a, &b, "ordinary-prefix-evolution");
        let (prepared, report) = engine(&store).prepare_owned_evolution(&store, &next_a, &next_b,
            &sources(&next_a, &next_b), &layer, "prefix-evolution", ProofBudget::default(), cancel()).unwrap();
        assert_eq!(report.disposition, CheckDisposition::Ready);
        let change = engine(&store).prepare_owned_implementation_evolution(&store, prepared,
            "prefix-evolution").unwrap();
        let evolved = match writer_controls {
            writer_allocations::WriterControls::Legacy =>
                writer_allocations::adopt_with_writer_allocation_controls(
                    &engine(&store), &store, &change, &dir.path().join("store"), 1, "evolution"),
            writer_allocations::WriterControls::Structural =>
                writer_allocations::adopt_with_writer_adoption_controls(
                    &engine(&store), &store, &change, &dir.path().join("store"), "evolution"),
            writer_allocations::WriterControls::None => engine(&store).adopt(&store, &change).unwrap(),
        };
        assert_eq!(evolved.data, before_evolution.data);
        assert_eq!(evolved.decisions, initial.decisions);
    }
    if matches!(mode, OrdinaryPrefixHistory::MiddleEvents) {
        ordinary_prefix_material_cycle(&store, &initial, [
            ("prefix-middle-withdraw", "ordinary-prefix-middle-withdraw"),
            ("prefix-middle-arrive", "ordinary-prefix-middle-arrive"),
        ]);
    }
    if matches!(mode, OrdinaryPrefixHistory::ThreeZero | OrdinaryPrefixHistory::MiddleZero | OrdinaryPrefixHistory::MiddleEvents) {
        let before_withdrawal = store.load().unwrap();
        historical.push(before_withdrawal.clone());
        let (prepared, summary, report) = engine(&store).preview_owned_withdrawal(&store, &layer,
            "prefix-withdrawal", ProofBudget::default(), cancel()).unwrap();
        assert_eq!(report.disposition, CheckDisposition::Ready);
        assert_eq!(summary.retire_decisions, vec!["owned-policy"]);
        assert_eq!(prepared.seed(), &before_withdrawal.data);
        assert_eq!(store.load().unwrap(), before_withdrawal);
        let change = engine(&store).prepare_owned_withdrawal(&store, prepared,
            &["owned-policy".into()], "prefix-withdrawal").unwrap();
        assert_eq!(store.load().unwrap(), before_withdrawal);
        let withdrawn = match writer_controls {
            writer_allocations::WriterControls::Legacy =>
                writer_allocations::adopt_with_writer_allocation_controls(
                    &engine(&store), &store, &change, &dir.path().join("store"), 2, "withdrawal"),
            writer_allocations::WriterControls::Structural =>
                writer_allocations::adopt_with_writer_adoption_controls(
                    &engine(&store), &store, &change, &dir.path().join("store"), "withdrawal"),
            writer_allocations::WriterControls::None => engine(&store).adopt(&store, &change).unwrap(),
        };
        assert_eq!(withdrawn.data, before_withdrawal.data);
    }
    if matches!(mode, OrdinaryPrefixHistory::MiddleZero) {
        let before_tail = store.load().unwrap();
        assert_ordinary_prefix_material_state(&before_tail, &initial, true, "ready");
        assert!(before_tail.owned_scope().unwrap().compositions.values()
            .find(|m| m.output == before_tail.active_revision).unwrap().active.is_empty());
        assert!(matches!(&before_tail.decisions.decisions.iter().find(|d| d.id == "owned-policy").unwrap().status,
            DecisionStatus::Withdrawn { .. }));
        job_action(&store, "prefix-tail-complete", "complete", "reserve");
    }
    let current = store.load().unwrap();
    assert_eq!(current.data.records.iter().filter(|r| r.entity == "job").count(), 3);
    assert!(current.data.events.starts_with(&initial.data.events));
    let pointer = std::fs::read(dir.path().join("store/CURRENT")).unwrap();
    OrdinaryPrefixFixture { dir, store, initial, historical, current, pointer }
}

#[test]
fn ordinary_prefix_genuine_one_epoch() {
    let fixture = ordinary_prefix_history_fixture(OrdinaryPrefixHistory::One);
    fixture.current.assert_ordinary_prefix_for_test(&fixture.initial, &fixture.historical, &[0]);
    assert_eq!(fixture.store.load().unwrap(), fixture.current);
    assert_eq!(std::fs::read(fixture.dir.path().join("store/CURRENT")).unwrap(), fixture.pointer);
}

#[test]
fn ordinary_prefix_genuine_two_zero_epochs() {
    let fixture = ordinary_prefix_history_fixture(OrdinaryPrefixHistory::TwoZero);
    fixture.current.assert_ordinary_prefix_for_test(&fixture.initial, &fixture.historical, &[0, 0]);
    assert_eq!(fixture.store.load().unwrap(), fixture.current);
    assert_eq!(std::fs::read(fixture.dir.path().join("store/CURRENT")).unwrap(), fixture.pointer);
}

#[test]
fn ordinary_prefix_genuine_three_zero_epochs() {
    let fixture = ordinary_prefix_history_fixture(OrdinaryPrefixHistory::ThreeZero);
    fixture.current.assert_ordinary_prefix_for_test(&fixture.initial, &fixture.historical, &[0, 0, 0]);
    assert_eq!(fixture.store.load().unwrap(), fixture.current);
    assert_eq!(std::fs::read(fixture.dir.path().join("store/CURRENT")).unwrap(), fixture.pointer);
}

#[test]
fn ordinary_prefix_genuine_middle_zero_material_cycle() {
    let fixture = ordinary_prefix_history_fixture(OrdinaryPrefixHistory::MiddleZero);
    fixture.current.assert_ordinary_prefix_for_test(&fixture.initial, &fixture.historical, &[2, 0, 1]);
    assert_eq!(fixture.store.load().unwrap(), fixture.current);
    assert_eq!(std::fs::read(fixture.dir.path().join("store/CURRENT")).unwrap(), fixture.pointer);
}

#[test]
fn ordinary_prefix_genuine_middle_event_material_cycle() {
    let fixture = ordinary_prefix_history_fixture(OrdinaryPrefixHistory::MiddleEvents);
    fixture.current.assert_ordinary_prefix_for_test(&fixture.initial, &fixture.historical, &[0, 2, 0]);
    assert_eq!(fixture.store.load().unwrap(), fixture.current);
    assert_eq!(std::fs::read(fixture.dir.path().join("store/CURRENT")).unwrap(), fixture.pointer);
}

#[test]
fn historical_initial_loan_genuine_three_zero() {
    let fixture = ordinary_prefix_history_fixture(OrdinaryPrefixHistory::ThreeZero);
    fixture.current.assert_ordinary_prefix_for_test(&fixture.initial, &fixture.historical, &[0, 0, 0]);
    assert_eq!(fixture.historical.len(), 2);
    fixture.current.assert_historical_initial_loan_for_test(fixture.historical.last().unwrap());
    assert_eq!(fixture.store.load().unwrap(), fixture.current);
    assert_eq!(std::fs::read(fixture.dir.path().join("store/CURRENT")).unwrap(), fixture.pointer);
}

#[test]
fn historical_initial_loan_genuine_middle_zero() {
    let fixture = ordinary_prefix_history_fixture(OrdinaryPrefixHistory::MiddleZero);
    fixture.current.assert_ordinary_prefix_for_test(&fixture.initial, &fixture.historical, &[2, 0, 1]);
    assert_eq!(fixture.historical.len(), 2);
    fixture.current.assert_historical_initial_loan_for_test(fixture.historical.last().unwrap());
    assert_eq!(fixture.store.load().unwrap(), fixture.current);
    assert_eq!(std::fs::read(fixture.dir.path().join("store/CURRENT")).unwrap(), fixture.pointer);
}

#[test]
fn historical_initial_loan_genuine_middle_events() {
    let fixture = ordinary_prefix_history_fixture(OrdinaryPrefixHistory::MiddleEvents);
    fixture.current.assert_ordinary_prefix_for_test(&fixture.initial, &fixture.historical, &[0, 2, 0]);
    assert_eq!(fixture.historical.len(), 2);
    fixture.current.assert_historical_initial_loan_for_test(fixture.historical.last().unwrap());
    assert_eq!(fixture.store.load().unwrap(), fixture.current);
    assert_eq!(std::fs::read(fixture.dir.path().join("store/CURRENT")).unwrap(), fixture.pointer);
}

fn assert_retained_snapshot_borrow_trace(observations: &[RetainedSnapshotBorrow]) -> (usize, usize) {
    use RetainedSnapshotBorrowStage::*;
    assert!(!observations.is_empty(), "actual retained replay route must be reached");
    let mut calls = 0;
    let mut completed_locked = 0;
    for group in observations.chunk_by(|a,b| a.call == b.call) {
        calls += 1;
        let first = group.first().unwrap();
        assert_eq!(first.call, calls);
        let stages: Vec<_> = group.iter().map(|observation|observation.stage).collect();
        assert!([&[Entry][..], &[Entry,BeforeCurrent][..], &[Entry,BeforeCurrent,AfterCurrent][..]].contains(&stages.as_slice()));
        if first.locked && stages == [Entry,BeforeCurrent,AfterCurrent] {completed_locked += 1;}
        for observation in group {
            assert!(observation.same_snapshot);
            assert_eq!(observation.context_address, observation.current_address);
            assert_eq!(observation.current_address, first.current_address);
            assert_eq!(observation.shape, first.shape);
            assert_eq!(observation.scene_index, first.scene_index);
            assert_eq!(observation.locked, first.locked);
        }
        eprintln!("P5_RETAINED_SNAPSHOT_BORROW call={} scene={} locked={} shape={:?} stages={:?} context_ptr_equal=true",
            first.call, first.scene_index, first.locked, first.shape, stages);
    }
    (calls, completed_locked)
}

fn assert_single_retained_snapshot_borrow(
    observations: &[RetainedSnapshotBorrow], snapshot: &product_store::ProjectSnapshot,
    stages: &[RetainedSnapshotBorrowStage],
) {
    assert_eq!(assert_retained_snapshot_borrow_trace(observations).0, 1);
    assert_eq!(observations.iter().map(|o| o.stage).collect::<Vec<_>>(), stages);
    let expected = (snapshot.programs.len(), snapshot.adoptions.len(), snapshot.data.events.len(),
        Some(snapshot.owned_scope().unwrap().layers.len()), snapshot.decisions.decisions.len());
    assert!(observations.iter().all(|o| o.locked && o.scene_index == 0 && o.shape == expected));
}

fn assert_retained_scene_mints(observations: &[RetainedSceneMintObservation], kind: RetainedSceneMintKind, expected: usize) {
    assert_eq!(observations.len(), expected);
    for observation in observations {
        assert_eq!(observation.kind, kind);
        assert!(observation.same_decision && observation.same_program && observation.same_scenario);
        assert!(observation.snapshot_matches);
        assert!(observation.shape.1 > 0 && observation.shape.4 > 0 && observation.shape.7 > 0);
        eprintln!("P5_RETAINED_SCENE_MINT kind={:?} shape={:?} current_shape={:?} decision_program_scenario_borrowed=true snapshot_digest_equal=true",
            observation.kind, observation.shape, observation.current_shape);
    }
}

#[test]
fn owned_retained_initialization_direct_canonical_and_deep_owner(){
    let (a,b)=pair();
    let (_dir,store,a,b)=archive_policy_small_basis_with_pair(common::rich_initialization_pair(a,b));
    let adopted=archive_policy_adopt_small(&store,&a,&b,false);
    adopted.assert_retained_initialization_owners_for_test(true);
    assert_eq!(store.load().unwrap(),adopted);
}

#[test]
fn owned_registry_proof_arena_real_transition_clone_refusals(){
    use product_alloc::{AllocationContext,AllocationFailureKind,AllocationSite,with_arena_growths_for_test};
    use product_store::{PointerCodecFailure,StoreError};
    let (dir,store,a,b)=archive_policy_small_basis();
    let root=dir.path().join("store");
    let initial=archive_policy_adopt_small(&store,&a,&b,false);
    let layer=initial.owned_scope().unwrap().layers.keys().next().unwrap().clone();
    let physical=|root:&std::path::Path|std::fs::read_dir(root).unwrap().map(|entry|entry.unwrap()).filter_map(|entry|{
        let name=entry.file_name().into_string().unwrap();
        if name==".write.lock"{return None;}
        assert!(entry.file_type().unwrap().is_file());
        Some((name,std::fs::read(entry.path()).unwrap()))
    }).collect::<std::collections::BTreeMap<_,_>>();
    let node_bytes=registry_proof_node_bytes_for_test();
    let (next_a,next_b)=evolved(&a,&b,"registry-arena-evolution");
    for is_withdrawal in [false,true] {
        let before=store.load().unwrap();
        let operation=if is_withdrawal{"registry-arena-withdrawal"}else{"registry-arena-evolution"};
        let change=if is_withdrawal{
            let (prepared,summary,report)=engine(&store).preview_owned_withdrawal(&store,&layer,operation,ProofBudget::default(),cancel()).unwrap();
            assert_eq!(report.disposition,CheckDisposition::Ready);
            engine(&store).prepare_owned_withdrawal(&store,prepared,&summary.retire_decisions,operation).unwrap()
        }else{
            let (prepared,report)=engine(&store).prepare_owned_evolution(&store,&next_a,&next_b,&sources(&next_a,&next_b),&layer,operation,ProofBudget::default(),cancel()).unwrap();
            assert_eq!(report.disposition,CheckDisposition::Ready);
            engine(&store).prepare_owned_implementation_evolution(&store,prepared,operation).unwrap()
        };
        assert_eq!(store.load().unwrap(),before);
        let saved=physical(&root);
        let fork=||{
            let dir=tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
            let path=dir.path().join("store");
            std::fs::create_dir(&path).unwrap();
            for (name,bytes) in &saved{std::fs::write(path.join(name),bytes).unwrap();}
            let handle=ProductStore::open(&path).unwrap();
            assert_eq!(handle.load().unwrap(),before);
            assert_eq!(physical(&path),saved);
            (dir,handle)
        };
        let adopt=|handle:&ProductStore,cx:&mut AllocationContext|with_arena_growths_for_test(cx,|cx|
            engine(handle).adopt_with_registry_allocations_for_test(handle,&change,cx));
        let (_control_dir,control)=fork();
        let mut fresh=AllocationContext::new();
        let (result,trace)=adopt(&control,&mut fresh);
        let committed=result.unwrap();
        assert_eq!(committed.data,before.data);
        assert_eq!(committed.revision,before.revision+1);
        assert_eq!(trace.len(),fresh.growth_requests());
        let clone_start=trace.iter().position(|m|m.stage=="clone-backing").expect("actual candidate registry cloned");
        assert!(clone_start>0 && trace[..clone_start].iter().all(|m|m.stage=="insert"));
        assert_eq!(trace[clone_start].site,AllocationSite::OrderedMap);
        assert_eq!(trace[clone_start].bytes,(trace.len()-clone_start-1)*node_bytes);
        assert!(trace[clone_start+1..].iter().all(|m|m.stage=="clone-key" && m.site==AllocationSite::String && m.bytes==64));
        assert!(trace.len()>clone_start+1);
        for (i,marker) in trace.iter().enumerate().skip(clone_start){
            let (dir,handle)=fork();
            let path=dir.path().join("store");
            let mut fault=AllocationContext::fail_nth_growth(std::num::NonZeroUsize::new(marker.ordinal).unwrap(),false);
            let (result,actual)=adopt(&handle,&mut fault);
            let failure=match result{
                Err(DecisionError::Store(StoreError::PointerCodec(PointerCodecFailure::Allocation(failure))))=>failure,
                other=>panic!("actual transition clone did not refuse: {other:?}"),
            };
            assert_eq!((failure.kind,failure.site,failure.requested_bytes),(AllocationFailureKind::Injected,marker.site,Some(marker.bytes)));
            assert_eq!(fault.first_failure(),Some(failure));
            assert_eq!(fault.growth_requests(),marker.ordinal);
            assert_eq!(actual.len(),i+1);
            assert_eq!(&actual[..i],&trace[..i]);
            assert_eq!((actual[i].ordinal,actual[i].stage,actual[i].site,actual[i].bytes,actual[i].succeeded),
                (marker.ordinal,marker.stage,marker.site,marker.bytes,false));
            assert_eq!(physical(&path),saved);
            assert_eq!(handle.load().unwrap(),before);
            assert!(!handle.load().unwrap().operations.contains_key(operation));
            let (result,retry_trace)=adopt(&handle,&mut fault);
            assert_eq!(result.unwrap(),committed);
            assert_eq!(retry_trace.len(),trace.len());
            for (a,b) in retry_trace.iter().zip(&trace){
                assert_eq!((a.ordinal-marker.ordinal,a.stage,a.site,a.bytes,a.succeeded),(b.ordinal,b.stage,b.site,b.bytes,b.succeeded));
            }
            assert_eq!(fault.growth_requests(),marker.ordinal+trace.len());
            assert_eq!(ProductStore::open(&path).unwrap().load().unwrap(),committed);
            let committed_bytes=physical(&path);
            let committed_growths=fault.growth_requests();
            let committed_failure=fault.first_failure();
            let (retry,seen)=adopt(&handle,&mut fault);
            assert_eq!(retry.unwrap(),committed);
            assert!(seen.is_empty());
            assert_eq!(fault.growth_requests(),committed_growths);
            assert_eq!(fault.first_failure(),committed_failure);
            assert_eq!(physical(&path),committed_bytes);
        }
        eprintln!("P5_REGISTRY_ARENA_TRANSITION withdrawal={is_withdrawal} actual={trace:?} clone_start={clone_start} exact_retry=true");
        assert_eq!(physical(&root),saved);
        assert_eq!(engine(&store).adopt(&store,&change).unwrap(),committed);
    }
    assert_eq!(ProductStore::open(&root).unwrap().load().unwrap(),store.load().unwrap());
}

#[test]
fn owned_registry_recipe_arena_real_transition_refusals(){
    use product_alloc::{AllocationContext,AllocationFailureKind,AllocationSite,with_arena_growths_for_test};
    use product_store::{PointerCodecFailure,StoreError};
    let (dir,store,a,b)=archive_policy_small_basis();
    let root=dir.path().join("store");
    let initial=archive_policy_adopt_small(&store,&a,&b,false);
    let layer=initial.owned_scope().unwrap().layers.keys().next().unwrap().clone();
    let physical=|root:&std::path::Path|std::fs::read_dir(root).unwrap().map(|entry|entry.unwrap()).filter_map(|entry|{
        let name=entry.file_name().into_string().unwrap();
        if name==".write.lock"{return None;}
        assert!(entry.file_type().unwrap().is_file());
        Some((name,std::fs::read(entry.path()).unwrap()))
    }).collect::<std::collections::BTreeMap<_,_>>();
    let node_bytes=registry_recipe_node_bytes_for_test();
    let (next_a,next_b)=evolved(&a,&b,"registry-arena-evolution");
    for is_withdrawal in [false,true] {
        let before=store.load().unwrap();
        let operation=if is_withdrawal{"registry-arena-withdrawal"}else{"registry-arena-evolution"};
        let change=if is_withdrawal{
            let (prepared,summary,report)=engine(&store).preview_owned_withdrawal(&store,&layer,operation,ProofBudget::default(),cancel()).unwrap();
            assert_eq!(report.disposition,CheckDisposition::Ready);
            engine(&store).prepare_owned_withdrawal(&store,prepared,&summary.retire_decisions,operation).unwrap()
        }else{
            let (prepared,report)=engine(&store).prepare_owned_evolution(&store,&next_a,&next_b,&sources(&next_a,&next_b),&layer,operation,ProofBudget::default(),cancel()).unwrap();
            assert_eq!(report.disposition,CheckDisposition::Ready);
            engine(&store).prepare_owned_implementation_evolution(&store,prepared,operation).unwrap()
        };
        assert_eq!(store.load().unwrap(),before);
        let saved=physical(&root);
        let fork=||{
            let dir=tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
            let path=dir.path().join("store");
            std::fs::create_dir(&path).unwrap();
            for (name,bytes) in &saved{std::fs::write(path.join(name),bytes).unwrap();}
            let handle=ProductStore::open(&path).unwrap();
            assert_eq!(handle.load().unwrap(),before);
            assert_eq!(physical(&path),saved);
            (dir,handle)
        };
        let adopt=|handle:&ProductStore,cx:&mut AllocationContext|{
            let mut proof=AllocationContext::new();
            let (result,trace)=with_arena_growths_for_test(cx,|cx|
                engine(handle).adopt_with_recipe_allocations_for_test(handle,&change,&mut proof,cx));
            (result,trace,proof.growth_requests())
        };
        let (_control_dir,control)=fork();
        let mut fresh=AllocationContext::new();
        let (result,trace,old_proof)=adopt(&control,&mut fresh);
        assert_eq!(old_proof,3);
        let committed=result.unwrap();
        assert_eq!(committed.data,before.data);
        assert_eq!(committed.revision,before.revision+1);
        assert_eq!(trace.len(),fresh.growth_requests());
        let clone_start=trace.iter().position(|m|m.stage=="clone-backing").expect("actual candidate registry cloned");
        assert!(clone_start>0 && trace[..clone_start].iter().all(|m|m.stage=="insert"));
        assert_eq!(trace[clone_start].site,AllocationSite::OrderedMap);
        let append_start=trace.iter().position(|m|m.stage=="insert-key").expect("actual appended transition key");
        assert!(append_start>clone_start+1);
        assert_eq!(trace[clone_start].bytes,(append_start-clone_start-1)*node_bytes);
        assert!(trace[clone_start+1..append_start].iter().all(|m|m.stage=="clone-key" && m.site==AllocationSite::String && m.bytes==64));
        assert_eq!((trace[append_start].site,trace[append_start].bytes),(AllocationSite::String,64));
        assert!(trace[append_start+1..].iter().all(|m|m.stage=="insert" && m.site==AllocationSite::OrderedMap));
        assert!(trace.iter().all(|m|m.succeeded));
        for (i,marker) in trace.iter().enumerate(){
            let (dir,handle)=fork();
            let path=dir.path().join("store");
            let mut fault=AllocationContext::fail_nth_growth(std::num::NonZeroUsize::new(marker.ordinal).unwrap(),false);
            let (result,actual,_)=adopt(&handle,&mut fault);
            let failure=match result{
                Err(DecisionError::Store(StoreError::PointerCodec(PointerCodecFailure::Allocation(failure))))=>failure,
                other=>panic!("actual transition clone did not refuse: {other:?}"),
            };
            assert_eq!((failure.kind,failure.site,failure.requested_bytes),(AllocationFailureKind::Injected,marker.site,Some(marker.bytes)));
            assert_eq!(fault.first_failure(),Some(failure));
            assert_eq!(fault.growth_requests(),marker.ordinal);
            assert_eq!(actual.len(),i+1);
            assert_eq!(&actual[..i],&trace[..i]);
            assert_eq!((actual[i].ordinal,actual[i].stage,actual[i].site,actual[i].bytes,actual[i].succeeded),
                (marker.ordinal,marker.stage,marker.site,marker.bytes,false));
            assert_eq!(physical(&path),saved);
            assert_eq!(handle.load().unwrap(),before);
            assert!(!handle.load().unwrap().operations.contains_key(operation));
            let (result,retry_trace,retry_proof)=adopt(&handle,&mut fault);
            assert_eq!(retry_proof,old_proof);
            assert_eq!(result.unwrap(),committed);
            assert_eq!(retry_trace.len(),trace.len());
            for (a,b) in retry_trace.iter().zip(&trace){
                assert_eq!((a.ordinal-marker.ordinal,a.stage,a.site,a.bytes,a.succeeded),(b.ordinal,b.stage,b.site,b.bytes,b.succeeded));
            }
            assert_eq!(fault.growth_requests(),marker.ordinal+trace.len());
            assert_eq!(ProductStore::open(&path).unwrap().load().unwrap(),committed);
            let committed_bytes=physical(&path);
            let committed_growths=fault.growth_requests();
            let committed_failure=fault.first_failure();
            let (retry,seen,committed_proof)=adopt(&handle,&mut fault);
            assert_eq!(committed_proof,0);
            assert_eq!(retry.unwrap(),committed);
            assert!(seen.is_empty());
            assert_eq!(fault.growth_requests(),committed_growths);
            assert_eq!(fault.first_failure(),committed_failure);
            assert_eq!(physical(&path),committed_bytes);
        }
        eprintln!("P5_RECIPE_ARENA_TRANSITION withdrawal={is_withdrawal} actual={trace:?} clone_start={clone_start} append_start={append_start} old_proof={old_proof} exact_retry=true");
        assert_eq!(physical(&root),saved);
        assert_eq!(engine(&store).adopt(&store,&change).unwrap(),committed);
    }
    assert_eq!(ProductStore::open(&root).unwrap().load().unwrap(),store.load().unwrap());
}

#[test]
fn owned_registry_initialization_arena_real_transition_refusals(){
    use product_alloc::{AllocationContext,AllocationFailureKind,AllocationSite,with_arena_growths_for_test,with_arena_field_ranges_for_test,selected_initialization_faults_for_test};
    use product_store::{PointerCodecFailure,StoreError};
    let (a,b)=pair();
    let (dir,store,a,b)=archive_policy_small_basis_with_pair(common::rich_initialization_pair(a,b));
    let root=dir.path().join("store");
    let initial=archive_policy_adopt_small(&store,&a,&b,false);
    let layer=initial.owned_scope().unwrap().layers.keys().next().unwrap().clone();
    let physical=|root:&std::path::Path|std::fs::read_dir(root).unwrap().map(|entry|entry.unwrap()).filter_map(|entry|{
        let name=entry.file_name().into_string().unwrap();
        if name==".write.lock"{return None;}
        assert!(entry.file_type().unwrap().is_file());
        Some((name,std::fs::read(entry.path()).unwrap()))
    }).collect::<std::collections::BTreeMap<_,_>>();
    let node_bytes=registry_initialization_node_bytes_for_test();
    let (next_a,next_b)=evolved(&a,&b,"registry-arena-evolution");
    for is_withdrawal in [false,true] {
        let before=store.load().unwrap();
        let operation=if is_withdrawal{"registry-arena-withdrawal"}else{"registry-arena-evolution"};
        let change=if is_withdrawal{
            let (prepared,summary,report)=engine(&store).preview_owned_withdrawal(&store,&layer,operation,ProofBudget::default(),cancel()).unwrap();
            assert_eq!(report.disposition,CheckDisposition::Ready);
            engine(&store).prepare_owned_withdrawal(&store,prepared,&summary.retire_decisions,operation).unwrap()
        }else{
            let (prepared,report)=engine(&store).prepare_owned_evolution(&store,&next_a,&next_b,&sources(&next_a,&next_b),&layer,operation,ProofBudget::default(),cancel()).unwrap();
            assert_eq!(report.disposition,CheckDisposition::Ready);
            engine(&store).prepare_owned_implementation_evolution(&store,prepared,operation).unwrap()
        };
        assert_eq!(store.load().unwrap(),before);
        let saved=physical(&root);
        let fork=||{
            let dir=tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
            let path=dir.path().join("store");
            std::fs::create_dir(&path).unwrap();
            for (name,bytes) in &saved{std::fs::write(path.join(name),bytes).unwrap();}
            let handle=ProductStore::open(&path).unwrap();
            assert_eq!(handle.load().unwrap(),before);
            assert_eq!(physical(&path),saved);
            (dir,handle)
        };
        let adopt=|handle:&ProductStore,cx:&mut AllocationContext|{
            let mut proof=AllocationContext::new();
            let mut recipe=AllocationContext::new();
            let ((result,trace),fields)=with_arena_field_ranges_for_test(||with_arena_growths_for_test(cx,|cx|
                engine(handle).adopt_with_initialization_allocations_for_test(handle,&change,&mut proof,&mut recipe,cx)));
            (result,trace,fields,[proof.growth_requests(),recipe.growth_requests()])
        };
        let (_control_dir,control)=fork();
        let mut fresh=AllocationContext::new();
        let (result,trace,fields,old_cursors)=adopt(&control,&mut fresh);
        assert_eq!(old_cursors,[3,if is_withdrawal{7}else{5}]);
        let committed=result.unwrap();
        committed.assert_retained_initialization_canonical_for_test();
        assert_eq!(committed.data,before.data);
        assert_eq!(committed.revision,before.revision+1);
        assert_eq!(trace.len(),fresh.growth_requests());
        let clone_start=trace.iter().position(|m|m.stage=="clone-backing").expect("actual candidate registry cloned");
        assert!(clone_start>0 && trace[..clone_start].iter().all(|m|matches!(m.stage,"insert"|"insert-value")));
        assert_eq!(trace[clone_start].site,AllocationSite::OrderedMap);
        let append_start=trace.iter().position(|m|m.stage=="insert-key").expect("actual appended transition key");
        assert!(append_start>clone_start+1);
        let clone_keys=trace[clone_start+1..append_start].iter().filter(|m|m.stage=="clone-key").count();
        assert!(clone_keys>0);
        assert_eq!(trace[clone_start].bytes,clone_keys*node_bytes);
        assert!(trace[clone_start+1..append_start].iter().all(|m|matches!(m.stage,"clone-key"|"clone-value")));
        assert_eq!((trace[append_start].site,trace[append_start].bytes),(AllocationSite::String,64));
        assert!(trace[append_start+1..].iter().all(|m|matches!(m.stage,"insert"|"insert-value")));
        assert!(trace.iter().all(|m|m.succeeded));
        assert!(fields.iter().any(|r|r.field=="addition.value-list"));
        let selected=selected_initialization_faults_for_test(&trace,&fields);
        eprintln!("P5_INIT_TRANSITION_PLAN withdrawal={is_withdrawal} reached={} selected={} selected_ordinals={:?} fields={fields:?}",trace.len(),selected.len(),selected.iter().map(|i|i+1).collect::<Vec<_>>());
        for &i in &selected{
            let marker=&trace[i];
            let (dir,handle)=fork();
            let path=dir.path().join("store");
            let mut fault=AllocationContext::fail_nth_growth(std::num::NonZeroUsize::new(marker.ordinal).unwrap(),false);
            let (result,actual,_,_)=adopt(&handle,&mut fault);
            let failure=match result{
                Err(DecisionError::Store(StoreError::PointerCodec(PointerCodecFailure::Allocation(failure))))=>failure,
                other=>panic!("actual transition clone did not refuse: {other:?}"),
            };
            assert_eq!((failure.kind,failure.site,failure.requested_bytes),(AllocationFailureKind::Injected,marker.site,Some(marker.bytes)));
            assert_eq!(fault.first_failure(),Some(failure));
            assert_eq!(fault.growth_requests(),marker.ordinal);
            assert_eq!(actual.len(),i+1);
            assert_eq!(&actual[..i],&trace[..i]);
            assert_eq!((actual[i].ordinal,actual[i].stage,actual[i].site,actual[i].bytes,actual[i].succeeded),
                (marker.ordinal,marker.stage,marker.site,marker.bytes,false));
            assert_eq!(physical(&path),saved);
            assert_eq!(handle.load().unwrap(),before);
            assert!(!handle.load().unwrap().operations.contains_key(operation));
            let (result,retry_trace,_,retry_cursors)=adopt(&handle,&mut fault);
            assert_eq!(retry_cursors,old_cursors);
            assert_eq!(result.unwrap(),committed);
            assert_eq!(retry_trace.len(),trace.len());
            for (a,b) in retry_trace.iter().zip(&trace){
                assert_eq!((a.ordinal-marker.ordinal,a.stage,a.site,a.bytes,a.succeeded),(b.ordinal,b.stage,b.site,b.bytes,b.succeeded));
            }
            assert_eq!(fault.growth_requests(),marker.ordinal+trace.len());
            assert_eq!(fault.first_failure(),Some(failure));
            assert_eq!(ProductStore::open(&path).unwrap().load().unwrap(),committed);
            let committed_bytes=physical(&path);
            let committed_growths=fault.growth_requests();
            let committed_failure=fault.first_failure();
            let (retry,seen,_,committed_cursors)=adopt(&handle,&mut fault);
            assert_eq!(committed_cursors,[0,0]);
            assert_eq!(retry.unwrap(),committed);
            assert!(seen.is_empty());
            assert_eq!(fault.growth_requests(),committed_growths);
            assert_eq!(fault.first_failure(),committed_failure);
            assert_eq!(physical(&path),committed_bytes);
        }
        eprintln!("P5_INIT_ARENA_TRANSITION withdrawal={is_withdrawal} verified={}/{} actual={trace:?} clone_start={clone_start} append_start={append_start} old_cursors={old_cursors:?} exact_retry=true",selected.len(),trace.len());
        assert_eq!(physical(&root),saved);
        assert_eq!(engine(&store).adopt(&store,&change).unwrap(),committed);
    }
    assert_eq!(ProductStore::open(&root).unwrap().load().unwrap(),store.load().unwrap());
}

#[test]
fn owned_retained_manifest_direct_canonical_and_closed_owner(){
    let (dir,store,a,b)=archive_policy_small_basis();
    let initial=archive_policy_adopt_small(&store,&a,&b,false);
    initial.assert_manifest_registry_canonical_for_test();
    let layer=initial.owned_scope().unwrap().layers.keys().next().unwrap().clone();
    let (next_a,next_b)=evolved(&a,&b,"manifest-direct-evolution");
    let (prepared,report)=engine(&store).prepare_owned_evolution(&store,&next_a,&next_b,&sources(&next_a,&next_b),&layer,"manifest-direct-evolution",ProofBudget::default(),cancel()).unwrap();
    assert_eq!(report.disposition,CheckDisposition::Ready);
    let change=engine(&store).prepare_owned_implementation_evolution(&store,prepared,"manifest-direct-evolution").unwrap();
    let after=engine(&store).adopt(&store,&change).unwrap();
    after.assert_manifest_registry_closed_owners_for_test();
    let (prepared,summary,report)=engine(&store).preview_owned_withdrawal(&store,&layer,"manifest-direct-withdrawal",ProofBudget::default(),cancel()).unwrap();
    assert_eq!(report.disposition,CheckDisposition::Ready);
    let change=engine(&store).prepare_owned_withdrawal(&store,prepared,&summary.retire_decisions,"manifest-direct-withdrawal").unwrap();
    let withdrawn=engine(&store).adopt(&store,&change).unwrap();
    withdrawn.assert_manifest_registry_closed_owners_for_test();
    assert_eq!(ProductStore::open(dir.path().join("store")).unwrap().load().unwrap(),withdrawn);
}

#[test]
fn owned_registry_manifest_arena_real_transition_refusals(){
    use product_alloc::{AllocationContext,AllocationFailureKind,AllocationSite,with_arena_growths_for_test,with_arena_field_ranges_for_test,selected_initialization_faults_for_test};
    use product_store::{PointerCodecFailure,StoreError};
    let (dir,store,a,b)=archive_policy_small_basis();
    let root=dir.path().join("store");
    let initial=archive_policy_adopt_small(&store,&a,&b,false);
    let layer=initial.owned_scope().unwrap().layers.keys().next().unwrap().clone();
    let physical=|root:&std::path::Path|std::fs::read_dir(root).unwrap().map(|entry|entry.unwrap()).filter_map(|entry|{
        let name=entry.file_name().into_string().unwrap();
        if name==".write.lock"{return None;}
        assert!(entry.file_type().unwrap().is_file());
        Some((name,std::fs::read(entry.path()).unwrap()))
    }).collect::<std::collections::BTreeMap<_,_>>();
    let node_bytes=registry_manifest_node_bytes_for_test();
    let (next_a,next_b)=evolved(&a,&b,"manifest-arena-evolution");
    for is_withdrawal in [false,true] {
        let before=store.load().unwrap();
        let operation=if is_withdrawal{"manifest-arena-withdrawal"}else{"manifest-arena-evolution"};
        let change=if is_withdrawal{
            let (prepared,summary,report)=engine(&store).preview_owned_withdrawal(&store,&layer,operation,ProofBudget::default(),cancel()).unwrap();
            assert_eq!(report.disposition,CheckDisposition::Ready);
            engine(&store).prepare_owned_withdrawal(&store,prepared,&summary.retire_decisions,operation).unwrap()
        }else{
            let (prepared,report)=engine(&store).prepare_owned_evolution(&store,&next_a,&next_b,&sources(&next_a,&next_b),&layer,operation,ProofBudget::default(),cancel()).unwrap();
            assert_eq!(report.disposition,CheckDisposition::Ready);
            engine(&store).prepare_owned_implementation_evolution(&store,prepared,operation).unwrap()
        };
        assert_eq!(store.load().unwrap(),before);
        let saved=physical(&root);
        let fork=||{
            let dir=tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
            let path=dir.path().join("store");
            std::fs::create_dir(&path).unwrap();
            for (name,bytes) in &saved{std::fs::write(path.join(name),bytes).unwrap();}
            let handle=ProductStore::open(&path).unwrap();
            assert_eq!(handle.load().unwrap(),before);
            assert_eq!(physical(&path),saved);
            (dir,handle)
        };
        let adopt=|handle:&ProductStore,cx:&mut AllocationContext|{
            let mut proof=AllocationContext::new();
            let mut recipe=AllocationContext::new();
            let mut initialization=AllocationContext::new();
            let mut epoch=AllocationContext::new();
            let ((result,trace),fields)=with_arena_field_ranges_for_test(||with_arena_growths_for_test(cx,|cx|
                engine(handle).adopt_with_manifest_allocations_for_test(handle,&change,&mut proof,&mut recipe,&mut initialization,&mut epoch,cx)));
            (result,trace,fields,[proof.growth_requests(),recipe.growth_requests(),initialization.growth_requests(),epoch.growth_requests()])
        };
        let (_control_dir,control)=fork();
        let mut fresh=AllocationContext::new();
        let (result,trace,fields,old_cursors)=adopt(&control,&mut fresh);
        assert_eq!(&old_cursors[..2],&[3,if is_withdrawal{7}else{5}]);
        assert!(old_cursors[2]>0 && old_cursors[3]>0);
        let committed=result.unwrap();
        committed.assert_manifest_registry_canonical_for_test();
        let state=committed.owned_scope().unwrap();
        let current_manifest=&state.compositions[&state.adoptions.last().unwrap().composition];
        assert!(!current_manifest.correspondences.is_empty());
        assert!(current_manifest.correspondences.iter().any(|c|!c.sources.edits.is_empty()));
        assert_eq!(committed.data,before.data);
        assert_eq!(committed.revision,before.revision+1);
        assert_eq!(trace.len(),fresh.growth_requests());
        let clone_start=trace.iter().position(|m|m.stage=="clone-backing").expect("actual candidate registry cloned");
        assert!(clone_start>0 && trace[..clone_start].iter().all(|m|matches!(m.stage,"insert"|"insert-value")));
        assert_eq!(trace[clone_start].site,AllocationSite::OrderedMap);
        let append_start=trace.iter().position(|m|m.stage=="insert-key").expect("actual appended transition key");
        assert!(append_start>clone_start+1);
        let clone_keys=trace[clone_start+1..append_start].iter().filter(|m|m.stage=="clone-key").count();
        assert!(clone_keys>0);
        assert_eq!(trace[clone_start].bytes,clone_keys*node_bytes);
        assert!(trace[clone_start+1..append_start].iter().all(|m|matches!(m.stage,"clone-key"|"clone-value")));
        assert_eq!((trace[append_start].site,trace[append_start].bytes),(AllocationSite::String,64));
        assert!(trace[append_start+1..].iter().all(|m|matches!(m.stage,"insert"|"insert-value")));
        assert!(trace.iter().all(|m|m.succeeded));
        assert!(fields.iter().any(|r|r.field=="manifest.edit.id"));
        let selected=selected_initialization_faults_for_test(&trace,&fields);
        eprintln!("P5_MANIFEST_TRANSITION_PLAN withdrawal={is_withdrawal} reached={} selected={} selected_ordinals={:?} fields={fields:?}",trace.len(),selected.len(),selected.iter().map(|i|i+1).collect::<Vec<_>>());
        for &i in &selected{
            let marker=&trace[i];
            let (dir,handle)=fork();
            let path=dir.path().join("store");
            let mut fault=AllocationContext::fail_nth_growth(std::num::NonZeroUsize::new(marker.ordinal).unwrap(),false);
            let (result,actual,_,_)=adopt(&handle,&mut fault);
            let failure=match result{
                Err(DecisionError::Store(StoreError::PointerCodec(PointerCodecFailure::Allocation(failure))))=>failure,
                other=>panic!("actual transition clone did not refuse: {other:?}"),
            };
            assert_eq!((failure.kind,failure.site,failure.requested_bytes),(AllocationFailureKind::Injected,marker.site,Some(marker.bytes)));
            assert_eq!(fault.first_failure(),Some(failure));
            assert_eq!(fault.growth_requests(),marker.ordinal);
            assert_eq!(actual.len(),i+1);
            assert_eq!(&actual[..i],&trace[..i]);
            assert_eq!((actual[i].ordinal,actual[i].stage,actual[i].site,actual[i].bytes,actual[i].succeeded),
                (marker.ordinal,marker.stage,marker.site,marker.bytes,false));
            assert_eq!(physical(&path),saved);
            assert_eq!(handle.load().unwrap(),before);
            assert!(!handle.load().unwrap().operations.contains_key(operation));
            let (result,retry_trace,_,retry_cursors)=adopt(&handle,&mut fault);
            assert_eq!(retry_cursors,old_cursors);
            assert_eq!(result.unwrap(),committed);
            assert_eq!(retry_trace.len(),trace.len());
            for (a,b) in retry_trace.iter().zip(&trace){
                assert_eq!((a.ordinal-marker.ordinal,a.stage,a.site,a.bytes,a.succeeded),(b.ordinal,b.stage,b.site,b.bytes,b.succeeded));
            }
            assert_eq!(fault.growth_requests(),marker.ordinal+trace.len());
            assert_eq!(fault.first_failure(),Some(failure));
            assert_eq!(ProductStore::open(&path).unwrap().load().unwrap(),committed);
            let committed_bytes=physical(&path);
            let committed_growths=fault.growth_requests();
            let committed_failure=fault.first_failure();
            let (retry,seen,_,committed_cursors)=adopt(&handle,&mut fault);
            assert_eq!(committed_cursors,[0,0,0,0]);
            assert_eq!(retry.unwrap(),committed);
            assert!(seen.is_empty());
            assert_eq!(fault.growth_requests(),committed_growths);
            assert_eq!(fault.first_failure(),committed_failure);
            assert_eq!(physical(&path),committed_bytes);
        }
        for i in [0,selected.len()-1]{
            let i=selected[i];
            let marker=&trace[i];
            let (dir,handle)=fork();
            let path=dir.path().join("store");
            let mut sticky=AllocationContext::fail_nth_growth(std::num::NonZeroUsize::new(marker.ordinal).unwrap(),true);
            let (result,actual,_,_)=adopt(&handle,&mut sticky);
            let failure=match result{
                Err(DecisionError::Store(StoreError::PointerCodec(PointerCodecFailure::Allocation(failure))))=>failure,
                other=>panic!("actual sticky manifest refusal: {other:?}"),
            };
            assert_eq!((failure.kind,failure.site,failure.requested_bytes),(AllocationFailureKind::Injected,marker.site,Some(marker.bytes)));
            assert_eq!(sticky.first_failure(),Some(failure));
            assert_eq!(actual.len(),i+1);
            assert_eq!(&actual[..i],&trace[..i]);
            assert_eq!((actual[i].ordinal,actual[i].stage,actual[i].site,actual[i].bytes,actual[i].succeeded),
                (marker.ordinal,marker.stage,marker.site,marker.bytes,false));
            assert_eq!(physical(&path),saved);
            assert_eq!(handle.load().unwrap(),before);
            let (result,reached,_,retry_cursors)=adopt(&handle,&mut AllocationContext::new());
            assert_eq!(reached,trace);
            assert_eq!(retry_cursors,old_cursors);
            assert_eq!(result.unwrap(),committed);
            assert_eq!(ProductStore::open(&path).unwrap().load().unwrap(),committed);
        }
        eprintln!("P5_MANIFEST_ARENA_TRANSITION withdrawal={is_withdrawal} verified={}/{} actual={trace:?} clone_start={clone_start} append_start={append_start} old_cursors={old_cursors:?} exact_retry=true",selected.len(),trace.len());
        assert_eq!(physical(&root),saved);
        assert_eq!(engine(&store).adopt(&store,&change).unwrap(),committed);
    }
    assert_eq!(ProductStore::open(&root).unwrap().load().unwrap(),store.load().unwrap());
}

#[test]
fn owned_registry_epoch_vector_real_transition_refusals(){
    use product_alloc::{AllocationContext,AllocationFailureKind,AllocationSite,with_arena_growths_for_test};
    use product_store::{PointerCodecFailure,StoreError};
    let (dir,store,a,b)=archive_policy_small_basis();
    let root=dir.path().join("store");
    let initial=archive_policy_adopt_small(&store,&a,&b,false);
    let layer=initial.owned_scope().unwrap().layers.keys().next().unwrap().clone();
    let physical=|root:&std::path::Path|std::fs::read_dir(root).unwrap().map(|entry|entry.unwrap()).filter_map(|entry|{
        let name=entry.file_name().into_string().unwrap();
        if name==".write.lock"{return None;}
        assert!(entry.file_type().unwrap().is_file());
        Some((name,std::fs::read(entry.path()).unwrap()))
    }).collect::<std::collections::BTreeMap<_,_>>();
    let node_bytes=32;
    let (next_a,next_b)=evolved(&a,&b,"epoch-vector-evolution");
    for is_withdrawal in [false,true] {
        let before=store.load().unwrap();
        let operation=if is_withdrawal{"epoch-vector-withdrawal"}else{"epoch-vector-evolution"};
        let change=if is_withdrawal{
            let (prepared,summary,report)=engine(&store).preview_owned_withdrawal(&store,&layer,operation,ProofBudget::default(),cancel()).unwrap();
            assert_eq!(report.disposition,CheckDisposition::Ready);
            engine(&store).prepare_owned_withdrawal(&store,prepared,&summary.retire_decisions,operation).unwrap()
        }else{
            let (prepared,report)=engine(&store).prepare_owned_evolution(&store,&next_a,&next_b,&sources(&next_a,&next_b),&layer,operation,ProofBudget::default(),cancel()).unwrap();
            assert_eq!(report.disposition,CheckDisposition::Ready);
            engine(&store).prepare_owned_implementation_evolution(&store,prepared,operation).unwrap()
        };
        assert_eq!(store.load().unwrap(),before);
        let saved=physical(&root);
        let fork=||{
            let dir=tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
            let path=dir.path().join("store");
            std::fs::create_dir(&path).unwrap();
            for (name,bytes) in &saved{std::fs::write(path.join(name),bytes).unwrap();}
            let handle=ProductStore::open(&path).unwrap();
            assert_eq!(handle.load().unwrap(),before);
            assert_eq!(physical(&path),saved);
            (dir,handle)
        };
        let adopt=|handle:&ProductStore,cx:&mut AllocationContext|{
            let mut proof=AllocationContext::new();
            let mut recipe=AllocationContext::new();
            let mut initialization=AllocationContext::new();
            let (result,trace)=with_arena_growths_for_test(cx,|cx|
                engine(handle).adopt_with_epoch_allocations_for_test(handle,&change,&mut proof,&mut recipe,&mut initialization,cx));
            (result,trace,[proof.growth_requests(),recipe.growth_requests(),initialization.growth_requests()])
        };
        let (_control_dir,control)=fork();
        let mut fresh=AllocationContext::new();
        let (result,trace,old_proof)=adopt(&control,&mut fresh);
        assert_eq!(&old_proof[..2],&[3,if is_withdrawal{7}else{5}]);
        assert!(old_proof[2]>0);
        let committed=result.unwrap();
        assert_eq!(committed.data,before.data);
        assert_eq!(committed.revision,before.revision+1);
        committed.assert_epoch_vector_canonical_and_fallback_for_test();
        assert_eq!(trace.len(),fresh.growth_requests());
        let clone_start=trace.iter().position(|m|m.stage=="epoch-clone-backing").expect("actual candidate epoch vector cloned");
        assert!(trace[..clone_start].iter().all(|m|m.stage=="epoch-push-backing"&&m.site==AllocationSite::Vector));
        let append_start=trace.iter().position(|m|m.stage=="epoch-append-output").expect("actual appended epoch output");
        assert_eq!(trace[clone_start].site,AllocationSite::Vector);
        assert_eq!(trace[clone_start].bytes,before.owned_scope().unwrap().adoptions.len()*node_bytes);
        assert_eq!(append_start-clone_start-1,before.owned_scope().unwrap().adoptions.len());
        assert!(trace[clone_start+1..append_start].iter().all(|m|m.stage=="epoch-clone-digest"&&m.site==AllocationSite::String&&m.bytes==64));
        assert_eq!((trace[append_start].site,trace[append_start].bytes),(AllocationSite::String,64));
        assert!(trace[append_start+1..].iter().all(|m|m.stage=="epoch-push-backing"&&m.site==AllocationSite::Vector));
        assert_eq!(trace.len(),append_start+2,"actual clone exactly full then appended epoch requires backing growth");
        assert!(trace.iter().all(|m|m.succeeded));
        for (i,marker) in trace.iter().enumerate(){
            let (dir,handle)=fork();
            let path=dir.path().join("store");
            let mut fault=AllocationContext::fail_nth_growth(std::num::NonZeroUsize::new(marker.ordinal).unwrap(),false);
            let (result,actual,_)=adopt(&handle,&mut fault);
            let failure=match result{
                Err(DecisionError::Store(StoreError::PointerCodec(PointerCodecFailure::Allocation(failure))))=>failure,
                other=>panic!("actual transition clone did not refuse: {other:?}"),
            };
            assert_eq!((failure.kind,failure.site,failure.requested_bytes),(AllocationFailureKind::Injected,marker.site,Some(marker.bytes)));
            assert_eq!(fault.first_failure(),Some(failure));
            assert_eq!(fault.growth_requests(),marker.ordinal);
            assert_eq!(actual.len(),i+1);
            assert_eq!(&actual[..i],&trace[..i]);
            assert_eq!((actual[i].ordinal,actual[i].stage,actual[i].site,actual[i].bytes,actual[i].succeeded),
                (marker.ordinal,marker.stage,marker.site,marker.bytes,false));
            assert_eq!(physical(&path),saved);
            assert_eq!(handle.load().unwrap(),before);
            assert!(!handle.load().unwrap().operations.contains_key(operation));
            let (result,retry_trace,retry_proof)=adopt(&handle,&mut fault);
            assert_eq!(retry_proof,old_proof);
            assert_eq!(result.unwrap(),committed);
            assert_eq!(retry_trace.len(),trace.len());
            for (a,b) in retry_trace.iter().zip(&trace){
                assert_eq!((a.ordinal-marker.ordinal,a.stage,a.site,a.bytes,a.succeeded),(b.ordinal,b.stage,b.site,b.bytes,b.succeeded));
            }
            assert_eq!(fault.growth_requests(),marker.ordinal+trace.len());
            assert_eq!(ProductStore::open(&path).unwrap().load().unwrap(),committed);
            let committed_bytes=physical(&path);
            let committed_growths=fault.growth_requests();
            let committed_failure=fault.first_failure();
            let (retry,seen,committed_proof)=adopt(&handle,&mut fault);
            assert_eq!(committed_proof,[0,0,0]);
            assert_eq!(retry.unwrap(),committed);
            assert!(seen.is_empty());
            assert_eq!(fault.growth_requests(),committed_growths);
            assert_eq!(fault.first_failure(),committed_failure);
            assert_eq!(physical(&path),committed_bytes);
        }
        let (sticky_dir,sticky_handle)=fork();
        let sticky_path=sticky_dir.path().join("store");
        let mut sticky=AllocationContext::fail_nth_growth(std::num::NonZeroUsize::new(trace[0].ordinal).unwrap(),true);
        let (result,actual,_)=adopt(&sticky_handle,&mut sticky);
        let failure=match result{Err(DecisionError::Store(StoreError::PointerCodec(PointerCodecFailure::Allocation(failure))))=>failure,other=>panic!("actual sticky epoch refusal: {other:?}")};
        assert_eq!((failure.kind,failure.site,failure.requested_bytes),(AllocationFailureKind::Injected,trace[0].site,Some(trace[0].bytes)));
        assert_eq!(sticky.first_failure(),Some(failure));
        assert_eq!(actual.len(),1);
        assert!(!actual[0].succeeded);
        assert_eq!(physical(&sticky_path),saved);
        assert_eq!(sticky_handle.load().unwrap(),before);
        let mut retry=AllocationContext::new();
        let (result,reached,retry_old)=adopt(&sticky_handle,&mut retry);
        assert_eq!(retry_old,old_proof);
        assert_eq!(reached,trace);
        assert_eq!(result.unwrap(),committed);
        assert_eq!(ProductStore::open(&sticky_path).unwrap().load().unwrap(),committed);
        eprintln!("P5_EPOCH_VECTOR_TRANSITION withdrawal={is_withdrawal} actual={trace:?} clone_start={clone_start} append_start={append_start} old_proof={old_proof:?} exact_retry=true");
        assert_eq!(physical(&root),saved);
        assert_eq!(engine(&store).adopt(&store,&change).unwrap(),committed);
    }
    assert_eq!(ProductStore::open(&root).unwrap().load().unwrap(),store.load().unwrap());
}


#[test]
fn combined_transition_reuse_genuine_route() {
    let ((fixture, observations), mints) = with_retained_scene_mints_for_test(|| with_retained_snapshot_borrows_for_test(||
        ordinary_prefix_history_fixture(OrdinaryPrefixHistory::ThreeZero)));
    let (calls, completed_locked) = assert_retained_snapshot_borrow_trace(&observations);
    assert_retained_scene_mints(&mints, RetainedSceneMintKind::Parts, calls);
    assert!(calls > 1 && completed_locked > 1, "real multi-scene locked replays must borrow their contexts");
    fixture.current.assert_combined_transition_reuse_for_test(false);
    assert_eq!(fixture.store.load().unwrap(), fixture.current);
    assert_eq!(std::fs::read(fixture.dir.path().join("store/CURRENT")).unwrap(), fixture.pointer);
}

#[test]
fn locked_transition_program_append_borrowed_comparison_matches_frozen_oracle() {
    let fixture = with_program_append_oracle_for_test(|| ordinary_prefix_history_fixture(OrdinaryPrefixHistory::ThreeZero));
    fixture.current.assert_combined_transition_reuse_for_test(false);
    assert_eq!(fixture.store.load().unwrap(), fixture.current);
    assert_eq!(ProductStore::open(fixture.dir.path().join("store")).unwrap().load().unwrap(), fixture.current);
    assert_eq!(std::fs::read(fixture.dir.path().join("store/CURRENT")).unwrap(), fixture.pointer);
}

#[test]
fn owned_writer_allocations_real_transition_routes() {
    let fixture = ordinary_prefix_history_fixture_with_writer_controls(
        OrdinaryPrefixHistory::ThreeZero, writer_allocations::WriterControls::Legacy);
    fixture.current.assert_combined_transition_reuse_for_test(false);
    assert_eq!(fixture.store.load().unwrap(), fixture.current);
    assert_eq!(std::fs::read(fixture.dir.path().join("store/CURRENT")).unwrap(), fixture.pointer);
}

#[test]
fn owned_writer_adoption_allocations_real_transition_routes() {
    let fixture = ordinary_prefix_history_fixture_with_writer_controls(
        OrdinaryPrefixHistory::ThreeZero, writer_allocations::WriterControls::Structural);
    fixture.current.assert_combined_transition_reuse_for_test(false);
    assert_eq!(fixture.store.load().unwrap(), fixture.current);
    assert_eq!(std::fs::read(fixture.dir.path().join("store/CURRENT")).unwrap(), fixture.pointer);
}

#[test]
fn combined_transition_reuse_fourth_epoch_route() {
    let fixture = ordinary_prefix_history_fixture(OrdinaryPrefixHistory::ThreeZero);
    let (a, b) = pair();
    let (a1, b1) = evolved(&a, &b, "ordinary-prefix-evolution");
    let (a2, b2) = evolved(&a1, &b1, "combined-inactive-evolution");
    let layer = fixture.current.owned_scope().unwrap().layers.keys().next().unwrap().clone();
    let before = fixture.store.load().unwrap();
    let (prepared, report) = engine(&fixture.store).prepare_owned_evolution(&fixture.store,
        &a2, &b2, &sources(&a2, &b2), &layer, "combined-inactive", ProofBudget::default(), cancel()).unwrap();
    assert_eq!(report.disposition, CheckDisposition::Ready);
    let change = engine(&fixture.store).prepare_owned_implementation_evolution(&fixture.store,
        prepared, "combined-inactive").unwrap();
    assert_eq!(fixture.store.load().unwrap(), before);
    let diagnostic = product_store::scope::adoption_diagnostic::start();
    let result = product_store::ProjectSnapshot::with_combined_accounting_for_test(||
        engine(&fixture.store).adopt(&fixture.store, &change));
    drop(diagnostic);
    if result.is_err() {
        assert_eq!(fixture.store.load().unwrap(), before);
        assert_eq!(std::fs::read(fixture.dir.path().join("store/CURRENT")).unwrap(), fixture.pointer);
    }
    let current = result.unwrap();
    assert_eq!(current.data, before.data);
    assert_eq!(current.decisions, before.decisions);
    assert_eq!(current.owned_scope().unwrap().adoptions.len(), 4);
    let pointer = std::fs::read(fixture.dir.path().join("store/CURRENT")).unwrap();
    current.assert_combined_transition_reuse_for_test(true);
    assert_eq!(fixture.store.load().unwrap(), current);
    assert_eq!(std::fs::read(fixture.dir.path().join("store/CURRENT")).unwrap(), pointer);
}

#[test]
fn completed_intervals_genuine_middle_events() {
    let fixture = ordinary_prefix_history_fixture(OrdinaryPrefixHistory::MiddleEvents);
    fixture.current.assert_completed_intervals_for_test();
    assert_eq!(fixture.store.load().unwrap(), fixture.current);
    assert_eq!(std::fs::read(fixture.dir.path().join("store/CURRENT")).unwrap(), fixture.pointer);
}

#[test]
fn completed_intervals_exact_original_source_derive_cost() {
    let (dir,store,a0,b0)=setup();
    let initial=adopt(&store,&a0,&b0);
    let layer=initial.owned_scope().unwrap().layers.keys().next().unwrap().clone();
    let (a1,b1)=evolved(&a0,&b0,"implementation-one");
    let (prepared,report)=engine(&store).prepare_owned_evolution(&store,&a1,&b1,
        &sources(&a1,&b1),&layer,"evolve-active",ProofBudget::default(),cancel()).unwrap();
    assert_eq!(report.disposition,CheckDisposition::Ready);
    let install=engine(&store).prepare_owned_implementation_evolution(&store,prepared,"evolve-active").unwrap();
    let (before_count, after_count) = product_decisions::locked_retained_matches_for_test();
    let previous_matches = ProductStore::locked_current_matches_for_test();
    let (checked_seed, checked_all) = product_store::scope::checked_retained_replay_counts();
    let (current, observations)=with_retained_snapshot_borrows_for_test(||
        engine(&store).adopt(&store,&install).unwrap());
    let (calls, completed_locked)=assert_retained_snapshot_borrow_trace(&observations);
    assert!(calls > 1 && completed_locked > 1);
    assert!(ProductStore::locked_current_matches_for_test() > previous_matches,
        "the production transition must confirm live CURRENT using the locked comparison");
    let (retained_before, retained_after) = product_decisions::locked_retained_matches_for_test();
    assert!(retained_before > before_count && retained_after > after_count,
        "the retained scene must physically confirm exact CURRENT on both sides of replay");
    assert_eq!(retained_before - before_count, retained_after - after_count);
    assert_eq!(completed_locked, retained_after - after_count);
    let (after_seed, after_all) = product_store::scope::checked_retained_replay_counts();
    assert!(after_seed > checked_seed);
    assert!(after_all - checked_all > after_seed - checked_seed,
        "real retained proof must verify both the seed and live applied input histories");
    let pointer=std::fs::read(dir.path().join("store/CURRENT")).unwrap();
    current.assert_completed_source_derive_for_test();
    assert_eq!(store.load().unwrap(),current);
    assert_eq!(std::fs::read(dir.path().join("store/CURRENT")).unwrap(),pointer);
}

#[test]
fn completed_intervals_genuine_two_completions_and_cancellation() {
    let (dir,store,a,b)=archive_policy_small_basis();
    let initial=archive_policy_adopt_small(&store,&a,&b,false);
    job_action(&store,"completed-pair-original-seal","complete","reserve");
    let first_end=store.load().unwrap();
    let layer=initial.owned_scope().unwrap().layers.keys().next().unwrap().clone();
    let (a,b)=evolved(&a,&b,"completed-pair-second-producer");
    let (prepared,report)=engine(&store).prepare_owned_evolution(&store,&a,&b,&sources(&a,&b),&layer,
        "completed-pair-evolution",ProofBudget::default(),cancel()).unwrap();
    assert_eq!(report.disposition,CheckDisposition::Ready);
    let change=engine(&store).prepare_owned_implementation_evolution(&store,prepared,"completed-pair-evolution").unwrap();
    let evolved=engine(&store).adopt(&store,&change).unwrap();
    assert_eq!(evolved.data,first_end.data);
    job_action(&store,"completed-pair-evolved-seal","complete","live");
    let second_end=store.load().unwrap();
    let (prepared,summary,report)=engine(&store).preview_owned_withdrawal(&store,&layer,"completed-pair-withdrawal",
        ProofBudget::default(),cancel()).unwrap();
    assert_eq!(report.disposition,CheckDisposition::Ready);
    assert_eq!(summary.retire_decisions,vec!["owned-policy"]);
    assert_eq!(prepared.seed(),&second_end.data);
    let change=engine(&store).prepare_owned_withdrawal(&store,prepared,&["owned-policy".into()],"completed-pair-withdrawal").unwrap();
    let current=engine(&store).adopt(&store,&change).unwrap();
    assert_eq!(current.data,second_end.data);
    let pointer=std::fs::read(dir.path().join("store/CURRENT")).unwrap();
    current.assert_completed_intervals_with_seals_for_test();
    assert_eq!(store.load().unwrap(),current);
    assert_eq!(std::fs::read(dir.path().join("store/CURRENT")).unwrap(),pointer);
}

#[test]
fn cold_historical_serialization_genuine_four_epochs() {
    let fixture=ordinary_prefix_history_fixture(OrdinaryPrefixHistory::ThreeZero);
    let (a,b)=pair();let (a,b)=evolved(&a,&b,"ordinary-prefix-evolution");
    let (a,b)=evolved(&a,&b,"cold-serializer-fourth-producer");
    let layer=fixture.current.owned_scope().unwrap().layers.keys().next().unwrap().clone();
    let before=fixture.store.load().unwrap();
    let (prepared,report)=engine(&fixture.store).prepare_owned_evolution(&fixture.store,&a,&b,
        &sources(&a,&b),&layer,"cold-serializer-fourth",ProofBudget::default(),cancel()).unwrap();
    assert_eq!(report.disposition,CheckDisposition::Ready);
    let change=engine(&fixture.store).prepare_owned_implementation_evolution(&fixture.store,prepared,
        "cold-serializer-fourth").unwrap();
    assert_eq!(fixture.store.load().unwrap(),before);
    let adopted=engine(&fixture.store).adopt(&fixture.store,&change).unwrap();
    assert_eq!(adopted.data,before.data);assert_eq!(adopted.decisions,before.decisions);
    assert_eq!(adopted.owned_scope().unwrap().adoptions.len(),4);
    add(&fixture.store,"cold-serializer-new-add","cold-serializer-new-job");
    job_action(&fixture.store,"cold-serializer-new-complete","complete","cold-serializer-new-job");
    let current=fixture.store.load().unwrap();
    assert_eq!(current.data.events.len(),adopted.data.events.len()+2);
    assert_eq!(current.data.events.last().unwrap().operation_id,"cold-serializer-new-complete");
    let pointer=std::fs::read(fixture.dir.path().join("store/CURRENT")).unwrap();
    current.assert_cold_historical_serialization_for_test();
    assert_eq!(fixture.store.load().unwrap(),current);
    assert_eq!(std::fs::read(fixture.dir.path().join("store/CURRENT")).unwrap(),pointer);
    drop(fixture.store);
    let reopened=product_backup::open_verified(&fixture.dir.path().join("store"),None).unwrap().store;
    assert_eq!(reopened.load().unwrap(),current);
    assert_eq!(std::fs::read(fixture.dir.path().join("store/CURRENT")).unwrap(),pointer);
}

#[test]
fn locked_current_exact_read_preserves_strict_changed_and_corrupt_object_rejections() {
    let (dir, store, _, _) = archive_policy_small_basis();
    let root = dir.path().join("store");
    let initial_pointer = std::fs::read(root.join("CURRENT")).unwrap();
    add(&store, "locked-current-comparator-marker", "comparator marker");
    let latest = store.load().unwrap();
    let latest_pointer = std::fs::read(root.join("CURRENT")).unwrap();
    let pointer_path = root.join("CURRENT");
    let raw_pointer: serde_json::Value = serde_json::from_slice(&latest_pointer).unwrap();
    let object = root.join(format!("object-{}.json", raw_pointer["object"].as_str().unwrap()));
    let raw = std::fs::read(&object).unwrap();
    store.with_locked_current_for_test(|locked, expected| {
        assert_eq!(*expected, latest);
        let initial_stats = store.validation_cache_stats();
        assert!(locked.matches(&store, expected).unwrap());
        assert_eq!(store.validation_cache_stats(), initial_stats, "exact fast path doesn't alter cache");
        let mut equivalent = raw.clone();
        equivalent.push(b' ');
        std::fs::write(&object, &equivalent).unwrap();
        assert!(locked.matches(&store, expected).unwrap());
        assert_eq!(store.validation_cache_stats().1, initial_stats.1 + 1,
            "semantically equal but nonidentical bytes take the original strict path");
        for invalid in [b"{".as_slice(), b"{\"revision\":0,\"revision\":0}".as_slice()] {
            std::fs::write(&object, invalid).unwrap();
            let observed = format!("{:?}", locked.matches(&store, expected).unwrap_err());
            assert_eq!(observed, format!("{:?}", store.load().unwrap_err()));
        }
        std::fs::write(&object, &raw).unwrap();
        let after_corruption = store.validation_cache_stats();
        assert!(locked.matches(&store, expected).unwrap());
        assert_eq!(store.validation_cache_stats().1, after_corruption.1 + 1,
            "restored original bytes must fully revalidate after cache was cleared");
        for (key, invalid) in [
            ("version", serde_json::json!(999)),
            ("magic", serde_json::json!("wrong")),
            ("revision", serde_json::json!(99999)),
            ("project_id", serde_json::json!("wrong-project")),
        ] {
            let mut changed = raw_pointer.clone();
            changed[key] = invalid;
            std::fs::write(&pointer_path, serde_json::to_vec(&changed).unwrap()).unwrap();
            let observed = format!("{:?}", locked.matches(&store, expected).unwrap_err());
            assert_eq!(observed, format!("{:?}", store.load().unwrap_err()));
        }
        std::fs::write(&pointer_path, &initial_pointer).unwrap();
        assert!(!locked.matches(&store, expected).unwrap());
        assert_ne!(store.load().unwrap(), *expected, "different valid snapshot remains visible");
        std::fs::write(&pointer_path, &latest_pointer).unwrap();
        assert!(locked.matches(&store, expected).unwrap());
    });
    assert_eq!(std::fs::read(pointer_path).unwrap(), latest_pointer);
    assert_eq!(std::fs::read(object).unwrap(), raw);
    assert_eq!(store.load().unwrap(), latest);
}

#[test]
fn retained_target_proof_preserves_real_history_errors_and_remaining_steps() {
    let (dir, store, a, b) = archive_policy_small_basis();
    let snapshot = archive_policy_adopt_small(&store, &a, &b, false);
    let current_path = dir.path().join("store/CURRENT");
    let pointer = std::fs::read(&current_path).unwrap();
    let decision = snapshot.decisions.decisions.iter()
        .find(|d| d.status == DecisionStatus::Active).unwrap();
    let archive = product_decisions::IntentArchive::new(store.clone());
    let scenes = archive.accepted_scenes(decision).unwrap();
    let (token, parts_mints) = with_retained_scene_mints_for_test(||
        product_store::scope::RetainedScene::from_verified_archive_parts(
            &snapshot, decision, &scenes[0], &decision.witness,
        ).unwrap());
    assert_retained_scene_mints(&parts_mints, RetainedSceneMintKind::Parts, 1);
    product_store::scope::assert_checked_retained_target_parity_for_test(&snapshot, &token).unwrap();

    let root = dir.path().join("store");
    let raw_pointer: serde_json::Value = serde_json::from_slice(&pointer).unwrap();
    let object = root.join(format!("object-{}.json", raw_pointer["object"].as_str().unwrap()));
    let raw_object = std::fs::read(&object).unwrap();
    let witness = root.join(format!("extension-{}.json", decision.witness.as_str()));
    let raw_witness = std::fs::read(&witness).unwrap();
    let cold = ProductStore::open(&root).unwrap();
    let cold_snapshot = cold.load().unwrap();
    assert_eq!(cold_snapshot, snapshot);
    let cold_decision = cold_snapshot.decisions.decisions.iter().find(|d| d.id == decision.id).unwrap();
    assert_eq!(cold_decision, decision);
    let cold_archive = product_decisions::IntentArchive::new(cold.clone());
    let cold_scenes = cold_archive.accepted_scenes(cold_decision).unwrap();
    assert_eq!(cold_scenes, scenes);
    let (fallback, fallback_mints) = with_retained_scene_mints_for_test(||
        cold_archive.retained_scene(&cold_snapshot, cold_decision, &cold_scenes[0]).unwrap());
    assert_retained_scene_mints(&fallback_mints, RetainedSceneMintKind::Fallback, 1);
    assert_eq!(parts_mints[0].shape, fallback_mints[0].shape);
    assert_eq!(parts_mints[0].current_shape, fallback_mints[0].current_shape);
    let context = ScopedExecutionContext::committed(&snapshot).unwrap();
    let cold_context = ScopedExecutionContext::committed(&cold_snapshot).unwrap();
    let target = snapshot.program().unwrap();
    let graph = &snapshot.decisions;
    let left_cancel = cancel();
    let right_cancel = cancel();
    let (left, left_admission) = context.project_retained_scene(&token, target, graph, left_cancel.clone()).unwrap();
    let (right, right_admission) = cold_context.project_retained_scene(&fallback, target, graph, right_cancel.clone()).unwrap();
    assert_eq!(left, right);
    let (left_run, _) = product_decisions::execute_admitted(
        &product_runtime::LocalRuntime::with_cancellation(left_cancel), target, &left, graph,
        RuntimeLimits::default(), "retained-borrow-parity", Some(left_admission.as_ref()),
    ).unwrap();
    let (right_run, _) = product_decisions::execute_admitted(
        &product_runtime::LocalRuntime::with_cancellation(right_cancel), target, &right, graph,
        RuntimeLimits::default(), "retained-borrow-parity", Some(right_admission.as_ref()),
    ).unwrap();
    assert_eq!(left_run, right_run);
    assert_eq!(left_run.origin, ExecutionOrigin::ProductionRuntime);
    assert_eq!(left_run.state, EvidenceState::Observed);
    assert!(!left_run.trace.is_empty() && !left_run.observations.is_empty());
    assert!(left_run.errors.is_empty() && left_run.uncovered.is_empty());
    assert_eq!(std::fs::read(current_path).unwrap(), pointer);
    assert_eq!(std::fs::read(object).unwrap(), raw_object);
    assert_eq!(std::fs::read(witness).unwrap(), raw_witness);
    assert_eq!(store.load().unwrap(), snapshot);
    assert_eq!(ProductStore::open(&root).unwrap().load().unwrap(), snapshot);
}

#[test]
fn actual_locked_retained_boundaries_refuse_changed_fixture_and_retry() {
    use product_store::StoreError;
    use std::{cell::RefCell, rc::Rc};
    let (dir, store, a, b) = archive_policy_small_basis();
    let path = dir.path().join("store");
    let pointer = path.join("CURRENT");
    let previous = std::fs::read(&pointer).unwrap();
    let previous_snapshot = ProductStore::open(&path).unwrap().load().unwrap();
    let current = archive_policy_adopt_small(&store, &a, &b, false);
    let committed = std::fs::read(&pointer).unwrap();
    assert_ne!(previous, committed);
    assert!(previous_snapshot.revision < current.revision);
    let decision = current.decisions.decisions.iter()
        .find(|d| d.status == DecisionStatus::Active).unwrap();
    let witness = path.join(format!("extension-{}.json", decision.witness.as_str()));
    let accepted = std::fs::read(&witness).unwrap();
    let runner = engine(&store);
    use RetainedSnapshotBorrowStage::{Entry, BeforeCurrent as BorrowBefore, AfterCurrent as BorrowAfter};
    let ((baseline, observations), mints) = with_retained_scene_mints_for_test(|| with_retained_snapshot_borrows_for_test(||
        runner.run_one_locked_retained_scene_for_test(&store, &current, decision).unwrap()));
    assert_retained_scene_mints(&mints, RetainedSceneMintKind::Parts, 1);
    assert_single_retained_snapshot_borrow(&observations, &current, &[Entry, BorrowBefore, BorrowAfter]);
    assert_eq!(baseline.state, EvidenceState::Observed);
    assert_eq!(baseline.origin, ExecutionOrigin::ProductionRuntime);
    assert!(!baseline.trace.is_empty() && !baseline.observations.is_empty());
    assert!(baseline.errors.is_empty() && baseline.uncovered.is_empty());
    let unchanged = || {
        assert_eq!(std::fs::read(&pointer).unwrap(), committed);
        assert_eq!(std::fs::read(&witness).unwrap(), accepted);
        assert_eq!(ProductStore::open(&path).unwrap().load().unwrap(), current);
    };
    for boundary in [
        LockedRetainedBoundaryForTest::WitnessRead,
        LockedRetainedBoundaryForTest::BeforeCurrent,
        LockedRetainedBoundaryForTest::AfterCurrent,
    ] {
        let observed = Rc::new(RefCell::new(Vec::new()));
        let hit = observed.clone();
        let actual_file = if boundary == LockedRetainedBoundaryForTest::WitnessRead {
            witness.clone()
        } else { pointer.clone() };
        let altered = if boundary == LockedRetainedBoundaryForTest::WitnessRead {
            b"{}".to_vec()
        } else { previous.clone() };
        let original = if boundary == LockedRetainedBoundaryForTest::WitnessRead {
            &accepted
        } else { &committed };
        let restore = actual_file.clone();
        let ((error, observations), mints) = with_retained_scene_mints_for_test(|| with_retained_snapshot_borrows_for_test(|| with_locked_retained_boundary_hook_for_test(
            move |point| {
                let mut phases = hit.borrow_mut();
                assert!(!phases.contains(&point), "one authentic replay reaches each phase at most once");
                phases.push(point);
                if point == boundary {
                    std::fs::write(&actual_file, &altered).unwrap();
                }
            },
            || runner.run_one_locked_retained_scene_for_test(&store, &current, decision).unwrap_err(),
        )));
        use LockedRetainedBoundaryForTest::*;
        // Witness refusal prevents minting. Current-boundary refusals occur
        // after the valid mint; a mint is not a successful scene replay.
        assert_retained_scene_mints(&mints, RetainedSceneMintKind::Parts,
            usize::from(boundary != WitnessRead));
        let borrow_stages: &[RetainedSnapshotBorrowStage] = match boundary {
            WitnessRead => &[Entry],
            BeforeCurrent => &[Entry, BorrowBefore],
            AfterCurrent => &[Entry, BorrowBefore, BorrowAfter],
            ObservedReplay => unreachable!("not an injected comparison boundary"),
        };
        assert_single_retained_snapshot_borrow(&observations, &current, borrow_stages);
        let wanted: &[LockedRetainedBoundaryForTest] = match boundary {
            WitnessRead => &[WitnessRead],
            BeforeCurrent => &[WitnessRead, BeforeCurrent],
            AfterCurrent => &[WitnessRead, BeforeCurrent, ObservedReplay, AfterCurrent],
            ObservedReplay => unreachable!("not an injected comparison boundary"),
        };
        assert_eq!(observed.borrow().as_slice(), wanted);
        assert_eq!(std::fs::read(&pointer).unwrap().as_slice(),
            (if boundary == LockedRetainedBoundaryForTest::WitnessRead { &committed } else { &previous }).as_slice(),
            "real path must not publish over the injected fixture state");
        std::fs::write(&restore, original).unwrap();
        match boundary {
            LockedRetainedBoundaryForTest::WitnessRead => assert!(matches!(error,
                DecisionError::Store(StoreError::Corrupt(ref reason)) if reason == "intention object checksum mismatch"), "{error:?}"),
            LockedRetainedBoundaryForTest::BeforeCurrent => assert!(matches!(error,
                DecisionError::Invalid(ref reason) if reason == "retained scene snapshot changed"), "{error:?}"),
            LockedRetainedBoundaryForTest::AfterCurrent => assert!(matches!(error,
                DecisionError::Invalid(ref reason) if reason == "saved work changed during retained scene replay"), "{error:?}"),
            LockedRetainedBoundaryForTest::ObservedReplay => unreachable!(),
        }
        unchanged();
        let ((retry, observations), mints) = with_retained_scene_mints_for_test(|| with_retained_snapshot_borrows_for_test(||
            runner.run_one_locked_retained_scene_for_test(&store, &current, decision).unwrap()));
        assert_retained_scene_mints(&mints, RetainedSceneMintKind::Parts, 1);
        assert_single_retained_snapshot_borrow(&observations, &current, &[Entry, BorrowBefore, BorrowAfter]);
        assert_eq!(retry, baseline, "restoring the real archive/pointer exactly reproduces observed replay evidence");
        unchanged();
    }
}

#[test]
fn owned_registry_epoch_vector_real_cold_warm_and_pending(){
    use product_alloc::{AllocationContext,AllocationFailureKind,AllocationSite,with_arena_growths_for_test};
    use product_store::{PointerCodecFailure,StoreError};
    // Actual paired current/target acceptance before any adoption: prepared
    // execution includes a recipe but cannot mint an adopted producer epoch.
    let (pending_dir,pending_store,a,b)=archive_policy_small_basis();
    let before=pending_store.load().unwrap();
    let prepared=prepare_with_operation(&pending_store,&a,&b,"epoch-pending");
    prepared.assert_prepared_epoch_inventory_for_test(&before);
    let e=engine(&pending_store);
    let spec=scenario(&pending_store,"epoch-paired",vec![]);
    let scenes=vec![
        e.accept_owned_current_scene(&pending_store,&prepared,&spec,Disclosure::Synthetic).unwrap(),
        e.accept_owned_scene(&pending_store,&prepared,&spec,Disclosure::Synthetic).unwrap(),
    ];
    let choice=Choice{id:"epoch-pending".into(),request:"Synthetic operator business choice, separate from lifecycle meaning".into(),rationale:None,scope:prepared.scope(),outcome:DecisionOutcome::Deferred,obligations:vec![],binding:IntentionBinding::ObservedOutcome};
    let change=e.prepare_owned_rehearsed_choice(&pending_store,prepared,choice,scenes,&[],"epoch-record").unwrap();
    let pending=e.adopt(&pending_store,&change).unwrap();
    assert_eq!(pending.owned_scope().unwrap().adoptions.len(),0);
    assert!(!pending.owned_scope().unwrap().rehearsals.is_empty());
    pending.assert_epoch_vector_canonical_and_fallback_for_test();
    assert_eq!(ProductStore::open(pending_dir.path().join("store")).unwrap().load().unwrap(),pending);

    // Separate actual committed multi-epoch history; baseline and applied
    // event use ordinary native store paths, not fixture-generated registry.
    let (dir,store,a,b)=archive_policy_small_basis();
    let initial=archive_policy_adopt_small(&store,&a,&b,false);
    let layer=initial.owned_scope().unwrap().layers.keys().next().unwrap().clone();
    let (next_a,next_b)=evolved(&a,&b,"epoch-warm-evolution");
    let (prepared,report)=engine(&store).prepare_owned_evolution(&store,&next_a,&next_b,&sources(&next_a,&next_b),&layer,"epoch-warm-evolution",ProofBudget::default(),cancel()).unwrap();
    assert_eq!(report.disposition,CheckDisposition::Ready);
    let change=engine(&store).prepare_owned_implementation_evolution(&store,prepared,"epoch-warm-evolution").unwrap();
    let expected=engine(&store).adopt(&store,&change).unwrap();
    assert_eq!(expected.owned_scope().unwrap().adoptions.len(),2);
    expected.assert_epoch_vector_canonical_and_fallback_for_test();
    let root=dir.path().join("store");
    let physical=|root:&std::path::Path|std::fs::read_dir(root).unwrap().map(|e|e.unwrap()).filter_map(|e|{
        let name=e.file_name().into_string().unwrap();
        if name==".write.lock"{return None;}
        assert!(e.file_type().unwrap().is_file());
        Some((name,std::fs::read(e.path()).unwrap()))
    }).collect::<std::collections::BTreeMap<_,_>>();
    let saved=physical(&root);
    let load=|cx:&mut AllocationContext|{
        let (mut history,mut json,mut owner,mut heterogeneous,mut proof,mut recipe,mut initialization)=(AllocationContext::new(),AllocationContext::new(),AllocationContext::new(),AllocationContext::new(),AllocationContext::new(),AllocationContext::new(),AllocationContext::new());
        let handle=ProductStore::open(&root).unwrap();
        let (result,trace)=with_arena_growths_for_test(cx,|cx|handle.load_with_epoch_allocation_contexts(&mut history,&mut json,&mut owner,&mut heterogeneous,&mut proof,&mut recipe,&mut initialization,cx));
        (result,trace,[history.growth_requests(),json.growth_requests(),owner.growth_requests(),heterogeneous.growth_requests(),proof.growth_requests(),recipe.growth_requests(),initialization.growth_requests()])
    };
    let mut baseline=AllocationContext::new();
    let (result,trace,old)=load(&mut baseline);
    assert_eq!(result.unwrap(),expected);
    assert!(trace.is_empty()&&baseline.growth_requests()==0&&baseline.first_failure().is_none());
    let mut armed=AllocationContext::fail_nth_growth(std::num::NonZeroUsize::new(1).unwrap(),true);
    let (result,trace,retry_old)=load(&mut armed);
    assert_eq!(result.unwrap(),expected);
    assert_eq!(retry_old,old);
    assert!(old.iter().all(|count|*count>0));
    assert!(trace.is_empty()&&armed.growth_requests()==0&&armed.first_failure().is_none());
    assert_eq!(physical(&root),saved);
    let fork=||{
        let fork=tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
        let path=fork.path().join("store");
        std::fs::create_dir(&path).unwrap();
        for (name,bytes) in &saved{std::fs::write(path.join(name),bytes).unwrap();}
        let handle=ProductStore::open(&path).unwrap();
        assert_eq!(handle.load().unwrap(),expected);
        assert_eq!(physical(&path),saved);
        (fork,handle)
    };
    let input=invoke("add",[("title".into(),value("epoch vector append"))].into());
    let operation="epoch-vector-warm-apply";
    let apply=|handle:&ProductStore,cx:&mut AllocationContext|{
        let (mut proof,mut recipe,mut initialization)=(AllocationContext::new(),AllocationContext::new(),AllocationContext::new());
        let (result,trace)=with_arena_growths_for_test(cx,|cx|handle.apply_with_epoch_allocations_for_test(expected.revision,operation,&input,RuntimeLimits::default(),&mut proof,&mut recipe,&mut initialization,cx));
        (result,trace,[proof.growth_requests(),recipe.growth_requests(),initialization.growth_requests()])
    };
    let (_control,handle)=fork();
    let mut baseline=AllocationContext::new();
    let (result,trace,old_warm)=apply(&handle,&mut baseline);
    let committed=result.unwrap();
    assert!(old_warm.iter().all(|count|*count>0));
    assert_eq!(committed.revision,expected.revision+1);
    assert_eq!(committed.data.events.len(),expected.data.events.len()+1);
    assert_eq!(committed.owned_scope().unwrap(),expected.owned_scope().unwrap());
    assert_eq!(trace.len(),3,"real warm clone, not full reconstruction fallback");
    assert_eq!((trace[0].stage,trace[0].site,trace[0].bytes),("epoch-clone-backing",AllocationSite::Vector,64));
    assert!(trace[1..].iter().all(|m|m.stage=="epoch-clone-digest"&&m.site==AllocationSite::String&&m.bytes==64));
    for (i,m) in trace.iter().enumerate(){
        for sticky in [false,true]{
            let (dir,handle)=fork();
            let path=dir.path().join("store");
            let mut fault=AllocationContext::fail_nth_growth(std::num::NonZeroUsize::new(m.ordinal).unwrap(),sticky);
            let (result,actual,_)=apply(&handle,&mut fault);
            let failure=match result{Err(StoreError::PointerCodec(PointerCodecFailure::Allocation(f)))=>f,other=>panic!("warm epoch clone refusal: {other:?}")};
            assert_eq!((failure.kind,failure.site,failure.requested_bytes),(AllocationFailureKind::Injected,m.site,Some(m.bytes)));
            assert_eq!(fault.first_failure(),Some(failure));
            assert_eq!(fault.growth_requests(),m.ordinal);
            assert_eq!(actual.len(),i+1);
            assert_eq!(&actual[..i],&trace[..i]);
            assert_eq!((actual[i].ordinal,actual[i].stage,actual[i].site,actual[i].bytes,actual[i].succeeded),(m.ordinal,m.stage,m.site,m.bytes,false));
            assert_eq!(physical(&path),saved);
            assert_eq!(handle.load().unwrap(),expected);
            assert!(!handle.load().unwrap().operations.contains_key(operation));
            let mut fresh=AllocationContext::new();
            let retry=if sticky{&mut fresh}else{&mut fault};
            let offset=retry.growth_requests();
            let (result,relative,old_retry)=apply(&handle,retry);
            assert_eq!(result.unwrap(),committed);
            assert_eq!(old_retry,old_warm);
            assert_eq!(relative.len(),trace.len());
            for (a,b) in relative.iter().zip(&trace){assert_eq!((a.ordinal-offset,a.stage,a.site,a.bytes,a.succeeded),(b.ordinal,b.stage,b.site,b.bytes,b.succeeded));}
            assert_eq!(ProductStore::open(&path).unwrap().load().unwrap(),committed);
            let after=physical(&path);
            let before=(retry.growth_requests(),retry.first_failure());
            let (result,seen,other)=apply(&handle,retry);
            assert_eq!(result.unwrap(),committed);
            assert_eq!(other,[0,0,0]);
            assert!(seen.is_empty());
            assert_eq!((retry.growth_requests(),retry.first_failure()),before);
            assert_eq!(physical(&path),after);
        }
    }
    assert_eq!(physical(&root),saved);
    eprintln!("P5_EPOCH_COLD_WARM pending_no_epoch=true cold_owner_zero=true old={old:?} warm={trace:?} old_warm={old_warm:?} exact_retry=true");
}
