//! Actual durable writer allocation refusals on the original verified change.
use crate::product_alloc::{AllocationContext, AllocationFailure, AllocationFailureKind, AllocationSite};
use crate::product_decisions::{DecisionEngine, DecisionError, VerifiedChange};
use crate::product_runtime::LocalRuntime;
use crate::product_store::{PointerCodecFailure, ProductStore, ProjectSnapshot, StoreError};
use std::{ffi::OsString, num::NonZeroUsize, path::Path};

fn inventory(path: &Path) -> Vec<OsString> {
    let mut files: Vec<_> = std::fs::read_dir(path).unwrap()
        .map(|entry| entry.unwrap().file_name())
        .filter(|name| name.to_str().is_some_and(|name|
            name.starts_with("object-") || name.starts_with("extension-")))
        .collect();
    files.sort();
    files
}

fn expected_failure(bytes: usize) -> AllocationFailure {
    AllocationFailure {
        kind: AllocationFailureKind::Injected,
        site: AllocationSite::String,
        requested_bytes: Some(bytes),
    }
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
    let original = store.load().unwrap();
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
    let bytes = match ordinal { 1 => 28, 2 => 64, _ => panic!("writer allocation ordinal") };
    let failure = expected_failure(bytes);
    let mut sticky = AllocationContext::fail_nth_growth(NonZeroUsize::new(ordinal).unwrap(), true);
    require_refusal(engine.adopt_with_writer_allocations_for_test(store, change, &mut sticky), failure);
    assert_eq!(sticky.growth_requests(), ordinal);
    assert_eq!(sticky.first_failure(), Some(failure));
    unchanged();
    require_refusal(engine.adopt_with_writer_allocations_for_test(store, change, &mut sticky),
        expected_failure(28));
    assert_eq!(sticky.growth_requests(), ordinal + 1);
    assert_eq!(sticky.first_failure(), Some(failure));
    unchanged();
    assert_eq!(ProductStore::open(path).unwrap().load().unwrap(), original);

    let mut nonsticky = AllocationContext::fail_nth_growth(NonZeroUsize::new(ordinal).unwrap(), false);
    require_refusal(engine.adopt_with_writer_allocations_for_test(store, change, &mut nonsticky), failure);
    assert_eq!(nonsticky.growth_requests(), ordinal);
    assert_eq!(nonsticky.first_failure(), Some(failure));
    unchanged();

    // The same actual handle, same verified change and same nonsticky caller
    // context must now publish exactly once, funding both real owned strings.
    let committed = engine.adopt_with_writer_allocations_for_test(store, change, &mut nonsticky).unwrap();
    assert_eq!(committed.revision, original.revision + 1);
    assert_eq!(nonsticky.growth_requests(), ordinal + 2);
    assert_eq!(nonsticky.first_failure(), Some(failure));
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
    eprintln!("WRITER_ALLOCATIONS route={route} ordinal={ordinal} bytes={bytes} sticky_growths={} nonsticky_growths={} committed_retry_growths={}",
        sticky.growth_requests(), nonsticky.growth_requests(), retry.growth_requests());
    committed
}
