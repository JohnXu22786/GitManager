//! Actual durable writer allocation refusals on the original verified change.
use crate::product_alloc::{observe_writer_growths_for_test, AllocationContext, AllocationFailure, AllocationFailureKind, AllocationSite};
use crate::product_decisions::{DecisionEngine, DecisionError, VerifiedChange};
use crate::product_contract::{CompatibilityReport, DecisionStatus, Digest, Id, RecordRef, SemanticKey, Type};
use crate::product_runtime::LocalRuntime;
use crate::product_store::{scope::{OwnedAdoptionV2, OwnedCompositionV2,
    OwnedImplementationCorrespondenceV2, OwnedSpanEdit, OwnedSpanEndpoint, OwnedStatementKind},
    PointerCodecFailure, ProductStore, ProjectSnapshot, StoreError};
use std::{ffi::OsString, mem::size_of, num::NonZeroUsize, path::Path};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum WriterControls { None, Legacy, Structural }

fn inventory(path: &Path) -> Vec<OsString> {
    let mut files: Vec<_> = std::fs::read_dir(path).unwrap()
        .map(|entry| entry.unwrap().file_name())
        .filter(|name| name.to_str().is_some_and(|name|
            name.starts_with("object-") || name.starts_with("extension-")))
        .collect();
    files.sort();
    files
}

