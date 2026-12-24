# Pre-multilayer OwnedV2 store

Producer: GitManager b5283c45f20fe058a2594d81396e9f645efb43ee (the parent of 402584c).
No source under src/ was modified. The historical compiler's preview identity
did not serialize an explicit baseline. Using that checkout's integration-test
module assembly (tests/fallible_owned_projection_capture_test.rs) and its
tests/fixtures/owned_recovery/mod.rs as a separate module, the driver called:

    let (dir, store, a, b) = owned_recovery::setup();
    let expected = owned_recovery::adopt(&store, &a, &b);
    assert_eq!(store.load().unwrap(), expected);
    // Copy dir.path().join("store") before the temporary directory drops.

The host acceptance is synthetic; the historical DecisionEngine, adopter and
ProductStore writer are real and unmodified. This is a test store, not an end
user's file. Generated with the ordinary debug test profile and no stack
override. To keep the fixture small, store.json.gz is a gzip-compressed UTF-8
JSON mapping filenames to their verbatim UTF-8 contents. It contains the
physical CURRENT, its pointed-to object, and four extension objects. Obsolete
unreferenced historical object files are not needed to open this Store.
SHA256SUMS hashes original bytes. No producer from the PR under test was used
to calculate expected proof, initialization, metadata, identities or receipts.
