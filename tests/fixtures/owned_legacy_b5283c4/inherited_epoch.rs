#[test]
fn valid_writer_cannot_claim_another_epochs_completion() {
    use owned_recovery_fixture as f;
    let (_dir, store, a, b) = f::setup();
    f::adopt(&store, &a, &b);
    f::job_action(&store, "old-finish", "complete", "complete-original");
    let old = store.load().unwrap();
    let first = old.owned_scope().unwrap().layers.keys().next().unwrap().clone();
    let (new_a, new_b) = f::evolved(&a, &b, "other-writer");
    let (prepared, _) = f::engine(&store)
        .prepare_owned_evolution(&store, &new_a, &new_b, &f::sources(&new_a,&new_b),
            &first, "writer-evolve", ProofBudget::default(), cancel()).unwrap();
    let change = f::engine(&store).prepare_owned_implementation_evolution(
        &store, prepared, "writer-evolve").unwrap();
    f::engine(&store).adopt(&store, &change).unwrap();
    f::job_action(&store, "new-finish", "complete", "live");
    let valid = store.load().unwrap();
    let donor = f::row(&valid.data, "complete-original");
    let recipient = f::row(&valid.data, "live");
    let prior = valid.data.records.iter().find(|r| r.entity == donor.entity && r.id == donor.record).unwrap();
    let (origin, wrong) = prior.values.iter().find(|(k, v)| k.ends_with("_origin") && matches!(v, DataValue::Text { .. })).unwrap();
    let mut tampered = valid.clone();
    let root = tampered.data.records.iter_mut().find(|r| r.entity == recipient.entity && r.id == recipient.record).unwrap();
    let genuine = root.values.get(origin).unwrap().clone();
    assert!(matches!(genuine, DataValue::Text { .. }));
    assert_ne!(&genuine, wrong, "the fixture must contain two actual producers sharing the storage");
    root.values.insert(origin.clone(), wrong.clone());
    let event = tampered.data.events.iter_mut().find(|e| e.operation_id == "new-finish").unwrap();
    let change = event.changes.iter_mut().find(|c| c.entity == recipient.entity && c.record == recipient.record).unwrap();
    assert_eq!(change.after.get(origin), Some(&genuine));
    change.after.insert(origin.clone(), wrong.clone());
    let refused_by = tampered.validate().unwrap_err();
    assert!(matches!(&refused_by, product_store::StoreError::Invalid(message)
        if message == "Common factual admission: owned protected history: seal lacks exact completion provenance"), "{refused_by}");
    let tmp = tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
    let refused = tmp.path().join("refused");
    assert!(ProductStore::create_recovered_with(&refused, &tampered, |_| Ok(())).is_err());
    assert!(!refused.join("CURRENT").exists());
    let cold = ProductStore::open(_dir.path().join("store")).unwrap();
    assert_eq!(cold.load().unwrap(), valid);
}