#[derive(Clone, Debug)]
struct ExpectedGrowth {
    label: String,
    site: AllocationSite,
    bytes: usize,
}
impl ExpectedGrowth {
    fn failure(&self) -> AllocationFailure {
        AllocationFailure {
            kind: AllocationFailureKind::Injected,
            site: self.site,
            requested_bytes: Some(self.bytes),
        }
    }
    fn request(&self) -> (AllocationSite, usize) { (self.site, self.bytes) }
}
struct WriterShape {
    fixed: Vec<ExpectedGrowth>,
    // The candidate retains its real vector capacity; an append to a
    // nonempty copied vector may avoid growth if the allocator supplied spare
    // capacity. A first append to an empty vector must grow.
    append: Option<(ExpectedGrowth, bool)>,
}
fn string(shape: &mut Vec<ExpectedGrowth>, label: String, bytes: usize) {
    if bytes != 0 { shape.push(ExpectedGrowth { label, site: AllocationSite::String, bytes }); }
}
fn vector<T>(shape: &mut Vec<ExpectedGrowth>, label: String, count: usize) {
    if count != 0 { shape.push(ExpectedGrowth { label, site: AllocationSite::Vector, bytes: count * size_of::<T>() }); }
}
fn compatibility_shape(shape: &mut Vec<ExpectedGrowth>, prefix: &str, report: &CompatibilityReport) {
    string(shape, format!("{prefix}.current_data"), report.current_data.as_str().len());
    string(shape, format!("{prefix}.target_program"), report.target_program.as_str().len());
    vector::<RecordRef>(shape, format!("{prefix}.records.vector"), report.retained_records.len());
    for record in &report.retained_records {
        string(shape, format!("{prefix}.records.entity"), record.entity.len());
        string(shape, format!("{prefix}.records.id"), record.record.len());
    }
    vector::<Id>(shape, format!("{prefix}.events.vector"), report.retained_events.len());
    for id in &report.retained_events { string(shape, format!("{prefix}.events.id"), id.len()); }
    vector::<SemanticKey>(shape, format!("{prefix}.fields.vector"), report.retained_fields.len());
    for field in &report.retained_fields {
        if let Some(entity) = &field.entity { string(shape, format!("{prefix}.fields.entity"), entity.len()); }
        string(shape, format!("{prefix}.fields.id"), field.id.len());
    }
    vector::<String>(shape, format!("{prefix}.issues.vector"), report.issues.len());
    for issue in &report.issues { string(shape, format!("{prefix}.issues.string"), issue.len()); }
}
fn type_shape(shape: &mut Vec<ExpectedGrowth>, prefix: &str, value: &Type) {
    match value {
        Type::Reference { entity } => string(shape, format!("{prefix}.entity"), entity.len()),
        Type::List { item } | Type::Optional { item } => {
            type_shape(shape, &format!("{prefix}.item"), item);
            shape.push(ExpectedGrowth { label: format!("{prefix}.box"), site: AllocationSite::Box,
                bytes: size_of::<Type>() });
        }
        Type::Boolean | Type::Integer | Type::Text | Type::Date => {}
    }
}
fn endpoint_shape(shape: &mut Vec<ExpectedGrowth>, prefix: &str, endpoint: &OwnedSpanEndpoint) {
    string(shape, format!("{prefix}.source"), endpoint.source.as_str().len());
    string(shape, format!("{prefix}.action"), endpoint.action.len());
    vector::<usize>(shape, format!("{prefix}.list_path"), endpoint.list_path.len());
    vector::<OwnedStatementKind>(shape, format!("{prefix}.kinds"), endpoint.kinds.len());
    string(shape, format!("{prefix}.digest"), endpoint.digest.as_str().len());
    if let Some(id) = &endpoint.previous { string(shape, format!("{prefix}.previous"), id.as_str().len()); }
    if let Some(id) = &endpoint.next { string(shape, format!("{prefix}.next"), id.as_str().len()); }
    if let Some(root) = &endpoint.root {
        string(shape, format!("{prefix}.root.name"), root.name.len());
        type_shape(shape, &format!("{prefix}.root.type"), &root.value_type);
    }
}
fn manifest_shape(shape: &mut Vec<ExpectedGrowth>, manifest: &OwnedCompositionV2) {
    string(shape, "manifest.business".into(), manifest.business.as_str().len());
    vector::<Digest>(shape, "manifest.layers.vector".into(), manifest.layers.len());
    for id in &manifest.layers { string(shape, "manifest.layers.id".into(), id.as_str().len()); }
    if let Some(id) = &manifest.previous { string(shape, "manifest.previous".into(), id.as_str().len()); }
    string(shape, "manifest.operation".into(), manifest.operation.len());
    string(shape, "manifest.runtime".into(), manifest.runtime.len());
    string(shape, "manifest.driver".into(), manifest.driver.len());
    string(shape, "manifest.output".into(), manifest.output.as_str().len());
    vector::<OwnedImplementationCorrespondenceV2>(shape, "manifest.correspondences.vector".into(), manifest.correspondences.len());
    for c in &manifest.correspondences {
        string(shape, "manifest.correspondence.source".into(), c.source.as_str().len());
        string(shape, "manifest.correspondence.target".into(), c.target.as_str().len());
        string(shape, "manifest.request.before".into(), c.sources.before.as_str().len());
        string(shape, "manifest.request.after".into(), c.sources.after.as_str().len());
        string(shape, "manifest.request.root_entity".into(), c.sources.root_entity.len());
        vector::<OwnedSpanEdit>(shape, "manifest.request.edits.vector".into(), c.sources.edits.len());
        for edit in &c.sources.edits {
            string(shape, "manifest.edit.id".into(), edit.id.len());
            endpoint_shape(shape, "manifest.edit.before", &edit.before);
            endpoint_shape(shape, "manifest.edit.after", &edit.after);
        }
    }
}
fn original_adoptions(snapshot: &ProjectSnapshot) -> &[OwnedAdoptionV2] {
    snapshot.owned_scope().map(|s| s.adoptions.as_slice()).unwrap_or(&[])
}
fn expected_writer_shape(original: &ProjectSnapshot, change: &VerifiedChange) -> WriterShape {
    let mut fixed = Vec::new();
    string(&mut fixed, "magic".into(), original.magic.len());
    string(&mut fixed, "active".into(), original.active_revision.as_str().len());
    let retained = original_adoptions(original);
    vector::<OwnedAdoptionV2>(&mut fixed, "retained.adoptions.vector".into(), retained.len());
    for (index, receipt) in retained.iter().enumerate() {
        let prefix = format!("retained.{index}");
        vector::<Id>(&mut fixed, format!("{prefix}.decisions.vector"), receipt.decisions.len());
        for id in &receipt.decisions { string(&mut fixed, format!("{prefix}.decisions.id"), id.len()); }
        string(&mut fixed, format!("{prefix}.plan"), receipt.plan.as_str().len());
        string(&mut fixed, format!("{prefix}.composition"), receipt.composition.as_str().len());
        if let Some(id) = &receipt.initialization {
            string(&mut fixed, format!("{prefix}.initialization"), id.as_str().len());
        }
        compatibility_shape(&mut fixed, &format!("{prefix}.compat"), &receipt.initialized_compatibility);
    }
    let manifest = change.writer_manifest_for_test().expect("actual owned writer manifest");
    manifest_shape(&mut fixed, manifest);
    let append = change.writer_adoption_inputs_for_test().map(|(report, graph, initial)| {
        if initial {
            let ids: Vec<_> = graph.decisions.iter().filter(|d| d.status == DecisionStatus::Active
                && !original.decisions.decisions.iter().any(|old| old.id == d.id)).collect();
            // This actual named fixture has exactly one newly active decision;
            // do not assume a growth pattern for an arbitrary repeated push.
            assert_eq!(ids.len(), 1);
            string(&mut fixed, "new.decisions.id".into(), ids[0].id.len());
            vector::<Id>(&mut fixed, "new.decisions.vector".into(), 1);
        }
        compatibility_shape(&mut fixed, "new.compat", report);
        (ExpectedGrowth {
            label: "new.adoptions.append".into(), site: AllocationSite::Vector,
            bytes: (retained.len() + 1) * size_of::<OwnedAdoptionV2>(),
        }, retained.is_empty())
    });
    WriterShape { fixed, append }
}
impl WriterShape {
    fn expected(&self, ordinal: usize) -> &ExpectedGrowth {
        if ordinal <= self.fixed.len() { &self.fixed[ordinal - 1] }
        else {
            assert_eq!(ordinal, self.fixed.len() + 1);
            let (append, required) = self.append.as_ref().unwrap();
            assert!(*required, "do not inject an optional capacity growth");
            append
        }
    }
    fn find(&self, label: &str) -> usize {
        if let Some(index) = self.fixed.iter().position(|growth| growth.label == label) { index + 1 }
        else {
            let (append, required) = self.append.as_ref().unwrap();
            assert_eq!(append.label, label);
            assert!(*required, "only a guaranteed first append is an injection target");
            self.fixed.len() + 1
        }
    }
    fn assert_trace(&self, trace: &[(AllocationSite, usize)]) -> Vec<ExpectedGrowth> {
        let mut expected = self.fixed.clone();
        if let Some((append, required)) = &self.append {
            if *required || trace.len() == expected.len() + 1 { expected.push(append.clone()); }
        }
        assert_eq!(trace, expected.iter().map(ExpectedGrowth::request).collect::<Vec<_>>());
        expected
    }
}

fn assert_receipts(original: &ProjectSnapshot, committed: &ProjectSnapshot, change: &VerifiedChange) {
    let retained = original_adoptions(original);
    let actual = &committed.owned_scope().unwrap().adoptions;
    assert_eq!(&actual[..retained.len()], retained);
    if let Some((report, graph, initial)) = change.writer_adoption_inputs_for_test() {
        assert_eq!(actual.len(), retained.len() + 1);
        let new = actual.last().unwrap();
        assert_eq!(&new.initialized_compatibility, report);
        let expected: Vec<_> = if initial { graph.decisions.iter().filter(|d| d.status == DecisionStatus::Active
            && !original.decisions.decisions.iter().any(|old| old.id == d.id)).map(|d| d.id.clone()).collect() }
            else { vec![] };
        assert_eq!(new.decisions, expected);
        assert_eq!(new.plan, change.plan().identity().unwrap());
        assert_eq!(new.revision, committed.revision);
        let state = committed.owned_scope().unwrap();
        assert!(state.compositions.contains_key(&new.composition));
        assert_eq!(new.initialization.is_some(), initial);
        if let Some(id) = &new.initialization {
            assert!(state.initializations.iter().any(|init| init.identity().unwrap() == *id));
        }
        eprintln!("WRITER_ADOPTION_RECEIPT retained={} new_decisions={} records={} events={} fields={} field_entities={} issues={} initialization={}",
            retained.len(), new.decisions.len(), report.retained_records.len(), report.retained_events.len(),
            report.retained_fields.len(), report.retained_fields.iter().filter(|f| f.entity.is_some()).count(),
            report.issues.len(), initial);
    } else {
        assert_eq!(actual.len(), retained.len());
    }
    let manifest = change.writer_manifest_for_test().unwrap();
    let state = committed.owned_scope().unwrap();
    let stored = if change.writer_adoption_inputs_for_test().is_some() {
        let receipt = actual.last().unwrap();
        state.compositions.get(&receipt.composition).unwrap()
    } else {
        let rehearsal = state.rehearsals.values().find(|r| r.recorded_by == change.plan().id).unwrap();
        &rehearsal.manifest
    };
    assert_eq!(stored, manifest);
    assert_eq!(stored.identity().unwrap(), manifest.identity().unwrap());
    let edits: Vec<_> = stored.correspondences.iter().flat_map(|c| c.sources.edits.iter()).collect();
    let endpoints: Vec<_> = edits.iter().flat_map(|edit| [&edit.before, &edit.after]).collect();
    eprintln!("WRITER_MANIFEST layers={} previous={} correspondences={} edits={} endpoints={} paths={} kinds={} previous_endpoints={} next_endpoints={} roots={} reference_roots={}",
        stored.layers.len(), stored.previous.is_some(), stored.correspondences.len(), edits.len(),
        endpoints.len(), endpoints.iter().filter(|e| !e.list_path.is_empty()).count(),
        endpoints.iter().filter(|e| !e.kinds.is_empty()).count(),
        endpoints.iter().filter(|e| e.previous.is_some()).count(),
        endpoints.iter().filter(|e| e.next.is_some()).count(),
        endpoints.iter().filter(|e| e.root.is_some()).count(),
        endpoints.iter().filter(|e| e.root.as_ref().is_some_and(|r| matches!(&r.value_type, Type::Reference { .. }))).count());
}

fn require_refusal(
    result: Result<ProjectSnapshot, DecisionError>, expected: AllocationFailure,
) {
    let Err(DecisionError::Store(StoreError::PointerCodec(PointerCodecFailure::Allocation(actual)))) = result
        else { panic!("actual durable writer must return typed allocation refusal"); };
    assert_eq!(actual, expected);
}

pub(crate) fn adopt_with_writer_allocation_controls(
    engine: &DecisionEngine<LocalRuntime>, store: &ProductStore,
    change: &VerifiedChange, path: &Path, ordinal: usize, route: &str,
) -> ProjectSnapshot {
    run_writer_allocation_controls(engine, store, change, path, Some(ordinal), route)
}

pub(crate) fn adopt_with_writer_adoption_controls(
    engine: &DecisionEngine<LocalRuntime>, store: &ProductStore,
    change: &VerifiedChange, path: &Path, route: &str,
) -> ProjectSnapshot {
    run_writer_allocation_controls(engine, store, change, path, None, route)
}

fn run_writer_allocation_controls(
    engine: &DecisionEngine<LocalRuntime>, store: &ProductStore,
    change: &VerifiedChange, path: &Path, legacy_ordinal: Option<usize>, route: &str,
) -> ProjectSnapshot {
    let original = store.load().unwrap();
    let shape = expected_writer_shape(&original, change);
    assert_eq!(original.magic.len(), 28);
    assert_eq!(original.active_revision.as_str().len(), 64);
    let pointer_path = path.join("CURRENT");
    let pointer = std::fs::read(&pointer_path).unwrap();
    let parsed: serde_json::Value = serde_json::from_slice(&pointer).unwrap();
    let object_path = path.join(format!("object-{}.json", parsed["object"].as_str().unwrap()));
    let object = std::fs::read(&object_path).unwrap();
    let before_inventory = inventory(path);
    let unchanged = || {
        assert_eq!(std::fs::read(&pointer_path).unwrap(), pointer);
        assert_eq!(std::fs::read(&object_path).unwrap(), object);
        assert_eq!(inventory(path), before_inventory);
        assert_eq!(store.load().unwrap(), original);
    };
    let selected: Vec<usize> = if let Some(ordinal) = legacy_ordinal {
        assert_eq!(shape.expected(ordinal).failure(), AllocationFailure {
            kind: AllocationFailureKind::Injected, site: AllocationSite::String,
            requested_bytes: Some(match ordinal { 1 => 28, 2 => 64, _ => panic!("writer allocation ordinal") }),
        });
        vec![ordinal]
    } else {
        let manifest = change.writer_manifest_for_test().unwrap();
        assert!(!manifest.layers.is_empty());
        if matches!(route, "evolution" | "withdrawal") {
            assert!(!manifest.correspondences.is_empty());
            assert!(manifest.correspondences.iter().all(|c| !c.sources.edits.is_empty()));
            assert!(manifest.previous.is_some());
        } else {
            assert!(manifest.correspondences.is_empty());
        }
        let labels: &[&str] = match route {
            "choice_record" => &["manifest.layers.vector", "manifest.operation"],
            "choice_activate" => &["new.decisions.vector", "new.compat.records.vector",
                "new.compat.records.id", "new.compat.fields.vector", "new.compat.fields.entity",
                "new.adoptions.append"],
            "evolution" => &["retained.adoptions.vector", "retained.0.decisions.vector",
                "retained.0.decisions.id", "retained.0.initialization", "retained.0.compat.records.vector",
                "manifest.correspondences.vector", "manifest.request.edits.vector",
                "manifest.edit.before.list_path", "manifest.edit.before.root.type.entity"],
            "withdrawal" => {
                let retained = original_adoptions(&original);
                assert_eq!(retained.len(), 2);
                assert!(retained[1].initialization.is_none() && retained[1].decisions.is_empty());
                &["retained.1.compat.fields.id", "manifest.request.before",
                    "manifest.edit.after.kinds", "manifest.edit.after.root.name",
                    "new.compat.events.vector", "new.compat.events.id"]
            }
            _ => panic!("unrecognized structural writer route"),
        };
        let mut ordinals: Vec<_> = labels.iter().map(|label| shape.find(label)).collect();
        ordinals.sort_unstable();
        ordinals.dedup();
        assert_eq!(ordinals.len(), labels.len());
        ordinals
    };
    let ordinal = *selected.last().unwrap();
    let failure = shape.expected(ordinal).failure();
    let mut sticky_growths = 0;
    for &index in &selected {
        let site = shape.expected(index);
        let mut sticky = AllocationContext::fail_nth_growth(NonZeroUsize::new(index).unwrap(), true);
        require_refusal(engine.adopt_with_writer_allocations_for_test(store, change, &mut sticky), site.failure());
        assert_eq!(sticky.growth_requests(), index);
        assert_eq!(sticky.first_failure(), Some(site.failure()));
        unchanged();
        assert_eq!(ProductStore::open(path).unwrap().load().unwrap(), original);
        eprintln!("WRITER_ADOPTION_REFUSAL route={route} ordinal={index} label={} site={:?} bytes={}", site.label, site.site, site.bytes);
        if index == ordinal {
            require_refusal(engine.adopt_with_writer_allocations_for_test(store, change, &mut sticky),
                shape.expected(1).failure());
            assert_eq!(sticky.growth_requests(), ordinal + 1);
            assert_eq!(sticky.first_failure(), Some(failure));
            unchanged();
            assert_eq!(ProductStore::open(path).unwrap().load().unwrap(), original);
            sticky_growths = sticky.growth_requests();
        }
    }
    let mut nonsticky = AllocationContext::fail_nth_growth(NonZeroUsize::new(ordinal).unwrap(), false);
    require_refusal(engine.adopt_with_writer_allocations_for_test(store, change, &mut nonsticky), failure);
    assert_eq!(nonsticky.growth_requests(), ordinal);
    assert_eq!(nonsticky.first_failure(), Some(failure));
    unchanged();

    // Same actual handle/request, same nonsticky caller after a real refusal.
    // The independent expected shape is compared to the entire actual success
    // trace, including a conditional final append if there was no spare capacity.
    let (committed, trace) = observe_writer_growths_for_test(&mut nonsticky, |cx|
        engine.adopt_with_writer_allocations_for_test(store, change, cx));
    let committed = committed.unwrap();
    let expected = shape.assert_trace(&trace);
    assert_eq!(committed.revision, original.revision + 1);
    assert_eq!(nonsticky.growth_requests(), ordinal + expected.len());
    assert_eq!(nonsticky.first_failure(), Some(failure));
    assert_receipts(&original, &committed, change);
    eprintln!("WRITER_ADOPTION_TRACE route={route} success_growths={} reaches={:?}", expected.len(), expected);
    assert_ne!(std::fs::read(&pointer_path).unwrap(), pointer);
    assert_eq!(store.load().unwrap(), committed);
    assert_eq!(ProductStore::open(path).unwrap().load().unwrap(), committed);
    let committed_pointer = std::fs::read(&pointer_path).unwrap();
    let parsed: serde_json::Value = serde_json::from_slice(&committed_pointer).unwrap();
    let committed_object_path = path.join(format!("object-{}.json", parsed["object"].as_str().unwrap()));
    let committed_object = std::fs::read(&committed_object_path).unwrap();
    let committed_inventory = inventory(path);

    // An exact committed retry is recognized ahead of candidate construction;
    // even a fresh sticky caller that would refuse the first allocation has
    // no reached writer-domain growth and no changed durable bytes.
    let mut retry = AllocationContext::fail_nth_growth(NonZeroUsize::new(1).unwrap(), true);
    assert_eq!(engine.adopt_with_writer_allocations_for_test(store, change, &mut retry).unwrap(), committed);
    assert_eq!(retry.growth_requests(), 0);
    assert_eq!(retry.first_failure(), None);
    assert_eq!(std::fs::read(&pointer_path).unwrap(), committed_pointer);
    assert_eq!(std::fs::read(&committed_object_path).unwrap(), committed_object);
    assert_eq!(inventory(path), committed_inventory);
    eprintln!("WRITER_ALLOCATIONS route={route} ordinal={ordinal} bytes={} sticky_growths={sticky_growths} nonsticky_growths={} committed_retry_growths={} success_growths={}",
        shape.expected(ordinal).bytes, nonsticky.growth_requests(), retry.growth_requests(), expected.len());
    committed
}
