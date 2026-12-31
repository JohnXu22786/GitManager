//! Host acceptance is synthetic here, through the production controller boundary.
#[path = "fixtures/common_fact/mod.rs"]
mod fixture;
#[path = "fixtures/common_fact/writer_allocations.rs"]
mod writer_allocations;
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
#[path = "../src/product_alloc.rs"]
mod product_alloc;
#[path = "../src/product_json.rs"]
mod product_json;
#[path = "../src/product_app.rs"]
mod product_app;
#[path = "../src/product_runtime/mod.rs"]
mod product_runtime;
#[path = "../src/product_store/mod.rs"]
mod product_store;
use fixture::*;
use product_contract::*;
use product_decisions::*;
use product_runtime::ReplayAdmission;
use product_store::{scope::*, ProductStore};
use std::sync::{atomic::AtomicBool, Arc};
fn setup(a: &CapturedProgram) -> (tempfile::TempDir, ProductStore) {
    let dir = tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
    let store = ProductStore::create(dir.path().join("store"), a, 20000).unwrap();
    for (id, title) in [("one", "live"), ("two", "finished")] {
        store
            .apply(
                store.load().unwrap().revision,
                id,
                &SemanticInput::Invoke {
                    action: "add".into(),
                    arguments: [(
                        "title".into(),
                        DataValue::Text {
                            value: title.into(),
                        },
                    )]
                    .into(),
                },
                RuntimeLimits::default(),
            )
            .unwrap();
    }
    let s = store.load().unwrap();
    let row = s
        .data
        .records
        .iter()
        .find(|x| {
            x.values.get("title")
                == Some(&DataValue::Text {
                    value: "finished".into(),
                })
        })
        .unwrap();
    store
        .apply(
            s.revision,
            "finish",
            &SemanticInput::Invoke {
                action: "complete".into(),
                arguments: [(
                    "job".into(),
                    DataValue::Reference {
                        entity: "job".into(),
                        record: row.id.clone(),
                    },
                )]
                .into(),
            },
            RuntimeLimits::default(),
        )
        .unwrap();
    (dir, store)
}
fn witnesses(store: &ProductStore) -> Vec<LifecycleWitness> {
    let s = store.load().unwrap();
    let row = |done: bool| {
        let r = s
            .data
            .records
            .iter()
            .find(|r| {
                r.entity == "job"
                    && (r.values["status"]
                        == DataValue::Text {
                            value: "done".into(),
                        })
                        == done
            })
            .unwrap();
        RecordRef {
            entity: r.entity.clone(),
            record: r.id.clone(),
        }
    };
    [OwnedSourceSide::Before, OwnedSourceSide::After]
        .into_iter()
        .map(|side| LifecycleWitness {
            side,
            scenario: ScenarioSpec {
                version: 1,
                id: "lifecycle".into(),
                label: "Synthetic lifecycle witnesses".into(),
                seed: s.data.clone(),
                session: s.session.clone(),
                clock_day: s.clock_day,
                random_seed: 7,
                inputs: vec![SemanticInput::Observe {
                    point: "witness".into(),
                }],
                validity: vec![],
            },
            completed: row(true),
            unfinished: row(false),
        })
        .collect()
}
fn verify(
    store: &ProductStore,
    b: &CapturedProgram,
    r: &OwnedPreviewRequest,
) -> Result<VerifiedOwnedPreviewPlan, product_store::StoreError> {
    let mut host = LifecycleAcceptanceHost::prepare(
        store,
        b,
        r,
        &witnesses(store),
        ProofBudget::default(),
        Arc::new(AtomicBool::new(false)),
    )?;
    let accepted = host.synthetic_operator_accept_for_test(store)?;
    store.verify_owned_preview(
        b,
        r,
        &accepted,
        ProofBudget::default(),
        Arc::new(AtomicBool::new(false)),
    )
}

fn cancel() -> Arc<AtomicBool> {
    Arc::new(AtomicBool::new(false))
}
fn row(s: &DataSnapshot, title: &str) -> RecordRef {
    let r = s
        .records
        .iter()
        .find(|r| {
            r.entity == "job"
                && r.values.get("title")
                    == Some(&DataValue::Text {
                        value: title.into(),
                    })
        })
        .unwrap();
    RecordRef {
        entity: r.entity.clone(),
        record: r.id.clone(),
    }
}
fn invoke(action: &str, arguments: Values) -> SemanticInput {
    SemanticInput::Invoke {
        action: action.into(),
        arguments,
    }
}
fn reference(r: &RecordRef) -> DataValue {
    DataValue::Reference {
        entity: r.entity.clone(),
        record: r.record.clone(),
    }
}
#[test]
fn first_owned_preparation_preserves_independent_intention() {
    use product_decisions::*;
    let (a, b) = pair();
    let (_dir, store) = setup(&a);
    let before = store.load().unwrap();
    let scene = ScenarioSpec {
        version: 1,
        id: "independent-add".into(),
        label: "Independent ordinary property".into(),
        seed: before.data.clone(),
        session: before.session.clone(),
        clock_day: before.clock_day,
        random_seed: 0,
        inputs: vec![
            invoke(
                "add",
                [(
                    "title".into(),
                    DataValue::Text {
                        value: "independent".into(),
                    },
                )]
                .into(),
            ),
            SemanticInput::Observe {
                point: "independent".into(),
            },
        ],
        validity: vec![],
    };
    let accepted = accept_scene(
        &product_runtime::LocalRuntime::default(),
        &a,
        &scene,
        Disclosure::Synthetic,
        RuntimeLimits::default(),
    )
    .unwrap();
    let engine = DecisionEngine::new(
        product_runtime::LocalRuntime::default(),
        IntentArchive::new(store.clone()),
    );
    let choice = Choice {
        id: "ordinary-property".into(),
        request: "Keep adding ordinary ready jobs".into(),
        rationale: None,
        scope: DecisionScope {
            operations: ["add".into()].into(),
            population: Population::All,
            conditions: Values::new(),
            excluded_records: vec![],
            unknowns: vec![],
        },
        outcome: DecisionOutcome::KeepCurrent,
        binding: IntentionBinding::PropertiesOnly,
        obligations: vec![AcceptedProperty {
            id: "ready-count".into(),
            description: "Adding one job retains the prior ready job".into(),
            predicate: PropertyPredicate::Equal {
                left: PropertyTerm::Observed {
                    point: "independent".into(),
                    observable: "ready_count".into(),
                    value_type: Type::Integer,
                },
                right: PropertyTerm::Literal {
                    value_type: Type::Integer,
                    value: DataValue::Integer { value: 2 },
                },
            },
        }],
    };
    let change = engine
        .prepare_choice(
            &store,
            &a,
            choice.clone(),
            vec![accepted],
            "keep-ordinary-property",
        )
        .unwrap();
    let before = engine.adopt(&store, &change).unwrap();
    assert_eq!(
        engine.check_current(&before).unwrap().disposition,
        CheckDisposition::Ready
    );
    let request = request(&store, &a, &b);
    // Red baseline: the public ephemeral preview cannot prepare this required
    // decision-owned comparison. P4 adds a distinct private-authority route;
    // the conservative public-preview refusal must remain unchanged.
    assert!(
        verify(&store, &b, &request).is_err(),
        "public preview remains conservative"
    );
    let lifecycle = lifecycle(&store, &b, &request);
    let (prepared, report) = engine
        .prepare_owned_change(
            &store,
            &b,
            &request,
            &lifecycle,
            "first-owned",
            ProofBudget::default(),
            cancel(),
        )
        .unwrap();
    assert_eq!(
        report.disposition,
        CheckDisposition::Ready,
        "{:?}",
        report.checks
    );
    assert_ne!(prepared.target(), &b);
    assert_eq!(store.load().unwrap(), before);
}

fn operable_pair() -> (CapturedProgram, CapturedProgram) {
    let (a, b) = pair();
    let mut a = a.program;
    let mut b = b.program;
    // This independent synthetic fixture retains pending memory while material
    // is unavailable, and exposes ordinary begin/arrival actions on both sides.
    for action in &mut b.actions {
        for step in &mut action.steps {
            if let Statement::ForEach { binding, steps, .. } = step {
                if binding == "job" {
                    if let Statement::ForEach { items, .. } = &mut steps[1] {
                        if let Expr::Query { predicate, .. } = items {
                            **predicate = and(vec![
                                *predicate.clone(),
                                not(eq(field("job", "status"), text("waiting"))),
                            ]);
                        }
                    }
                }
            }
        }
    }
    for app in [&mut a, &mut b] {
        app.actions.push(action(
            "begin",
            vec![("job", Type::reference("job"))],
            vec![eq(field("job", "status"), text("ready"))],
            vec![update(var("job"), vec![("status", text("active"))])],
        ));
    }
    let mut arrival_a = a
        .actions
        .iter()
        .find(|x| x.id == "withdraw")
        .unwrap()
        .clone();
    arrival_a.id = "arrive".into();
    arrival_a.label = "Arrive".into();
    arrival_a.guards = vec![not(field("material", "received"))];
    arrival_a.steps[0] = update(var("material"), vec![("received", boolean(true))]);
    let mut arrival_b = arrival_a.clone();
    arrival_b.steps[2] = b.actions.iter().find(|x| x.id == "withdraw").unwrap().steps[3].clone();
    a.actions.push(arrival_a);
    b.actions.push(arrival_b);
    (capture(&a), capture(&b))
}
fn operable_request(
    s: &ProductStore,
    a: &CapturedProgram,
    b: &CapturedProgram,
) -> OwnedPreviewRequest {
    let mut r = request(s, a, b);
    r.inventory.sources.edits.push(OwnedSpanEdit {
        id: "arrive".into(),
        before: endpoint(a, "arrive", vec![2], 0, 1, Some("job")),
        after: endpoint(b, "arrive", vec![2], 0, 2, Some("job")),
    });
    r
}
fn apply_store(s: &ProductStore, id: &str, input: SemanticInput) {
    s.apply(
        s.load().unwrap().revision,
        id,
        &input,
        RuntimeLimits::default(),
    )
    .unwrap();
}

fn lifecycle(
    store: &ProductStore,
    b: &CapturedProgram,
    request: &OwnedPreviewRequest,
) -> AcceptedPreviewLifecycle {
    LifecycleAcceptanceHost::prepare(
        store,
        b,
        request,
        &witnesses(store),
        ProofBudget::default(),
        cancel(),
    )
    .unwrap()
    .synthetic_operator_accept_for_test(store)
    .unwrap()
}
fn engine(store: &ProductStore) -> DecisionEngine<product_runtime::LocalRuntime> {
    DecisionEngine::new(
        product_runtime::LocalRuntime::default(),
        IntentArchive::new(store.clone()),
    )
}
fn setup_operable() -> (
    tempfile::TempDir,
    ProductStore,
    CapturedProgram,
    CapturedProgram,
) {
    setup_operable_with_pair(operable_pair())
}
fn setup_operable_with_pair((a,b):(CapturedProgram,CapturedProgram))->(tempfile::TempDir,ProductStore,CapturedProgram,CapturedProgram){
    let (dir, store) = setup(&a);
    let live = row(&store.load().unwrap().data, "live");
    apply_store(
        &store,
        "register-basis",
        invoke(
            "register",
            [
                ("owner".into(), reference(&live)),
                (
                    "name".into(),
                    DataValue::Text {
                        value: "material".into(),
                    },
                ),
            ]
            .into(),
        ),
    );
    let material = store
        .load()
        .unwrap()
        .data
        .records
        .iter()
        .find(|r| r.entity == "material")
        .unwrap()
        .clone();
    apply_store(
        &store,
        "arrive-basis",
        invoke(
            "arrive",
            [
                (
                    "material".into(),
                    reference(&RecordRef {
                        entity: material.entity,
                        record: material.id,
                    }),
                ),
                (
                    "note".into(),
                    DataValue::Text {
                        value: "basis".into(),
                    },
                ),
            ]
            .into(),
        ),
    );
    apply_store(
        &store,
        "add-completable",
        invoke(
            "add",
            [(
                "title".into(),
                DataValue::Text {
                    value: "complete-me".into(),
                },
            )]
            .into(),
        ),
    );
    (dir, store, a, b)
}
fn prepared(
    store: &ProductStore,
    a: &CapturedProgram,
    b: &CapturedProgram,
    operation: &str,
) -> PreparedOwnedScopedChangeV2 {
    let r = operable_request(store, a, b);
    engine(store)
        .prepare_owned_change(
            store,
            b,
            &r,
            &lifecycle(store, b, &r),
            operation,
            ProofBudget::default(),
            cancel(),
        )
        .unwrap()
        .0
}
fn scenario(store: &ProductStore, id: &str, inputs: Vec<SemanticInput>) -> ScenarioSpec {
    let s = store.load().unwrap();
    ScenarioSpec {
        version: 1,
        id: id.into(),
        label: format!("Synthetic owned choice {id}"),
        seed: s.data,
        session: s.session,
        clock_day: s.clock_day,
        random_seed: 0,
        inputs,
        validity: vec![],
    }
}
fn action_scenes(store: &ProductStore, p: &PreparedOwnedScopedChangeV2) -> Vec<AcceptedScene> {
    let s = store.load().unwrap();
    let live = row(&s.data, "live");
    let complete = row(&s.data, "complete-me");
    let entity_ref = |entity: &str| {
        let r = s.data.records.iter().find(|r| r.entity == entity).unwrap();
        reference(&RecordRef {
            entity: r.entity.clone(),
            record: r.id.clone(),
        })
    };
    let material = entity_ref("material");
    let note = DataValue::Text {
        value: "scene".into(),
    };
    let withdraw = invoke(
        "withdraw",
        [
            ("material".into(), material.clone()),
            ("note".into(), note.clone()),
        ]
        .into(),
    );
    let actions = vec![
        (
            "add",
            vec![invoke(
                "add",
                [(
                    "title".into(),
                    DataValue::Text {
                        value: "new".into(),
                    },
                )]
                .into(),
            )],
        ),
        (
            "complete",
            vec![invoke(
                "complete",
                [("job".into(), reference(&complete))].into(),
            )],
        ),
        (
            "register",
            vec![invoke(
                "register",
                [
                    ("owner".into(), reference(&live)),
                    (
                        "name".into(),
                        DataValue::Text {
                            value: "another".into(),
                        },
                    ),
                ]
                .into(),
            )],
        ),
        (
            "remove",
            vec![invoke(
                "remove",
                [("link".into(), entity_ref("requirement"))].into(),
            )],
        ),
        ("withdraw", vec![withdraw.clone()]),
        (
            "begin",
            vec![invoke("begin", [("job".into(), reference(&live))].into())],
        ),
        (
            "arrive",
            vec![
                withdraw,
                invoke(
                    "arrive",
                    [("material".into(), material), ("note".into(), note)].into(),
                ),
            ],
        ),
    ];
    let e = engine(store);
    actions
        .into_iter()
        .map(|(id, mut inputs)| {
            inputs.push(SemanticInput::Observe {
                point: "result".into(),
            });
            e.accept_owned_scene(
                store,
                p,
                &scenario(store, id, inputs),
                Disclosure::Synthetic,
            )
            .unwrap()
        })
        .collect()
}
fn choice(p: &PreparedOwnedScopedChangeV2, id: &str, outcome: DecisionOutcome) -> Choice {
    Choice {
        id: id.into(),
        request: "Synthetic operator business choice, separate from lifecycle meaning".into(),
        rationale: None,
        scope: p.scope(),
        outcome,
        obligations: vec![],
        binding: IntentionBinding::ObservedOutcome,
    }
}
fn accept_choice(
    store: &ProductStore,
    p: &PreparedOwnedScopedChangeV2,
    id: &str,
) -> VerifiedChange {
    engine(store)
        .prepare_owned_choice(
            store,
            p.clone(),
            choice(
                p,
                id,
                DecisionOutcome::Accept {
                    artifact: p.target().artifact.program_digest.clone(),
                },
            ),
            action_scenes(store, p),
            p.operation_id(),
        )
        .unwrap()
}
fn pending_choice(
    store: &ProductStore,
    p: &PreparedOwnedScopedChangeV2,
    id: &str,
    operation: &str,
    outcome: DecisionOutcome,
) -> VerifiedChange {
    let e = engine(store);
    let scene = scenario(
        store,
        "paired",
        vec![SemanticInput::Observe {
            point: "result".into(),
        }],
    );
    let scenes = vec![
        e.accept_owned_current_scene(store, p, &scene, Disclosure::Synthetic)
            .unwrap(),
        e.accept_owned_scene(store, p, &scene, Disclosure::Synthetic)
            .unwrap(),
    ];
    e.prepare_owned_rehearsed_choice(
        store,
        p.clone(),
        choice(p, id, outcome),
        scenes,
        &[],
        operation,
    )
    .unwrap()
}
#[test]
fn first_owned_adoption_reopens_preserves_frame_and_accepts_later_work() {
    let (_dir, store, a, b) = setup_operable();
    let before = store.load().unwrap();
    let p = prepared(&store, &a, &b, "adopt-first");
    assert_eq!(store.load().unwrap(), before);
    let change = accept_choice(&store, &p, "owned-accept");
    assert_eq!(store.load().unwrap(), before);
    let after = engine(&store).adopt(&store, &change).unwrap();
    assert_eq!(after.revision, before.revision + 1);
    assert_eq!(after.session, before.session);
    assert_eq!(after.clock_day, before.clock_day);
    assert_eq!(after.artifacts, before.artifacts);
    assert_eq!(after.data.events, before.data.events);
    assert_eq!(after.data.generation, before.data.generation);
    for old in &before.data.records {
        let now = after.data.records.iter().find(|r| r.id == old.id).unwrap();
        assert_eq!(now.revision, old.revision);
        for (key, value) in &old.values {
            assert_eq!(now.values.get(key), Some(value));
        }
    }
    let state = after.owned_scope().unwrap();
    assert_eq!(state.layers.len(), 1);
    assert_eq!(state.compositions.len(), 1);
    assert_eq!(state.initializations.len(), 1);
    assert_eq!(state.adoptions.len(), 1);
    let reopened = ProductStore::open(_dir.path().join("store")).unwrap();
    assert_eq!(reopened.load().unwrap(), after);
    assert_eq!(
        engine(&reopened).check_current(&after).unwrap().disposition,
        CheckDisposition::Ready
    );
    apply_store(
        &reopened,
        "later-add",
        invoke(
            "add",
            [(
                "title".into(),
                DataValue::Text {
                    value: "later".into(),
                },
            )]
            .into(),
        ),
    );
    let later = reopened.load().unwrap();
    assert_eq!(engine(&reopened).adopt(&reopened, &change).unwrap(), later);
    assert!(LifecycleAcceptanceHost::prepare(
        &reopened,
        &b,
        &operable_request(&reopened, &a, &b),
        &witnesses(&reopened),
        ProofBudget::default(),
        cancel()
    )
    .is_err());
}
#[test]
fn four_nonbinary_choices_preserve_live_frame_and_exact_retry() {
    for outcome in [
        DecisionOutcome::EitherAcceptable,
        DecisionOutcome::BothNeeded,
        DecisionOutcome::NeitherFits,
        DecisionOutcome::Deferred,
    ] {
        let (_dir, store, a, b) = setup_operable();
        let before = store.load().unwrap();
        let p = prepared(&store, &a, &b, "recipe");
        let change = pending_choice(&store, &p, "pending", "record", outcome.clone());
        let after = engine(&store).adopt(&store, &change).unwrap();
        assert_eq!(after.active_revision, before.active_revision);
        assert_eq!(after.data, before.data);
        assert_eq!(after.session, before.session);
        assert_eq!(after.clock_day, before.clock_day);
        assert_eq!(after.artifacts, before.artifacts);
        assert!(after.owned_scope().unwrap().layers.is_empty());
        assert_eq!(after.owned_scope().unwrap().rehearsals.len(), 1);
        assert_eq!(after.decisions.decisions.last().unwrap().outcome, outcome);
        assert_eq!(
            after.decisions.decisions.last().unwrap().status,
            DecisionStatus::Pending
        );
        assert_eq!(engine(&store).adopt(&store, &change).unwrap(), after);
        let reopened = ProductStore::open(_dir.path().join("store")).unwrap();
        assert_eq!(reopened.load().unwrap(), after);
        apply_store(
            &reopened,
            "later-add",
            invoke(
                "add",
                [(
                    "title".into(),
                    DataValue::Text {
                        value: "later".into(),
                    },
                )]
                .into(),
            ),
        );
        let later = reopened.load().unwrap();
        assert_eq!(engine(&reopened).adopt(&reopened, &change).unwrap(), later);
        assert!(engine(&reopened)
            .accept_owned_scene(
                &reopened,
                &p,
                &scenario(&reopened, "stale", vec![]),
                Disclosure::Synthetic
            )
            .is_err());
    }
}
fn ordinary_choice(store: &ProductStore, id: &str, outcome: DecisionOutcome, resolves: &[Id]) {
    let current = store.load().unwrap();
    let original = scenario(
        store,
        id,
        vec![
            invoke(
                "add",
                [("title".into(), DataValue::Text { value: id.into() })].into(),
            ),
            SemanticInput::Observe {
                point: "independent".into(),
            },
        ],
    );
    let e = engine(store);
    let accepted = e
        .accept_current_scene(&current, &original, Disclosure::Synthetic)
        .unwrap();
    let expected = accepted
        .observations()
        .iter()
        .find(|o| o.point == "independent")
        .unwrap()
        .values["ready_count"]
        .clone();
    let choice = Choice {
        id: id.into(),
        request: "Keep this independent ready-count property".into(),
        rationale: None,
        scope: DecisionScope {
            operations: ["add".into()].into(),
            population: Population::All,
            conditions: Values::new(),
            excluded_records: vec![],
            unknowns: vec![],
        },
        outcome,
        obligations: vec![AcceptedProperty {
            id: "count".into(),
            description: "The real historical count after adding".into(),
            predicate: PropertyPredicate::Equal {
                left: PropertyTerm::Observed {
                    point: "independent".into(),
                    observable: "ready_count".into(),
                    value_type: Type::Integer,
                },
                right: PropertyTerm::Literal {
                    value_type: Type::Integer,
                    value: expected,
                },
            },
        }],
        binding: IntentionBinding::PropertiesOnly,
    };
    let change = if resolves.is_empty() {
        e.prepare_choice(
            store,
            current.program().unwrap(),
            choice,
            vec![accepted],
            &format!("op-{id}"),
        )
    } else {
        e.prepare_resolution(
            store,
            current.program().unwrap(),
            choice,
            vec![accepted],
            resolves,
            &format!("op-{id}"),
        )
    }
    .unwrap();
    e.adopt(store, &change).unwrap();
}
fn recover(store: &ProductStore) -> (tempfile::TempDir, ProductStore) {
    let snapshot = store.load().unwrap();
    let bundle = IntentArchive::new(store.clone())
        .export_for(&snapshot)
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let restored =
        ProductStore::create_recovered_with(dir.path().join("restored"), &snapshot, |s| {
            IntentArchive::new(s.clone())
                .restore_for(&snapshot, &bundle)
                .map_err(|e| product_store::StoreError::Invalid(e.to_string()))
        })
        .unwrap();
    assert_eq!(restored.load().unwrap(), snapshot);
    (dir, restored)
}
#[test]
fn distinct_historical_intentions_and_pending_terminal_history_survive_real_commit() {
    let (_dir, store, a, b) = setup_operable();
    ordinary_choice(&store, "first-promise", DecisionOutcome::KeepCurrent, &[]);
    apply_store(
        &store,
        "between-promises",
        invoke(
            "add",
            [(
                "title".into(),
                DataValue::Text {
                    value: "between".into(),
                },
            )]
            .into(),
        ),
    );
    apply_store(&store, "new-day", SemanticInput::AdvanceClock { days: 2 });
    apply_store(
        &store,
        "session-work",
        SemanticInput::Control {
            view: "jobs".into(),
            control: "name".into(),
            value: DataValue::Text {
                value: "unfinished entry".into(),
            },
        },
    );
    ordinary_choice(&store, "second-promise", DecisionOutcome::KeepCurrent, &[]);
    ordinary_choice(&store, "old-pending", DecisionOutcome::Deferred, &[]);
    ordinary_choice(
        &store,
        "terminal-successor",
        DecisionOutcome::Deferred,
        &["old-pending".into()],
    );
    ordinary_choice(&store, "other-pending", DecisionOutcome::NeitherFits, &[]);
    apply_store(
        &store,
        "after-promises",
        invoke(
            "add",
            [(
                "title".into(),
                DataValue::Text {
                    value: "after".into(),
                },
            )]
            .into(),
        ),
    );
    let before = store.load().unwrap();
    let p = prepared(&store, &a, &b, "adopt-with-promises");
    let change = accept_choice(&store, &p, "owned-promise");
    let after = engine(&store).adopt(&store, &change).unwrap();
    for d in &before.decisions.decisions {
        assert!(after.decisions.decisions.contains(d));
    }
    assert_eq!(after.session, before.session);
    assert_eq!(after.clock_day, before.clock_day);
    assert_eq!(
        engine(&store).check_current(&after).unwrap().disposition,
        CheckDisposition::Ready
    );
    let (_backup, restored) = recover(&store);
    assert_eq!(
        engine(&restored)
            .check_current(&restored.load().unwrap())
            .unwrap()
            .disposition,
        CheckDisposition::Ready
    );
}
#[test]
fn two_prospectives_survive_later_work_and_exact_pending_resolution() {
    two_prospectives_fixture(writer_allocations::WriterControls::None, false, false,false);
}

#[test]
fn owned_writer_allocations_real_choice_routes() {
    two_prospectives_fixture(writer_allocations::WriterControls::Legacy, false, false,false);
}

#[test]
fn owned_writer_adoption_allocations_real_choice_route() {
    two_prospectives_fixture(writer_allocations::WriterControls::Structural, false, false,false);
}

#[test]
fn owned_registry_proof_arena_real_cold_and_apply_refusals(){
    two_prospectives_fixture(writer_allocations::WriterControls::None, true, false,false);
}
#[test]
fn owned_registry_recipe_arena_real_cold_and_apply_refusals(){
    two_prospectives_fixture(writer_allocations::WriterControls::None,false,true,false);
}
#[test]
fn owned_registry_initialization_arena_real_cold_and_apply_refusals(){
    two_prospectives_fixture(writer_allocations::WriterControls::None,false,false,true);
}
#[test]
fn owned_registry_manifest_arena_real_cold_and_apply_refusals(){
    two_prospectives_fixture_with_manifest(writer_allocations::WriterControls::None,false,false,false,true);
}
fn two_prospectives_fixture(writer_controls: writer_allocations::WriterControls, registry_controls:bool,recipe_controls:bool,initialization_controls:bool) {
    two_prospectives_fixture_with_manifest(writer_controls,registry_controls,recipe_controls,initialization_controls,false);
}
fn two_prospectives_fixture_with_manifest(writer_controls:writer_allocations::WriterControls,registry_controls:bool,recipe_controls:bool,initialization_controls:bool,manifest_controls:bool){
    let (_dir, store, a, b) = if initialization_controls{
        let (a,b)=operable_pair();
        setup_operable_with_pair(rich_initialization_pair(a,b))
    }else{setup_operable()};
    let scalar = store.load().unwrap();
    IntentArchive::new(ProductStore::open(_dir.path().join("store")).unwrap())
        .assert_retained_snapshot_owner_move_for_test(&scalar);
    let p = prepared(&store, &a, &b, "recipe-one");
    let first = pending_choice(
        &store,
        &p,
        "pending-one",
        "record-one",
        DecisionOutcome::Deferred,
    );
    let once = match writer_controls {
        writer_allocations::WriterControls::Legacy => writer_allocations::adopt_with_writer_allocation_controls(
            &engine(&store), &store, &first, &_dir.path().join("store"), 1, "choice_record"),
        writer_allocations::WriterControls::Structural => writer_allocations::adopt_with_writer_adoption_controls(
            &engine(&store), &store, &first, &_dir.path().join("store"), "choice_record"),
        writer_allocations::WriterControls::None => engine(&store).adopt(&store, &first).unwrap(),
    };
    let p2 = prepared(&store, &a, &b, "recipe-two");
    assert_ne!(p.target(), p2.target());
    let second = pending_choice(
        &store,
        &p2,
        "pending-two",
        "record-two",
        DecisionOutcome::BothNeeded,
    );
    engine(&store).adopt(&store, &second).unwrap();
    apply_store(
        &store,
        "between-record-and-adopt",
        invoke(
            "add",
            [(
                "title".into(),
                DataValue::Text {
                    value: "later".into(),
                },
            )]
            .into(),
        ),
    );
    let before = store.load().unwrap();
    let old_state = before.owned_scope().unwrap().clone();
    let p3 = prepared(&store, &a, &b, "fresh-adopt");
    let scenes = action_scenes(&store, &p3);
    let e = engine(&store);
    let c = choice(
        &p3,
        "resolve-one",
        DecisionOutcome::Accept {
            artifact: p3.target().artifact.program_digest.clone(),
        },
    );
    for ids in [
        vec!["missing".into()],
        vec!["pending-one".into(), "pending-one".into()],
    ] {
        assert!(e
            .prepare_owned_resolution(
                &store,
                p3.clone(),
                c.clone(),
                scenes.clone(),
                &ids,
                "fresh-adopt"
            )
            .is_err());
    }
    let change = e
        .prepare_owned_resolution(
            &store,
            p3.clone(),
            c,
            scenes,
            &["pending-one".into()],
            "fresh-adopt",
        )
        .unwrap();
    let after = match writer_controls {
        writer_allocations::WriterControls::Legacy =>
            writer_allocations::adopt_with_writer_allocation_controls(
                &e, &store, &change, &_dir.path().join("store"), 2, "choice_activate"),
        writer_allocations::WriterControls::Structural =>
            writer_allocations::adopt_with_writer_adoption_controls(
                &e, &store, &change, &_dir.path().join("store"), "choice_activate"),
        writer_allocations::WriterControls::None => e.adopt(&store, &change).unwrap(),
    };
    assert_eq!(
        after.owned_scope().unwrap().rehearsals,
        old_state.rehearsals
    );
    let mut expected = once
        .decisions
        .decisions
        .iter()
        .find(|d| d.id == "pending-one")
        .unwrap()
        .clone();
    expected.status = DecisionStatus::Superseded {
        by: "resolve-one".into(),
    };
    expected.revision += 1;
    assert!(after.decisions.decisions.contains(&expected));
    assert!(after.decisions.decisions.contains(
        before
            .decisions
            .decisions
            .iter()
            .find(|d| d.id == "pending-two")
            .unwrap()
    ));
    assert!(after.data.records.iter().any(|r| r.values.get("title")
        == Some(&DataValue::Text {
            value: "later".into()
        })));
    assert_eq!(e.adopt(&store, &first).unwrap(), after);
    let (backup, restored) = recover(&store);
    assert_eq!(
        engine(&restored)
            .check_current(&restored.load().unwrap())
            .unwrap()
            .disposition,
        CheckDisposition::Ready
    );

    // Both receipts came from actual DecisionEngine recording/adoption
    // actions. They predate the committed layer's frozen basis, and the
    // first receipt also predates the later real rehearsal's frozen basis.
    let state = after.owned_scope().unwrap();
    assert_eq!(state.rehearsals.len(), 2);
    let early = state.rehearsals.values().find(|p| p.recorded_by == "record-one").unwrap();
    let later = state.rehearsals.values().find(|p| p.recorded_by == "record-two").unwrap();
    assert!(early.recorded_revision < later.recorded_revision);
    assert!(early.recorded_revision <= later.manifest.basis.frozen.revision);
    assert_eq!(state.compositions.len(), 1);
    let committed_basis = &state.compositions.values().next().unwrap().basis.frozen;
    assert!(later.recorded_revision <= committed_basis.revision);

    let path = backup.path().join("restored");
    if manifest_controls{
        assert_real_manifest_arena_cold_apply_refusals(&path,&after);
        return;
    }
    if initialization_controls {
        assert_real_initialization_arena_cold_apply_refusals(&path,&after);
        return;
    }
    if recipe_controls {
        assert_real_recipe_arena_cold_apply_refusals(&path,&after);
        return;
    }
    if registry_controls {
        assert_real_registry_arena_cold_apply_refusals(&path,&after);
        return;
    }
    let cold = || ProductStore::open(&path).unwrap();
    let current_path = path.join("CURRENT");
    let current_before = std::fs::read(&current_path).unwrap();
    let pointer: serde_json::Value = serde_json::from_slice(&current_before).unwrap();
    let object_path = path.join(format!("object-{}.json", pointer["object"].as_str().unwrap()));
    let object_before = std::fs::read(&object_path).unwrap();
    let mut baseline = product_alloc::AllocationContext::new();
    let (loaded, [_, _, rehearsal_ordinal], baseline_refusal) =
        observe_retained_key_growths_for_test(|| ProductStore::assert_returned_snapshot_owner_move_for_test(|| {
            cold().load_with_owner_allocation_contexts(
                &mut product_alloc::AllocationContext::new(),
                &mut product_alloc::AllocationContext::new(), &mut baseline,
            )
        }));
    assert_rehearsal_witness_key_parity_for_test(loaded.as_ref().unwrap());
    assert_protected_storage_borrowed_parity_for_test(loaded.as_ref().unwrap());
    assert_historical_decision_keys_borrowed_parity_for_test(loaded.as_ref().unwrap());
    cold().assert_snapshot_load_ownership_routes_for_test(loaded.as_ref().unwrap());
    IntentArchive::new(cold()).assert_retained_snapshot_owner_move_for_test(loaded.as_ref().unwrap());
    assert_eq!(loaded.unwrap(), after);
    assert_eq!(baseline_refusal, None);
    let ordinal = rehearsal_ordinal.expect("real historical rehearsal key growth");
    assert!(ordinal <= baseline.growth_requests());
    let mut owner = product_alloc::AllocationContext::fail_nth_growth(
        std::num::NonZeroUsize::new(ordinal).unwrap(), false,
    );
    let handle = cold();
    let (refused, observed, marker) = observe_retained_key_growths_for_test(||
        handle.load_with_owner_allocation_contexts(
            &mut product_alloc::AllocationContext::new(),
            &mut product_alloc::AllocationContext::new(), &mut owner,
        ));
    assert_eq!(observed[2], Some(ordinal));
    assert_eq!(marker, Some((2, ordinal)), "injected refusal must originate at the historical rehearsal key");
    let failure = match refused {
        Err(product_store::StoreError::PointerCodec(
            product_store::PointerCodecFailure::Allocation(failure)
        )) => failure,
        other => panic!("historical rehearsal key growth did not refuse: {other:?}"),
    };
    assert_eq!(failure.kind, product_alloc::AllocationFailureKind::Injected);
    assert_eq!(failure.site, product_alloc::AllocationSite::String);
    assert_eq!(failure.requested_bytes, Some(64));
    assert_eq!(owner.first_failure(), Some(failure));
    assert_eq!(owner.growth_requests(), ordinal);
    assert_eq!(std::fs::read(&current_path).unwrap(), current_before);
    assert_eq!(std::fs::read(&object_path).unwrap(), object_before);
    assert_eq!(handle.load_with_owner_allocation_contexts(
        &mut product_alloc::AllocationContext::new(),
        &mut product_alloc::AllocationContext::new(), &mut owner,
    ).unwrap(), after);
    assert_eq!(owner.growth_requests(), ordinal + baseline.growth_requests());
    assert_eq!(owner.first_failure(), Some(failure));
    assert_eq!(std::fs::read(&current_path).unwrap(), current_before);
    assert_eq!(std::fs::read(&object_path).unwrap(), object_before);
    assert_eq!(cold().load().unwrap(), after);
    assert_eq!(std::fs::read(&current_path).unwrap(), current_before);
    assert_eq!(std::fs::read(&object_path).unwrap(), object_before);

    // The genuine retained rehearsal IDs use the independent heterogeneous
    // cursor, not the original fixed Digest-key or JSON/history allocations.
    let mut baseline_history = product_alloc::AllocationContext::new();
    let mut baseline_json = product_alloc::AllocationContext::new();
    let mut baseline_owner = product_alloc::AllocationContext::new();
    assert_eq!(cold().load_with_owner_allocation_contexts(
        &mut baseline_history, &mut baseline_json, &mut baseline_owner,
    ).unwrap(), after);
    assert_eq!(baseline_owner.growth_requests(), baseline.growth_requests());

    let mut measured_history = product_alloc::AllocationContext::new();
    let mut measured_json = product_alloc::AllocationContext::new();
    let mut measured_owner = product_alloc::AllocationContext::new();
    let mut measured_heterogeneous = product_alloc::AllocationContext::new();
    let (loaded, markers) = observe_historical_rehearsal_id_growths_for_test(|| {
        ProductStore::assert_returned_snapshot_owner_move_for_test(|| {
            cold().load_with_heterogeneous_allocation_contexts(
                &mut measured_history, &mut measured_json,
                &mut measured_owner, &mut measured_heterogeneous,
            )
        })
    });
    eprintln!("SNAPSHOT_OWNER_MOVE four_stream=true");
    assert_eq!(loaded.unwrap(), after);
    assert_eq!(measured_history.growth_requests(), baseline_history.growth_requests());
    assert_eq!(measured_json.growth_requests(), baseline_json.growth_requests());
    assert_eq!(measured_owner.growth_requests(), baseline_owner.growth_requests());
    let total = measured_heterogeneous.growth_requests();
    assert_eq!(measured_heterogeneous.first_failure(), None);
    assert!(!markers.is_empty());
    assert!(markers.iter().all(|marker| marker.succeeded && marker.ordinal > 0 && marker.ordinal <= total));
    assert!(markers.windows(2).all(|pair| pair[0].ordinal < pair[1].ordinal));

    // Each chronological historical reconstruction visits the actual retained
    // receipts at that basis revision in the BTreeMap's canonical key order.
    let mut offset = 0;
    while offset < markers.len() {
        let basis_revision = markers[offset].basis_revision;
        let expected: Vec<_> = state.rehearsals.iter()
            .filter(|(_, rehearsal)| rehearsal.recorded_revision <= basis_revision)
            .collect();
        assert!(!expected.is_empty());
        let end = offset + expected.len();
        assert!(end <= markers.len());
        for (marker, (key, rehearsal)) in markers[offset..end].iter().zip(expected) {
            assert_eq!(marker.basis_revision, basis_revision);
            assert_eq!(marker.receipt_key, key.as_str());
            assert_eq!(marker.recorded_by, rehearsal.recorded_by);
            assert_eq!(marker.recorded_revision, rehearsal.recorded_revision);
            assert_eq!(marker.bytes, rehearsal.recorded_by.len());
        }
        offset = end;
    }
    let first_for_id: std::collections::BTreeMap<_, _> = markers.iter().rev()
        .map(|marker| (marker.recorded_by.as_str(), marker.ordinal)).collect();
    assert_eq!(first_for_id.keys().copied().collect::<Vec<_>>(), vec!["record-one", "record-two"]);
    assert_eq!(std::fs::read(&current_path).unwrap(), current_before);
    assert_eq!(std::fs::read(&object_path).unwrap(), object_before);

    // Nonsticky refusal at each ID's first physical copy; sticky refusal at
    // every reached physical copy, including repeated historical reconstructions.
    for (index, expected) in markers.iter().enumerate() {
        let first = first_for_id[expected.recorded_by.as_str()] == expected.ordinal;
        for sticky in [false, true] {
            if !sticky && !first { continue; }
            let handle = cold();
            let mut failing = product_alloc::AllocationContext::fail_nth_growth(
                std::num::NonZeroUsize::new(expected.ordinal).unwrap(), sticky,
            );
            let (refused, observed) = observe_historical_rehearsal_id_growths_for_test(|| {
                handle.load_with_heterogeneous_allocation_contexts(
                    &mut product_alloc::AllocationContext::new(),
                    &mut product_alloc::AllocationContext::new(),
                    &mut product_alloc::AllocationContext::new(), &mut failing,
                )
            });
            assert_eq!(observed.len(), index + 1);
            assert_eq!(&observed[..index], &markers[..index]);
            let actual = observed.last().unwrap();
            assert!(!actual.succeeded);
            assert_eq!(actual.ordinal, expected.ordinal);
            assert_eq!(actual.receipt_key, expected.receipt_key);
            assert_eq!(actual.recorded_by, expected.recorded_by);
            assert_eq!(actual.recorded_revision, expected.recorded_revision);
            assert_eq!(actual.basis_revision, expected.basis_revision);
            assert_eq!(actual.bytes, expected.bytes);
            let failure = match refused {
                Err(product_store::StoreError::PointerCodec(
                    product_store::PointerCodecFailure::Allocation(failure)
                )) => failure,
                other => panic!("historical rehearsal ID growth did not refuse: {other:?}"),
            };
            assert_eq!(failure.kind, product_alloc::AllocationFailureKind::Injected);
            assert_eq!(failure.site, product_alloc::AllocationSite::String);
            assert_eq!(failure.requested_bytes, Some(expected.bytes));
            assert_eq!(failing.growth_requests(), expected.ordinal);
            assert_eq!(failing.first_failure(), Some(failure));
            assert_eq!(std::fs::read(&current_path).unwrap(), current_before);
            assert_eq!(std::fs::read(&object_path).unwrap(), object_before);
            if sticky {
                assert_eq!(handle.load().unwrap(), after);
            } else {
                assert_eq!(handle.load_with_heterogeneous_allocation_contexts(
                    &mut product_alloc::AllocationContext::new(),
                    &mut product_alloc::AllocationContext::new(),
                    &mut product_alloc::AllocationContext::new(), &mut failing,
                ).unwrap(), after);
                assert_eq!(failing.growth_requests(), expected.ordinal + total);
                assert_eq!(failing.first_failure(), Some(failure));
            }
            assert_eq!(cold().load().unwrap(), after);
            assert_eq!(std::fs::read(&current_path).unwrap(), current_before);
            assert_eq!(std::fs::read(&object_path).unwrap(), object_before);
        }
    }
    eprintln!("HISTORICAL_REHEARSAL_IDS total={total} markers={markers:?} history_growths={} json_growths={} owner_growths={}",
        measured_history.growth_requests(), measured_json.growth_requests(), measured_owner.growth_requests());
}

fn registry_arena_physical(root:&std::path::Path)->std::collections::BTreeMap<String,Vec<u8>>{
    std::fs::read_dir(root).unwrap().map(|entry|entry.unwrap()).filter_map(|entry|{
        let name=entry.file_name().into_string().unwrap();
        if name==".write.lock"{return None;}
        assert!(entry.file_type().unwrap().is_file());
        Some((name,std::fs::read(entry.path()).unwrap()))
    }).collect()
}

fn assert_real_registry_arena_cold_apply_refusals(path:&std::path::Path,expected:&product_store::ProjectSnapshot){
    use product_alloc::{AllocationContext,AllocationFailureKind,AllocationSite,with_arena_growths_for_test};
    use product_store::{PointerCodecFailure,StoreError};
    let physical=registry_arena_physical(path);
    let node_bytes=registry_proof_node_bytes_for_test();
    let cold=||ProductStore::open(path).unwrap();
    let load=|handle:&ProductStore,cx:&mut AllocationContext|{
        let (mut history,mut json,mut owner,mut heterogeneous)=(AllocationContext::new(),AllocationContext::new(),AllocationContext::new(),AllocationContext::new());
        let (result,trace)=with_arena_growths_for_test(cx,|cx|handle.load_with_registry_allocation_contexts(&mut history,&mut json,&mut owner,&mut heterogeneous,cx));
        (result,trace,[history.growth_requests(),json.growth_requests(),owner.growth_requests(),heterogeneous.growth_requests()])
    };
    let mut baseline=AllocationContext::new();
    let (loaded,trace,old_streams)=load(&cold(),&mut baseline);
    assert_eq!(loaded.unwrap(),*expected);
    // Exact prior logs from the original two-prospective cold fixture.
    assert_eq!(old_streams,[20,53690,41,6]);
    assert_eq!(trace.len(),baseline.growth_requests());
    assert!(trace.len()>=2);
    assert!(trace.iter().any(|m|m.bytes>=node_bytes*2));
    for (i,marker) in trace.iter().enumerate(){
        assert_eq!(marker.ordinal,i+1);
        assert!(marker.succeeded && marker.stage=="insert" && marker.site==AllocationSite::OrderedMap);
        assert_eq!(marker.bytes%node_bytes,0);
        assert!((marker.bytes/node_bytes).is_power_of_two());
        for sticky in [false,true]{
            let handle=cold();
            let mut fault=AllocationContext::fail_nth_growth(std::num::NonZeroUsize::new(marker.ordinal).unwrap(),sticky);
            let (result,actual,_)=load(&handle,&mut fault);
            let failure=match result{
                Err(StoreError::PointerCodec(PointerCodecFailure::Allocation(failure)))=>failure,
                other=>panic!("real registry arena failed to refuse: {other:?}"),
            };
            assert_eq!((failure.kind,failure.site,failure.requested_bytes),(AllocationFailureKind::Injected,marker.site,Some(marker.bytes)));
            assert_eq!(fault.growth_requests(),marker.ordinal);
            assert_eq!(fault.first_failure(),Some(failure));
            assert_eq!(&actual[..i],&trace[..i]);
            assert_eq!(actual.len(),i+1);
            assert_eq!((actual[i].ordinal,actual[i].stage,actual[i].site,actual[i].bytes,actual[i].succeeded),
                (marker.ordinal,marker.stage,marker.site,marker.bytes,false));
            assert_eq!(registry_arena_physical(path),physical);
            let mut fresh=AllocationContext::new();
            let retry=if sticky{&mut fresh}else{&mut fault};
            let offset=retry.growth_requests();
            let (result,reached,streams)=load(&handle,retry);
            assert_eq!(result.unwrap(),*expected);
            assert_eq!(streams,old_streams);
            assert_eq!(reached.len(),trace.len());
            for (a,b) in reached.iter().zip(&trace){
                assert_eq!((a.ordinal-offset,a.stage,a.site,a.bytes,a.succeeded),(b.ordinal,b.stage,b.site,b.bytes,b.succeeded));
            }
            assert_eq!(retry.growth_requests(),offset+trace.len());
            assert_eq!(registry_arena_physical(path),physical);
        }
    }
    eprintln!("P5_REGISTRY_ARENA_COLD old_streams={old_streams:?} node={node_bytes} actual_growths={trace:?} physical_unchanged=true");

    // Fork exact genuine saved bytes to independent rooted stores. Every
    // attempt starts from the same activated/pending proof history, then
    // warms only its own cache before the actual apply verification.
    let fork=||{
        let dir=tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
        let root=dir.path().join("store");
        std::fs::create_dir(&root).unwrap();
        for (name,bytes) in &physical {std::fs::write(root.join(name),bytes).unwrap();}
        let handle=ProductStore::open(&root).unwrap();
        assert_eq!(handle.load().unwrap(),*expected);
        assert_eq!(registry_arena_physical(&root),physical);
        (dir,handle)
    };
    let input=invoke("add",[("title".into(),DataValue::Text{value:"registry arena append".into()})].into());
    let operation="registry-arena-real-apply";
    let apply=|handle:&ProductStore,cx:&mut AllocationContext|with_arena_growths_for_test(cx,|cx|
        handle.apply_with_registry_allocations_for_test(expected.revision,operation,&input,RuntimeLimits::default(),cx));
    let (_dir,control)=fork();
    let mut cx=AllocationContext::new();
    let (result,clone_trace)=apply(&control,&mut cx);
    let committed=result.unwrap();
    assert_eq!(committed.revision,expected.revision+1);
    assert_eq!(committed.data.events.len(),expected.data.events.len()+1);
    assert_eq!(clone_trace.len(),cx.growth_requests());
    assert_eq!(clone_trace.first().unwrap().stage,"clone-backing");
    assert!(clone_trace[1..].len()>=2);
    assert_eq!(clone_trace[0].bytes,(clone_trace.len()-1)*node_bytes);
    assert!(clone_trace[1..].iter().all(|m|m.stage=="clone-key" && m.site==AllocationSite::String && m.bytes==64));
    assert!(clone_trace.iter().all(|m|m.succeeded));
    for (i,marker) in clone_trace.iter().enumerate(){
        let (dir,handle)=fork();
        let root=dir.path().join("store");
        let mut fault=AllocationContext::fail_nth_growth(std::num::NonZeroUsize::new(marker.ordinal).unwrap(),false);
        let (result,actual)=apply(&handle,&mut fault);
        let failure=match result{
            Err(StoreError::PointerCodec(PointerCodecFailure::Allocation(failure)))=>failure,
            other=>panic!("warm registry clone did not refuse: {other:?}"),
        };
        assert_eq!((failure.kind,failure.site,failure.requested_bytes),(AllocationFailureKind::Injected,marker.site,Some(marker.bytes)));
        assert_eq!(fault.first_failure(),Some(failure));
        assert_eq!(fault.growth_requests(),marker.ordinal);
        assert_eq!(actual.len(),i+1);
        assert_eq!(&actual[..i],&clone_trace[..i]);
        assert_eq!((actual[i].ordinal,actual[i].stage,actual[i].site,actual[i].bytes,actual[i].succeeded),
            (marker.ordinal,marker.stage,marker.site,marker.bytes,false));
        assert_eq!(registry_arena_physical(&root),physical);
        assert_eq!(handle.load().unwrap(),*expected);
        assert!(!handle.load().unwrap().operations.contains_key(operation));
        let (result,reached)=apply(&handle,&mut fault);
        assert_eq!(result.unwrap(),committed);
        assert_eq!(reached.len(),clone_trace.len());
        for (a,b) in reached.iter().zip(&clone_trace){
            assert_eq!((a.ordinal-marker.ordinal,a.stage,a.site,a.bytes,a.succeeded),
                (b.ordinal,b.stage,b.site,b.bytes,b.succeeded));
        }
        assert_eq!(fault.growth_requests(),marker.ordinal+clone_trace.len());
        assert_eq!(fault.first_failure(),Some(failure));
        assert_eq!(ProductStore::open(&root).unwrap().load().unwrap(),committed);
        let committed_bytes=registry_arena_physical(&root);
        let committed_growths=fault.growth_requests();
        let committed_failure=fault.first_failure();
        let (retry,observed)=apply(&handle,&mut fault);
        assert_eq!(retry.unwrap(),committed);
        assert!(observed.is_empty());
        assert_eq!(fault.growth_requests(),committed_growths);
        assert_eq!(fault.first_failure(),committed_failure);
        assert_eq!(registry_arena_physical(&root),committed_bytes);
    }
    eprintln!("P5_REGISTRY_ARENA_APPLY actual_warm_clone={clone_trace:?} exact_retry=true");
    assert_eq!(registry_arena_physical(path),physical);
}

fn assert_real_recipe_arena_cold_apply_refusals(path:&std::path::Path,expected:&product_store::ProjectSnapshot){
    use product_alloc::{AllocationContext,AllocationFailureKind,AllocationSite,with_arena_growths_for_test};
    use product_store::{PointerCodecFailure,StoreError};
    let physical=registry_arena_physical(path);
    let node_bytes=registry_recipe_node_bytes_for_test();
    let cold=||ProductStore::open(path).unwrap();
    let load=|handle:&ProductStore,cx:&mut AllocationContext|{
        let (mut history,mut json,mut owner,mut heterogeneous)=(AllocationContext::new(),AllocationContext::new(),AllocationContext::new(),AllocationContext::new());
        let mut proof=AllocationContext::new();
        let (result,trace)=with_arena_growths_for_test(cx,|cx|handle.load_with_recipe_allocation_contexts(&mut history,&mut json,&mut owner,&mut heterogeneous,&mut proof,cx));
        (result,trace,[history.growth_requests(),json.growth_requests(),owner.growth_requests(),heterogeneous.growth_requests(),proof.growth_requests()])
    };
    let mut baseline=AllocationContext::new();
    let (loaded,trace,old_streams)=load(&cold(),&mut baseline);
    assert_eq!(loaded.unwrap(),*expected);
    // Exact prior logs from the original two-prospective cold fixture.
    assert_eq!(old_streams,[20,53690,41,6,3]);
    assert_eq!(trace.len(),baseline.growth_requests());
    assert!(trace.len()>=2);
    assert!(trace.iter().any(|m|m.bytes>=node_bytes*2));
    for (i,marker) in trace.iter().enumerate(){
        assert_eq!(marker.ordinal,i+1);
        assert!(marker.succeeded && marker.stage=="insert" && marker.site==AllocationSite::OrderedMap);
        assert_eq!(marker.bytes%node_bytes,0);
        assert!((marker.bytes/node_bytes).is_power_of_two());
        for sticky in [false,true]{
            let handle=cold();
            let mut fault=AllocationContext::fail_nth_growth(std::num::NonZeroUsize::new(marker.ordinal).unwrap(),sticky);
            let (result,actual,_)=load(&handle,&mut fault);
            let failure=match result{
                Err(StoreError::PointerCodec(PointerCodecFailure::Allocation(failure)))=>failure,
                other=>panic!("real registry arena failed to refuse: {other:?}"),
            };
            assert_eq!((failure.kind,failure.site,failure.requested_bytes),(AllocationFailureKind::Injected,marker.site,Some(marker.bytes)));
            assert_eq!(fault.growth_requests(),marker.ordinal);
            assert_eq!(fault.first_failure(),Some(failure));
            assert_eq!(&actual[..i],&trace[..i]);
            assert_eq!(actual.len(),i+1);
            assert_eq!((actual[i].ordinal,actual[i].stage,actual[i].site,actual[i].bytes,actual[i].succeeded),
                (marker.ordinal,marker.stage,marker.site,marker.bytes,false));
            assert_eq!(registry_arena_physical(path),physical);
            let mut fresh=AllocationContext::new();
            let retry=if sticky{&mut fresh}else{&mut fault};
            let offset=retry.growth_requests();
            let (result,reached,streams)=load(&handle,retry);
            assert_eq!(result.unwrap(),*expected);
            assert_eq!(streams,old_streams);
            assert_eq!(reached.len(),trace.len());
            for (a,b) in reached.iter().zip(&trace){
                assert_eq!((a.ordinal-offset,a.stage,a.site,a.bytes,a.succeeded),(b.ordinal,b.stage,b.site,b.bytes,b.succeeded));
            }
            assert_eq!(retry.growth_requests(),offset+trace.len());
            assert_eq!(registry_arena_physical(path),physical);
        }
    }
    eprintln!("P5_RECIPE_ARENA_COLD old_streams={old_streams:?} node={node_bytes} actual_growths={trace:?} physical_unchanged=true");

    // Fork exact genuine saved bytes to independent rooted stores. Every
    // attempt starts from the same activated/pending proof history, then
    // warms only its own cache before the actual apply verification.
    let fork=||{
        let dir=tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
        let root=dir.path().join("store");
        std::fs::create_dir(&root).unwrap();
        for (name,bytes) in &physical {std::fs::write(root.join(name),bytes).unwrap();}
        let handle=ProductStore::open(&root).unwrap();
        assert_eq!(handle.load().unwrap(),*expected);
        assert_eq!(registry_arena_physical(&root),physical);
        (dir,handle)
    };
    let input=invoke("add",[("title".into(),DataValue::Text{value:"registry arena append".into()})].into());
    let operation="registry-arena-real-apply";
    let apply=|handle:&ProductStore,cx:&mut AllocationContext|{
        let mut proof=AllocationContext::new();
        let (result,trace)=with_arena_growths_for_test(cx,|cx|
            handle.apply_with_recipe_allocations_for_test(expected.revision,operation,&input,RuntimeLimits::default(),&mut proof,cx));
        (result,trace,proof.growth_requests())
    };
    let (_dir,control)=fork();
    let mut cx=AllocationContext::new();
    let (result,clone_trace,old_proof)=apply(&control,&mut cx);
    assert_eq!(old_proof,4);
    let committed=result.unwrap();
    assert_eq!(committed.revision,expected.revision+1);
    assert_eq!(committed.data.events.len(),expected.data.events.len()+1);
    assert_eq!(clone_trace.len(),cx.growth_requests());
    assert_eq!(clone_trace.first().unwrap().stage,"clone-backing");
    assert!(clone_trace[1..].len()>=2);
    assert_eq!(clone_trace[0].bytes,(clone_trace.len()-1)*node_bytes);
    assert!(clone_trace[1..].iter().all(|m|m.stage=="clone-key" && m.site==AllocationSite::String && m.bytes==64));
    assert!(clone_trace.iter().all(|m|m.succeeded));
    for (i,marker) in clone_trace.iter().enumerate(){
        let (dir,handle)=fork();
        let root=dir.path().join("store");
        let mut fault=AllocationContext::fail_nth_growth(std::num::NonZeroUsize::new(marker.ordinal).unwrap(),false);
        let (result,actual,_)=apply(&handle,&mut fault);
        let failure=match result{
            Err(StoreError::PointerCodec(PointerCodecFailure::Allocation(failure)))=>failure,
            other=>panic!("warm registry clone did not refuse: {other:?}"),
        };
        assert_eq!((failure.kind,failure.site,failure.requested_bytes),(AllocationFailureKind::Injected,marker.site,Some(marker.bytes)));
        assert_eq!(fault.first_failure(),Some(failure));
        assert_eq!(fault.growth_requests(),marker.ordinal);
        assert_eq!(actual.len(),i+1);
        assert_eq!(&actual[..i],&clone_trace[..i]);
        assert_eq!((actual[i].ordinal,actual[i].stage,actual[i].site,actual[i].bytes,actual[i].succeeded),
            (marker.ordinal,marker.stage,marker.site,marker.bytes,false));
        assert_eq!(registry_arena_physical(&root),physical);
        assert_eq!(handle.load().unwrap(),*expected);
        assert!(!handle.load().unwrap().operations.contains_key(operation));
        let (result,reached,retry_proof)=apply(&handle,&mut fault);
        assert_eq!(retry_proof,old_proof);
        assert_eq!(result.unwrap(),committed);
        assert_eq!(reached.len(),clone_trace.len());
        for (a,b) in reached.iter().zip(&clone_trace){
            assert_eq!((a.ordinal-marker.ordinal,a.stage,a.site,a.bytes,a.succeeded),
                (b.ordinal,b.stage,b.site,b.bytes,b.succeeded));
        }
        assert_eq!(fault.growth_requests(),marker.ordinal+clone_trace.len());
        assert_eq!(fault.first_failure(),Some(failure));
        assert_eq!(ProductStore::open(&root).unwrap().load().unwrap(),committed);
        let committed_bytes=registry_arena_physical(&root);
        let committed_growths=fault.growth_requests();
        let committed_failure=fault.first_failure();
        let (retry,observed,committed_proof)=apply(&handle,&mut fault);
        assert_eq!(committed_proof,0);
        assert_eq!(retry.unwrap(),committed);
        assert!(observed.is_empty());
        assert_eq!(fault.growth_requests(),committed_growths);
        assert_eq!(fault.first_failure(),committed_failure);
        assert_eq!(registry_arena_physical(&root),committed_bytes);
    }
    eprintln!("P5_RECIPE_ARENA_APPLY actual_warm_clone={clone_trace:?} exact_retry=true");
    assert_eq!(registry_arena_physical(path),physical);
}

fn assert_real_initialization_arena_cold_apply_refusals(path:&std::path::Path,expected:&product_store::ProjectSnapshot){
    use product_alloc::{AllocationContext,AllocationFailureKind,AllocationSite,with_arena_growths_for_test,with_arena_field_ranges_for_test,selected_initialization_faults_for_test};
    use product_store::{PointerCodecFailure,StoreError};
    expected.assert_retained_initialization_canonical_for_test();
    let physical=registry_arena_physical(path);
    let node_bytes=registry_initialization_node_bytes_for_test();
    let cold=||ProductStore::open(path).unwrap();
    let load=|handle:&ProductStore,cx:&mut AllocationContext|{
        let (mut history,mut json,mut owner,mut heterogeneous)=(AllocationContext::new(),AllocationContext::new(),AllocationContext::new(),AllocationContext::new());
        let mut proof=AllocationContext::new();
        let mut recipe=AllocationContext::new();
        let ((result,trace),fields)=with_arena_field_ranges_for_test(||with_arena_growths_for_test(cx,|cx|handle.load_with_initialization_allocation_contexts(&mut history,&mut json,&mut owner,&mut heterogeneous,&mut proof,&mut recipe,cx)));
        (result,trace,fields,[history.growth_requests(),json.growth_requests(),owner.growth_requests(),heterogeneous.growth_requests(),proof.growth_requests(),recipe.growth_requests()])
    };
    let mut baseline=AllocationContext::new();
    let (loaded,trace,fields,old_streams)=load(&cold(),&mut baseline);
    assert_eq!(loaded.unwrap(),*expected);
    // Rich fixture has additional sources/metadata; original five-stream
    // counts are proved separately on the unchanged old fixture.
    assert_eq!(&old_streams[4..],&[3,3]);
    assert_eq!(trace.len(),baseline.growth_requests());
    let node_growths=trace.iter().filter(|m|m.stage=="insert").collect::<Vec<_>>();
    assert!(node_growths.len()>=2);
    for marker in node_growths{
        assert!(marker.succeeded && marker.site==AllocationSite::OrderedMap);
        assert_eq!(marker.bytes%node_bytes,0);
        assert!((marker.bytes/node_bytes).is_power_of_two());
    }
    assert!(trace.iter().all(|m|m.succeeded));
    assert!(fields.iter().any(|r|r.field=="addition.value-list"));
    let cold_selected=selected_initialization_faults_for_test(&trace,&fields);
    let mut cold_attempts=0;
    eprintln!("P5_INIT_COLD_PLAN reached={} selected={} actual_fields={fields:?} selected_ordinals={:?}",trace.len(),cold_selected.len(),cold_selected.iter().map(|i|i+1).collect::<Vec<_>>());
    for &i in &cold_selected{
        let marker=&trace[i];
        for sticky in [false,true]{
            if sticky && i!=0 && i+1!=trace.len() && marker.stage!="insert"{continue;}
            cold_attempts+=1;
            let handle=cold();
            let mut fault=AllocationContext::fail_nth_growth(std::num::NonZeroUsize::new(marker.ordinal).unwrap(),sticky);
            let (result,actual,_,_)=load(&handle,&mut fault);
            let failure=match result{
                Err(StoreError::PointerCodec(PointerCodecFailure::Allocation(failure)))=>failure,
                other=>panic!("real registry arena failed to refuse: {other:?}"),
            };
            assert_eq!((failure.kind,failure.site,failure.requested_bytes),(AllocationFailureKind::Injected,marker.site,Some(marker.bytes)));
            assert_eq!(fault.growth_requests(),marker.ordinal);
            assert_eq!(fault.first_failure(),Some(failure));
            assert_eq!(&actual[..i],&trace[..i]);
            assert_eq!(actual.len(),i+1);
            assert_eq!((actual[i].ordinal,actual[i].stage,actual[i].site,actual[i].bytes,actual[i].succeeded),
                (marker.ordinal,marker.stage,marker.site,marker.bytes,false));
            assert_eq!(registry_arena_physical(path),physical);
            let mut fresh=AllocationContext::new();
            let retry=if sticky{&mut fresh}else{&mut fault};
            let offset=retry.growth_requests();
            let (result,reached,_,streams)=load(&handle,retry);
            assert_eq!(result.unwrap(),*expected);
            assert_eq!(streams,old_streams);
            assert_eq!(reached.len(),trace.len());
            for (a,b) in reached.iter().zip(&trace){
                assert_eq!((a.ordinal-offset,a.stage,a.site,a.bytes,a.succeeded),(b.ordinal,b.stage,b.site,b.bytes,b.succeeded));
            }
            assert_eq!(retry.growth_requests(),offset+trace.len());
            assert_eq!(registry_arena_physical(path),physical);
        }
    }
    eprintln!("P5_INIT_ARENA_COLD old_streams={old_streams:?} node={node_bytes} selected={}/{} actual_attempts={cold_attempts} actual_growths={trace:?} physical_unchanged=true",cold_selected.len(),trace.len());

    // Fork exact genuine saved bytes to independent rooted stores. Every
    // attempt starts from the same activated/pending proof history, then
    // warms only its own cache before the actual apply verification.
    let fork=||{
        let dir=tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
        let root=dir.path().join("store");
        std::fs::create_dir(&root).unwrap();
        for (name,bytes) in &physical {std::fs::write(root.join(name),bytes).unwrap();}
        let handle=ProductStore::open(&root).unwrap();
        assert_eq!(handle.load().unwrap(),*expected);
        assert_eq!(registry_arena_physical(&root),physical);
        (dir,handle)
    };
    let input=invoke("add",[("title".into(),DataValue::Text{value:"registry arena append".into()})].into());
    let operation="registry-arena-real-apply";
    let apply=|handle:&ProductStore,cx:&mut AllocationContext|{
        let mut proof=AllocationContext::new();
        let mut recipe=AllocationContext::new();
        let ((result,trace),fields)=with_arena_field_ranges_for_test(||with_arena_growths_for_test(cx,|cx|
            handle.apply_with_initialization_allocations_for_test(expected.revision,operation,&input,RuntimeLimits::default(),&mut proof,&mut recipe,cx)));
        (result,trace,fields,[proof.growth_requests(),recipe.growth_requests()])
    };
    let (_dir,control)=fork();
    let mut cx=AllocationContext::new();
    let (result,clone_trace,fields,old_cursors)=apply(&control,&mut cx);
    assert_eq!(old_cursors,[4,4]);
    let committed=result.unwrap();
    committed.assert_retained_initialization_canonical_for_test();
    assert_eq!(committed.revision,expected.revision+1);
    assert_eq!(committed.data.events.len(),expected.data.events.len()+1);
    assert_eq!(clone_trace.len(),cx.growth_requests());
    assert_eq!(clone_trace.first().unwrap().stage,"clone-backing");
    let keys=clone_trace.iter().filter(|m|m.stage=="clone-key").count();
    assert!(keys>=2);
    assert_eq!(clone_trace[0].bytes,keys*node_bytes);
    assert!(clone_trace[1..].iter().all(|m|matches!(m.stage,"clone-key"|"clone-value")));
    assert!(clone_trace.iter().all(|m|m.succeeded));
    assert!(fields.iter().any(|r|r.field=="addition.value-list"));
    let warm_selected=selected_initialization_faults_for_test(&clone_trace,&fields);
    eprintln!("P5_INIT_APPLY_PLAN reached={} selected={} fields={fields:?} selected_ordinals={:?}",clone_trace.len(),warm_selected.len(),warm_selected.iter().map(|i|i+1).collect::<Vec<_>>());
    for &i in &warm_selected{
        let marker=&clone_trace[i];
        let (dir,handle)=fork();
        let root=dir.path().join("store");
        let mut fault=AllocationContext::fail_nth_growth(std::num::NonZeroUsize::new(marker.ordinal).unwrap(),false);
        let (result,actual,_,_)=apply(&handle,&mut fault);
        let failure=match result{
            Err(StoreError::PointerCodec(PointerCodecFailure::Allocation(failure)))=>failure,
            other=>panic!("warm registry clone did not refuse: {other:?}"),
        };
        assert_eq!((failure.kind,failure.site,failure.requested_bytes),(AllocationFailureKind::Injected,marker.site,Some(marker.bytes)));
        assert_eq!(fault.first_failure(),Some(failure));
        assert_eq!(fault.growth_requests(),marker.ordinal);
        assert_eq!(actual.len(),i+1);
        assert_eq!(&actual[..i],&clone_trace[..i]);
        assert_eq!((actual[i].ordinal,actual[i].stage,actual[i].site,actual[i].bytes,actual[i].succeeded),
            (marker.ordinal,marker.stage,marker.site,marker.bytes,false));
        assert_eq!(registry_arena_physical(&root),physical);
        assert_eq!(handle.load().unwrap(),*expected);
        assert!(!handle.load().unwrap().operations.contains_key(operation));
        let (result,reached,_,retry_cursors)=apply(&handle,&mut fault);
        assert_eq!(retry_cursors,old_cursors);
        assert_eq!(result.unwrap(),committed);
        assert_eq!(reached.len(),clone_trace.len());
        for (a,b) in reached.iter().zip(&clone_trace){
            assert_eq!((a.ordinal-marker.ordinal,a.stage,a.site,a.bytes,a.succeeded),
                (b.ordinal,b.stage,b.site,b.bytes,b.succeeded));
        }
        assert_eq!(fault.growth_requests(),marker.ordinal+clone_trace.len());
        assert_eq!(fault.first_failure(),Some(failure));
        assert_eq!(ProductStore::open(&root).unwrap().load().unwrap(),committed);
        let committed_bytes=registry_arena_physical(&root);
        let committed_growths=fault.growth_requests();
        let committed_failure=fault.first_failure();
        let (retry,observed,_,committed_cursors)=apply(&handle,&mut fault);
        assert_eq!(committed_cursors,[0,0]);
        assert_eq!(retry.unwrap(),committed);
        assert!(observed.is_empty());
        assert_eq!(fault.growth_requests(),committed_growths);
        assert_eq!(fault.first_failure(),committed_failure);
        assert_eq!(registry_arena_physical(&root),committed_bytes);
    }
    eprintln!("P5_INIT_ARENA_APPLY selected={}/{} actual_warm_clone={clone_trace:?} old_cursors={old_cursors:?} exact_retry=true",warm_selected.len(),clone_trace.len());
    assert_eq!(registry_arena_physical(path),physical);
}

fn assert_real_manifest_arena_cold_apply_refusals(path:&std::path::Path,expected:&product_store::ProjectSnapshot){
    use product_alloc::{AllocationContext,AllocationFailureKind,AllocationSite,with_arena_growths_for_test,with_arena_field_ranges_for_test,selected_initialization_faults_for_test};
    use product_store::{PointerCodecFailure,StoreError};
    expected.assert_manifest_registry_canonical_for_test();
    let state=expected.owned_scope().unwrap();
    assert_eq!(state.rehearsals.len(),2);
    assert_eq!(state.adoptions.len(),1);
    for pending in state.rehearsals.values(){
        assert!(!state.adoptions.iter().any(|a|state.compositions[&a.composition].output==pending.manifest.output));
    }

    let physical=registry_arena_physical(path);
    let node_bytes=registry_manifest_node_bytes_for_test();
    let cold=||ProductStore::open(path).unwrap();
    let load=|handle:&ProductStore,cx:&mut AllocationContext|{
        let (mut history,mut json,mut owner,mut heterogeneous)=(AllocationContext::new(),AllocationContext::new(),AllocationContext::new(),AllocationContext::new());
        let mut proof=AllocationContext::new();
        let mut recipe=AllocationContext::new();
        let mut initialization=AllocationContext::new();
        let mut epoch=AllocationContext::new();
        let ((result,trace),fields)=with_arena_field_ranges_for_test(||with_arena_growths_for_test(cx,|cx|handle.load_with_manifest_allocation_contexts(&mut history,&mut json,&mut owner,&mut heterogeneous,&mut proof,&mut recipe,&mut initialization,&mut epoch,cx)));
        (result,trace,fields,[history.growth_requests(),json.growth_requests(),owner.growth_requests(),heterogeneous.growth_requests(),proof.growth_requests(),recipe.growth_requests(),initialization.growth_requests(),epoch.growth_requests()])
    };
    let mut baseline=AllocationContext::new();
    let (loaded,trace,fields,old_streams)=load(&cold(),&mut baseline);
    assert_eq!(loaded.unwrap(),*expected);
    assert_eq!(&old_streams[..6],&[20,53690,41,6,3,3]);
    assert!(old_streams[6]>0);
    assert_eq!(old_streams[7],0,"real cold preflight retains history-domain epoch backing");
    assert_eq!(trace.len(),baseline.growth_requests());
    let node_growths=trace.iter().filter(|m|m.stage=="insert").collect::<Vec<_>>();
    assert!(node_growths.len()>=2);
    for marker in node_growths{
        assert!(marker.succeeded && marker.site==AllocationSite::OrderedMap);
        assert_eq!(marker.bytes%node_bytes,0);
        assert!((marker.bytes/node_bytes).is_power_of_two());
    }
    assert!(trace.iter().all(|m|m.succeeded));
    assert!(fields.iter().any(|r|r.field=="manifest.layers"));
    let cold_selected=selected_initialization_faults_for_test(&trace,&fields);
    let mut cold_attempts=0;
    eprintln!("P5_MANIFEST_COLD_PLAN reached={} selected={} actual_fields={fields:?} selected_ordinals={:?}",trace.len(),cold_selected.len(),cold_selected.iter().map(|i|i+1).collect::<Vec<_>>());
    for &i in &cold_selected{
        let marker=&trace[i];
        for sticky in [false,true]{
            if sticky && i!=0 && i+1!=trace.len() && marker.stage!="insert"{continue;}
            cold_attempts+=1;
            let handle=cold();
            let mut fault=AllocationContext::fail_nth_growth(std::num::NonZeroUsize::new(marker.ordinal).unwrap(),sticky);
            let (result,actual,_,_)=load(&handle,&mut fault);
            let failure=match result{
                Err(StoreError::PointerCodec(PointerCodecFailure::Allocation(failure)))=>failure,
                other=>panic!("real registry arena failed to refuse: {other:?}"),
            };
            assert_eq!((failure.kind,failure.site,failure.requested_bytes),(AllocationFailureKind::Injected,marker.site,Some(marker.bytes)));
            assert_eq!(fault.growth_requests(),marker.ordinal);
            assert_eq!(fault.first_failure(),Some(failure));
            assert_eq!(&actual[..i],&trace[..i]);
            assert_eq!(actual.len(),i+1);
            assert_eq!((actual[i].ordinal,actual[i].stage,actual[i].site,actual[i].bytes,actual[i].succeeded),
                (marker.ordinal,marker.stage,marker.site,marker.bytes,false));
            assert_eq!(registry_arena_physical(path),physical);
            let mut fresh=AllocationContext::new();
            let retry=if sticky{&mut fresh}else{&mut fault};
            let offset=retry.growth_requests();
            let (result,reached,_,streams)=load(&handle,retry);
            assert_eq!(result.unwrap(),*expected);
            assert_eq!(streams,old_streams);
            assert_eq!(reached.len(),trace.len());
            for (a,b) in reached.iter().zip(&trace){
                assert_eq!((a.ordinal-offset,a.stage,a.site,a.bytes,a.succeeded),(b.ordinal,b.stage,b.site,b.bytes,b.succeeded));
            }
            assert_eq!(retry.growth_requests(),offset+trace.len());
            assert_eq!(registry_arena_physical(path),physical);
        }
    }
    eprintln!("P5_MANIFEST_ARENA_COLD old_streams={old_streams:?} node={node_bytes} selected={}/{} actual_attempts={cold_attempts} actual_growths={trace:?} physical_unchanged=true",cold_selected.len(),trace.len());

    // Fork exact genuine saved bytes to independent rooted stores. Every
    // attempt starts from the same activated/pending proof history, then
    // warms only its own cache before the actual apply verification.
    let fork=||{
        let dir=tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
        let root=dir.path().join("store");
        std::fs::create_dir(&root).unwrap();
        for (name,bytes) in &physical {std::fs::write(root.join(name),bytes).unwrap();}
        let handle=ProductStore::open(&root).unwrap();
        assert_eq!(handle.load().unwrap(),*expected);
        assert_eq!(registry_arena_physical(&root),physical);
        (dir,handle)
    };
    let input=invoke("add",[("title".into(),DataValue::Text{value:"registry arena append".into()})].into());
    let operation="registry-arena-real-apply";
    let apply=|handle:&ProductStore,cx:&mut AllocationContext|{
        let mut proof=AllocationContext::new();
        let mut recipe=AllocationContext::new();
        let mut initialization=AllocationContext::new();
        let mut epoch=AllocationContext::new();
        let ((result,trace),fields)=with_arena_field_ranges_for_test(||with_arena_growths_for_test(cx,|cx|
            handle.apply_with_manifest_allocations_for_test(expected.revision,operation,&input,RuntimeLimits::default(),&mut proof,&mut recipe,&mut initialization,&mut epoch,cx)));
        (result,trace,fields,[proof.growth_requests(),recipe.growth_requests(),initialization.growth_requests(),epoch.growth_requests()])
    };
    let (_dir,control)=fork();
    let mut cx=AllocationContext::new();
    let (result,clone_trace,fields,old_cursors)=apply(&control,&mut cx);
    assert_eq!(&old_cursors[..2],&[4,4]);
    assert!(old_cursors[2]>0 && old_cursors[3]>0);
    let committed=result.unwrap();
    committed.assert_manifest_registry_canonical_for_test();
    assert_eq!(committed.revision,expected.revision+1);
    assert_eq!(committed.data.events.len(),expected.data.events.len()+1);
    assert_eq!(clone_trace.len(),cx.growth_requests());
    assert_eq!(clone_trace.first().unwrap().stage,"clone-backing");
    let keys=clone_trace.iter().filter(|m|m.stage=="clone-key").count();
    assert!(keys>=2);
    assert_eq!(clone_trace[0].bytes,keys*node_bytes);
    assert!(clone_trace[1..].iter().all(|m|matches!(m.stage,"clone-key"|"clone-value")));
    assert!(clone_trace.iter().all(|m|m.succeeded));
    assert!(fields.iter().any(|r|r.field=="manifest.layers"));
    let warm_selected=selected_initialization_faults_for_test(&clone_trace,&fields);
    eprintln!("P5_MANIFEST_APPLY_PLAN reached={} selected={} fields={fields:?} selected_ordinals={:?}",clone_trace.len(),warm_selected.len(),warm_selected.iter().map(|i|i+1).collect::<Vec<_>>());
    for &i in &warm_selected{
        let marker=&clone_trace[i];
        let (dir,handle)=fork();
        let root=dir.path().join("store");
        let mut fault=AllocationContext::fail_nth_growth(std::num::NonZeroUsize::new(marker.ordinal).unwrap(),false);
        let (result,actual,_,_)=apply(&handle,&mut fault);
        let failure=match result{
            Err(StoreError::PointerCodec(PointerCodecFailure::Allocation(failure)))=>failure,
            other=>panic!("warm registry clone did not refuse: {other:?}"),
        };
        assert_eq!((failure.kind,failure.site,failure.requested_bytes),(AllocationFailureKind::Injected,marker.site,Some(marker.bytes)));
        assert_eq!(fault.first_failure(),Some(failure));
        assert_eq!(fault.growth_requests(),marker.ordinal);
        assert_eq!(actual.len(),i+1);
        assert_eq!(&actual[..i],&clone_trace[..i]);
        assert_eq!((actual[i].ordinal,actual[i].stage,actual[i].site,actual[i].bytes,actual[i].succeeded),
            (marker.ordinal,marker.stage,marker.site,marker.bytes,false));
        assert_eq!(registry_arena_physical(&root),physical);
        assert_eq!(handle.load().unwrap(),*expected);
        assert!(!handle.load().unwrap().operations.contains_key(operation));
        let (result,reached,_,retry_cursors)=apply(&handle,&mut fault);
        assert_eq!(retry_cursors,old_cursors);
        assert_eq!(result.unwrap(),committed);
        assert_eq!(reached.len(),clone_trace.len());
        for (a,b) in reached.iter().zip(&clone_trace){
            assert_eq!((a.ordinal-marker.ordinal,a.stage,a.site,a.bytes,a.succeeded),
                (b.ordinal,b.stage,b.site,b.bytes,b.succeeded));
        }
        assert_eq!(fault.growth_requests(),marker.ordinal+clone_trace.len());
        assert_eq!(fault.first_failure(),Some(failure));
        assert_eq!(ProductStore::open(&root).unwrap().load().unwrap(),committed);
        let committed_bytes=registry_arena_physical(&root);
        let committed_growths=fault.growth_requests();
        let committed_failure=fault.first_failure();
        let (retry,observed,_,committed_cursors)=apply(&handle,&mut fault);
        assert_eq!(committed_cursors,[0,0,0,0]);
        assert_eq!(retry.unwrap(),committed);
        assert!(observed.is_empty());
        assert_eq!(fault.growth_requests(),committed_growths);
        assert_eq!(fault.first_failure(),committed_failure);
        assert_eq!(registry_arena_physical(&root),committed_bytes);
    }
    for i in [0,clone_trace.len()-1]{
        let marker=&clone_trace[i];
        let (dir,handle)=fork();
        let root=dir.path().join("store");
        let mut sticky=AllocationContext::fail_nth_growth(std::num::NonZeroUsize::new(marker.ordinal).unwrap(),true);
        let (result,actual,_,_)=apply(&handle,&mut sticky);
        let failure=match result{
            Err(StoreError::PointerCodec(PointerCodecFailure::Allocation(failure)))=>failure,
            other=>panic!("actual sticky warm manifest refusal: {other:?}"),
        };
        assert_eq!((failure.kind,failure.site,failure.requested_bytes),(AllocationFailureKind::Injected,marker.site,Some(marker.bytes)));
        assert_eq!(sticky.first_failure(),Some(failure));
        assert_eq!(actual.len(),i+1);
        assert_eq!(&actual[..i],&clone_trace[..i]);
        assert_eq!((actual[i].ordinal,actual[i].stage,actual[i].site,actual[i].bytes,actual[i].succeeded),
            (marker.ordinal,marker.stage,marker.site,marker.bytes,false));
        assert_eq!(registry_arena_physical(&root),physical);
        assert_eq!(handle.load().unwrap(),*expected);
        let (result,reached,_,streams)=apply(&handle,&mut AllocationContext::new());
        assert_eq!(reached,clone_trace);
        assert_eq!(streams,old_cursors);
        assert_eq!(result.unwrap(),committed);
        assert_eq!(ProductStore::open(&root).unwrap().load().unwrap(),committed);
    }
    eprintln!("P5_MANIFEST_ARENA_APPLY selected={}/{} actual_warm_clone={clone_trace:?} old_cursors={old_cursors:?} exact_retry=true",warm_selected.len(),clone_trace.len());
    assert_eq!(registry_arena_physical(path),physical);
}

#[test]
fn wrong_durable_target_frame_scope_and_missing_operation_coverage_refuse() {
    let (_dir, store, a, b) = setup_operable();
    let before = store.load().unwrap();
    let p = prepared(&store, &a, &b, "first");
    let e = engine(&store);
    let scene = scenario(
        &store,
        "experience",
        vec![SemanticInput::Observe {
            point: "result".into(),
        }],
    );
    for field in 0..4 {
        let mut wrong = scene.clone();
        match field {
            0 => wrong.clock_day += 1,
            1 => wrong.random_seed = 1,
            2 => wrong
                .session
                .values
                .insert(
                    "name_input".into(),
                    DataValue::Text {
                        value: "other".into(),
                    },
                )
                .map(|_| ())
                .unwrap_or(()),
            _ => wrong.seed.generation += 1,
        };
        assert!(e
            .accept_owned_scene(&store, &p, &wrong, Disclosure::Synthetic)
            .is_err());
    }
    let accepted = e
        .accept_owned_scene(&store, &p, &scene, Disclosure::Synthetic)
        .unwrap();
    let mut c = choice(
        &p,
        "accept",
        DecisionOutcome::Accept {
            artifact: p.target().artifact.program_digest.clone(),
        },
    );
    assert!(
        e.prepare_owned_choice(
            &store,
            p.clone(),
            c.clone(),
            vec![accepted.clone()],
            "first"
        )
        .is_err(),
        "Observe is not all-action coverage"
    );
    c.outcome = DecisionOutcome::KeepCurrent;
    assert!(e
        .prepare_owned_choice(
            &store,
            p.clone(),
            c.clone(),
            vec![accepted.clone()],
            "first"
        )
        .is_err());
    c.outcome = DecisionOutcome::Accept {
        artifact: b.artifact.program_digest.clone(),
    };
    assert!(e
        .prepare_owned_choice(
            &store,
            p.clone(),
            c.clone(),
            vec![accepted.clone()],
            "first"
        )
        .is_err());
    c.outcome = DecisionOutcome::Deferred;
    assert!(e
        .prepare_owned_rehearsed_choice(
            &store,
            p.clone(),
            c.clone(),
            vec![accepted.clone()],
            &[],
            "record"
        )
        .is_err());
    let current = e
        .accept_owned_current_scene(&store, &p, &scene, Disclosure::Synthetic)
        .unwrap();
    c.scope.excluded_records.push(row(&before.data, "live"));
    assert!(e
        .prepare_owned_rehearsed_choice(
            &store,
            p.clone(),
            c,
            vec![current, accepted],
            &[],
            "record"
        )
        .is_err());
    assert_eq!(store.load().unwrap(), before);
}
#[test]
fn first_owned_faults_and_concurrent_writer_never_double_initialize() {
    use product_store::FaultPoint;
    for recording in [false, true] {
        for fault in [
            FaultPoint::AfterObject,
            FaultPoint::BeforePointer,
            FaultPoint::AfterPointer,
        ] {
            let (_dir, store, a, b) = setup_operable();
            let before = store.load().unwrap();
            let p = prepared(&store, &a, &b, "faulted");
            let change = if recording {
                pending_choice(&store, &p, "pending", "record", DecisionOutcome::Deferred)
            } else {
                accept_choice(&store, &p, "accepted")
            };
            let e = engine(&store);
            assert!(e.adopt_owned_with_fault(&store, &change, fault).is_err());
            let reopened = ProductStore::open(_dir.path().join("store")).unwrap();
            if fault == FaultPoint::AfterPointer {
                assert_eq!(reopened.load().unwrap().revision, before.revision + 1);
            } else {
                assert_eq!(reopened.load().unwrap(), before);
            }
            let after = e.adopt(&reopened, &change).unwrap();
            assert_eq!(after.revision, before.revision + 1);
            assert_eq!(
                after.owned_scope().unwrap().initializations.len(),
                if recording { 0 } else { 1 }
            );
            assert_eq!(e.adopt(&reopened, &change).unwrap(), after);
        }
    }
    let (_dir, store, a, b) = setup_operable();
    let p = prepared(&store, &a, &b, "stale");
    let change = accept_choice(&store, &p, "accepted");
    let other = ProductStore::open(_dir.path().join("store")).unwrap();
    apply_store(
        &other,
        "concurrent",
        SemanticInput::AdvanceClock { days: 1 },
    );
    let changed = other.load().unwrap();
    assert!(engine(&store).adopt(&store, &change).is_err());
    assert_eq!(store.load().unwrap(), changed);
}
#[test]
fn packages_are_checked_before_publication_and_on_exact_retry() {
    for recording in [false, true] {
        let (dir, store, a, b) = setup_operable();
        let p = prepared(&store, &a, &b, "packages");
        let change = if recording {
            pending_choice(&store, &p, "pending", "record", DecisionOutcome::Deferred)
        } else {
            accept_choice(&store, &p, "accepted")
        };
        let before = store.load().unwrap();
        let mapping = change.plan().evidence[0].clone();
        let path = dir
            .path()
            .join("store")
            .join(format!("extension-{}.json", mapping.as_str()));
        let bytes = std::fs::read(&path).unwrap();
        std::fs::write(&path, b"corrupt package").unwrap();
        assert!(engine(&store).adopt(&store, &change).is_err());
        assert_eq!(store.load().unwrap(), before);
        std::fs::write(&path, &bytes).unwrap();
        let after = engine(&store).adopt(&store, &change).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(engine(&store).adopt(&store, &change).is_err());
        assert_eq!(store.load().unwrap(), after);
        std::fs::write(&path, &bytes).unwrap();
        assert_eq!(engine(&store).adopt(&store, &change).unwrap(), after);
        let bundle = IntentArchive::new(store.clone())
            .export_for(&after)
            .unwrap();
        let raw = serde_json::to_value(&bundle).unwrap();
        for kind in 0..3 {
            let mut wrong = raw.clone();
            let objects = wrong["objects"].as_array_mut().unwrap();
            if kind == 0 {
                objects.pop();
            } else if kind == 1 {
                objects.push(objects[0].clone());
            } else {
                objects[0]["bytes"] = serde_json::json!([123, 125]);
            }
            let wrong: IntentionBundle = serde_json::from_value(wrong).unwrap();
            assert!(validate_bundle(&after, &wrong).is_err());
        }
    }
}
#[test]
fn failed_candidate_intention_blocks_activation_but_honest_pending_recording_checks_current() {
    let (_dir, store, a, b) = setup_operable();
    let e = engine(&store);
    let before = store.load().unwrap();
    let live = row(&before.data, "live");
    let material = before
        .data
        .records
        .iter()
        .find(|r| r.entity == "material")
        .unwrap();
    let material = reference(&RecordRef {
        entity: material.entity.clone(),
        record: material.id.clone(),
    });
    let args = || {
        [
            ("material".into(), material.clone()),
            (
                "note".into(),
                DataValue::Text {
                    value: "observed correction".into(),
                },
            ),
        ]
        .into()
    };
    let input = scenario(
        &store,
        "ordinary-observed",
        vec![
            invoke("begin", [("job".into(), reference(&live))].into()),
            invoke("withdraw", args()),
            invoke("arrive", args()),
            SemanticInput::Observe {
                point: "result".into(),
            },
        ],
    );
    let scene = e
        .accept_current_scene(&before, &input, Disclosure::Synthetic)
        .unwrap();
    let ordinary = Choice {
        id: "observed-promise".into(),
        request: "Preserve this complete observed result".into(),
        rationale: None,
        scope: DecisionScope {
            operations: ["begin".into(), "withdraw".into(), "arrive".into()].into(),
            population: Population::All,
            conditions: Values::new(),
            excluded_records: vec![],
            unknowns: vec![],
        },
        outcome: DecisionOutcome::KeepCurrent,
        obligations: vec![],
        binding: IntentionBinding::ObservedOutcome,
    };
    let c = e
        .prepare_choice(&store, &a, ordinary, vec![scene], "keep-observed")
        .unwrap();
    e.adopt(&store, &c).unwrap();
    let request = operable_request(&store, &a, &b);
    let accepted = lifecycle(&store, &b, &request);
    let (p, report) = e
        .prepare_owned_change(
            &store,
            &b,
            &request,
            &accepted,
            "diagnostic",
            ProofBudget::default(),
            cancel(),
        )
        .unwrap();
    assert_ne!(
        report.disposition,
        CheckDisposition::Ready,
        "the candidate resumes active work while the retained baseline outcome is ready"
    );
    let before = store.load().unwrap();
    assert!(e
        .prepare_owned_choice(
            &store,
            p.clone(),
            choice(
                &p,
                "accept",
                DecisionOutcome::Accept {
                    artifact: p.target().artifact.program_digest.clone()
                }
            ),
            action_scenes(&store, &p),
            "diagnostic"
        )
        .is_err());
    assert_eq!(store.load().unwrap(), before);
    let record = pending_choice(
        &store,
        &p,
        "honest-pending",
        "record-diagnostic",
        DecisionOutcome::NeitherFits,
    );
    let after = e.adopt(&store, &record).unwrap();
    assert_eq!(after.data, before.data);
    assert_eq!(after.active_revision, before.active_revision);
    assert_eq!(
        e.check_current(&after).unwrap().disposition,
        CheckDisposition::Ready
    );
    assert!(after
        .decisions
        .decisions
        .contains(&before.decisions.decisions[0]));
}
#[test]
fn same_operation_changed_choice_conflicts_and_cancelled_preparation_cannot_save() {
    for recording in [false, true] {
        let (_dir, store, a, b) = setup_operable();
        let p = prepared(&store, &a, &b, "same-operation");
        let first = if recording {
            pending_choice(
                &store,
                &p,
                "first",
                "same-record",
                DecisionOutcome::Deferred,
            )
        } else {
            accept_choice(&store, &p, "first")
        };
        let second = if recording {
            pending_choice(
                &store,
                &p,
                "second",
                "same-record",
                DecisionOutcome::NeitherFits,
            )
        } else {
            accept_choice(&store, &p, "second")
        };
        let after = engine(&store).adopt(&store, &first).unwrap();
        assert!(engine(&store).adopt(&store, &second).is_err());
        assert_eq!(store.load().unwrap(), after);
    }
    let (_dir, store, a, b) = setup_operable();
    let before = store.load().unwrap();
    let r = operable_request(&store, &a, &b);
    let accepted = lifecycle(&store, &b, &r);
    let token = cancel();
    token.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(engine(&store)
        .prepare_owned_change(
            &store,
            &b,
            &r,
            &accepted,
            "cancelled",
            ProofBudget::default(),
            token
        )
        .is_err());
    assert!(engine(&store)
        .prepare_owned_change(
            &store,
            &b,
            &r,
            &accepted,
            "small",
            ProofBudget {
                units: 1,
                elapsed_millis: 60_000
            },
            cancel()
        )
        .is_err());
    let token = cancel();
    let (p, _) = engine(&store)
        .prepare_owned_change(
            &store,
            &b,
            &r,
            &accepted,
            "cancel-later",
            ProofBudget::default(),
            token.clone(),
        )
        .unwrap();
    let change = accept_choice(&store, &p, "accept");
    token.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(engine(&store).adopt(&store, &change).is_err());
    assert_eq!(store.load().unwrap(), before);
}
#[test]
fn retry_finishes_required_sync_barriers_before_reporting_success() {
    let (dir, store, a, b) = setup_operable();
    let p = prepared(&store, &a, &b, "sync");
    let change = pending_choice(&store, &p, "pending", "record", DecisionOutcome::Deferred);
    assert!(engine(&store)
        .adopt_owned_with_fault(&store, &change, product_store::FaultPoint::AfterPointer)
        .is_err());
    let visible = store.load().unwrap();
    let fault = product_store::file_sync_testing::fail(dir.path().join("store").join("CURRENT"));
    assert!(engine(&store).adopt(&store, &change).is_err());
    assert_eq!(fault.attempts(), 1);
    assert_eq!(store.load().unwrap(), visible);
    drop(fault);
    assert_eq!(engine(&store).adopt(&store, &change).unwrap(), visible);
}
#[test]
fn prepared_context_rejects_unbound_graph_target_and_inflight_cancellation() {
    let (_dir, store, a, b) = setup_operable();
    let request = operable_request(&store, &a, &b);
    let life = lifecycle(&store, &b, &request);
    let token = cancel();
    let (p, _) = engine(&store)
        .prepare_owned_change(
            &store,
            &b,
            &request,
            &life,
            "graph",
            ProofBudget::default(),
            token.clone(),
        )
        .unwrap();
    let change = pending_choice(&store, &p, "pending", "record", DecisionOutcome::Deferred);
    let (context, graph) = engine(&store).owned_context_for_test(&change).unwrap();
    let original = scenario(
        &store,
        "context",
        vec![SemanticInput::Observe {
            point: "result".into(),
        }],
    );
    let (_, projected) = context
        .project_owned_scenario(&a, &original, p.target())
        .unwrap();
    let runtime = product_runtime::LocalRuntime::default();
    let mut wrong = graph.clone();
    wrong.revision += 1;
    assert!(product_decisions::execute_admitted(
        &runtime,
        p.target(),
        &projected,
        &wrong,
        RuntimeLimits::default(),
        "wrong-graph",
        Some(&context)
    )
    .is_err());
    assert!(
        context.admit_target(p.target()).is_err(),
        "recording may only save unchanged current"
    );
    assert!(context.admit_target(&b).is_err());
    let admission = context
        .begin_replay(p.target(), &projected, &graph, cancel())
        .unwrap()
        .unwrap();
    token.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(
        admission
            .validate_seed(p.target(), &projected.seed, projected.clock_day)
            .is_err(),
        "preparation cancellation stays live inside the same run meter"
    );
    assert_eq!(store.load().unwrap(), *p.basis());
}
#[test]
fn simultaneous_owned_recordings_publish_at_most_one_checkpoint() {
    let (_dir, store, a, b) = setup_operable();
    let before = store.load().unwrap();
    let p = prepared(&store, &a, &b, "concurrent-recipe");
    let a = pending_choice(&store, &p, "one", "record-one", DecisionOutcome::Deferred);
    let b = pending_choice(
        &store,
        &p,
        "two",
        "record-two",
        DecisionOutcome::NeitherFits,
    );
    let barrier = std::sync::Barrier::new(3);
    let results = std::thread::scope(|scope| {
        let first = scope.spawn(|| {
            barrier.wait();
            engine(&store).adopt(&store, &a)
        });
        let second = scope.spawn(|| {
            barrier.wait();
            engine(&store).adopt(&store, &b)
        });
        barrier.wait();
        [first.join().unwrap(), second.join().unwrap()]
    });
    assert_eq!(
        results.iter().filter(|r| r.is_ok()).count(),
        1,
        "{results:?}"
    );
    let after = store.load().unwrap();
    assert_eq!(after.revision, before.revision + 1);
    assert_eq!(after.data, before.data);
    assert_eq!(after.owned_scope().unwrap().rehearsals.len(), 1);
    IntentArchive::new(store.clone())
        .export_for(&after)
        .unwrap();
}
#[test]
fn owned_paired_witness_borrowed_counterparts_match_frozen_clone_oracle() {
    let (dir, store, a, b) = setup_operable();
    let root = dir.path().join("store");
    let before = store.load().unwrap();
    let p = prepared(&store, &a, &b, "paired-borrow-recipe");
    let e = engine(&store);
    let original = scenario(&store, "paired-borrow-frame", vec![SemanticInput::Observe {point:"result".into()}]);
    let left = e.accept_owned_current_scene(&store, &p, &original, Disclosure::Synthetic).unwrap();
    let right = e.accept_owned_scene(&store, &p, &original, Disclosure::Synthetic).unwrap();
    assert_ne!(left.program(), right.program());
    assert_ne!(left.scenario().seed, right.scenario().seed);
    let real_scenes = vec![left.clone(), right.clone()];
    assert_eq!(owned_pair_frozen_oracle_for_test(&real_scenes, right.program(), right.scenario()), (Some(1),Some(1)));
    assert_eq!(owned_pair_frozen_oracle_for_test(&real_scenes, left.program(), right.scenario()), (None,Some(0)));
    assert_eq!(owned_pair_frozen_oracle_for_test(&real_scenes, right.program(), left.scenario()), (None,Some(1)));
    let duplicate_controls = vec![right.clone(),left.clone(),right.clone()];
    // Test-only lookup controls: duplicated actual accepted bodies are not
    // staged or asserted to be a valid distinct durable witness.
    assert_eq!(owned_pair_frozen_oracle_for_test(&duplicate_controls, right.program(), right.scenario()), (Some(0),Some(0)));

    let target = right.scenario();
    let mut seed_only = target.clone();
    seed_only.seed.generation += 1;
    assert_eq!(owned_pair_frozen_oracle_for_test(&real_scenes, right.program(), &seed_only), (None,Some(1)));
    // Independent frozen comparisons with single-field mutations. These
    // intentionally changed input frames never become accepted or persisted.
    let expected_count = right.observations().iter().find(|o|o.point=="result").unwrap().values["ready_count"].clone();
    let validity = AcceptedProperty {
        id:"observed-count".into(),description:"Actual observed result count".into(),
        predicate:PropertyPredicate::Equal {
            left:PropertyTerm::Observed {point:"result".into(),observable:"ready_count".into(),value_type:Type::Integer},
            right:PropertyTerm::Literal {value_type:Type::Integer,value:expected_count},
        },
    };
    let changes: [(&str, fn(&mut ScenarioSpec));7] = [
        ("version",|v|v.version+=1),
        ("id",|v|v.id.push_str("-changed")),
        ("label",|v|v.label.push_str(" changed")),
        ("session.view",|v|v.session.view.push_str("-changed")),
        ("clock_day",|v|v.clock_day+=1),
        ("random_seed",|v|v.random_seed+=1),
        ("inputs",|v|v.inputs.push(SemanticInput::Observe {point:"extra".into()})),
    ];
    for (field,change) in changes {
        let mut changed=target.clone();change(&mut changed);
        assert_eq!(owned_pair_frozen_oracle_for_test(&real_scenes,right.program(),&changed),(None,None),"{field}");
    }
    let mut changed=target.clone();changed.validity.push(validity);
    assert_eq!(owned_pair_frozen_oracle_for_test(&real_scenes,right.program(),&changed),(None,None),"validity");

    // A separately executed, accepted but mismatched scenario must still
    // fail the actual prepare route before creating or publishing any package.
    let mut other=original.clone();
    other.id="independent-other-frame".into();
    let different=e.accept_owned_scene(&store,&p,&other,Disclosure::Synthetic).unwrap();
    let physical = || std::fs::read_dir(&root).unwrap().map(|entry|entry.unwrap()).filter_map(|entry|{
        let name=entry.file_name().into_string().unwrap();
        if name=="CURRENT" || name.ends_with(".json") {
            Some((name,std::fs::read(entry.path()).unwrap()))
        }else{None}
    }).collect::<std::collections::BTreeMap<_,_>>();
    let prior_files=physical();
    let (refused,failed_pair)=with_owned_pair_lookups_for_test(||e.prepare_owned_rehearsed_choice(
        &store,p.clone(),choice(&p,"pending-borrow-pair",DecisionOutcome::Deferred),vec![left.clone(),different],
        &[],"record-borrow-pair"));
    assert!(matches!(refused,Err(DecisionError::Invalid(ref message)) if message=="owned recording scene has no exact counterpart"));
    assert_eq!((failed_pair.exact_hits,failed_pair.exact_misses,failed_pair.except_seed_hits,failed_pair.except_seed_misses),(0,1,0,0));
    assert_eq!(physical(),prior_files);
    assert_eq!(store.load().unwrap(),before);

    let (change,preparation)=with_owned_pair_lookups_for_test(||e.prepare_owned_rehearsed_choice(
        &store,p.clone(),choice(&p,"pending-borrow-pair",DecisionOutcome::Deferred),real_scenes.clone(),
        &[],"record-borrow-pair").unwrap());
    assert_eq!((preparation.exact_hits,preparation.exact_misses),(2,0));
    assert_eq!(store.load().unwrap(),before);
    let (after,publication)=with_owned_pair_lookups_for_test(||e.adopt(&store,&change).unwrap());
    assert_eq!(publication.exact_misses+publication.except_seed_misses,0);
    assert!(publication.except_seed_hits>=2,"locked destination validation must reach actual borrowed archive pairing");
    assert_eq!(after.data,before.data);
    assert_eq!(after.active_revision,before.active_revision);
    let state=after.owned_scope().unwrap();
    assert!(state.layers.is_empty() && state.correspondences.is_empty());
    assert_eq!(state.rehearsals.len(),1);
    let (key,proof)=state.rehearsals.iter().next().unwrap();
    assert_eq!(key,&proof.identity().unwrap());
    let decision=after.decisions.decisions.iter().find(|d|d.id=="pending-borrow-pair").unwrap();
    assert_eq!(decision.status,DecisionStatus::Pending);
    assert_eq!(decision.scenarios,real_scenes.iter().map(|s|s.scenario().identity().unwrap()).collect::<Vec<_>>());
    assert_eq!(proof.witnesses.get(&decision.id),Some(&decision.witness));
    let empty: Vec<OwnedCorrespondenceV2> = vec![];
    let old_recording=canonical_digest(IdentityDomain::Adoption,&("owned-rehearsal-recording/2",&(proof,&empty))).unwrap();
    let old_request=canonical_digest(IdentityDomain::Adoption,&("owned-decision-recording/2",&(change.plan(),&after.decisions,old_recording))).unwrap();
    let receipt=&after.operations["record-borrow-pair"];
    assert_eq!(receipt.request,old_request);
    assert_eq!(receipt.revision,after.revision);

    let committed=physical();
    let cold=ProductStore::open(&root).unwrap();
    assert_eq!(cold.load().unwrap(),after);
    let archive=IntentArchive::new(cold.clone());
    let (bundle,export)=with_owned_pair_lookups_for_test(||archive.export_for(&after).unwrap());
    assert!(export.except_seed_hits>=2 && export.except_seed_misses==0);
    assert_eq!(archive.accepted_scenes(decision).unwrap(),real_scenes);
    assert_eq!(canonical_bytes(&IntentArchive::new(store.clone()).export_for(&after).unwrap()).unwrap(), canonical_bytes(&bundle).unwrap());
    let (retry,retry_lookup)=with_owned_pair_lookups_for_test(||engine(&cold).adopt(&cold,&change).unwrap());
    assert_eq!(retry,after);
    assert_eq!(retry.operations["record-borrow-pair"],*receipt);
    assert!(retry_lookup.except_seed_hits>=2 && retry_lookup.except_seed_misses==0);
    assert_eq!(physical(),committed);
    assert_eq!(ProductStore::open(&root).unwrap().load().unwrap(),after);
    eprintln!("P5_OWNED_PAIR_BORROW_ORACLE fields=8 seed_only=except_seed first_match=0 preprepare={preparation:?} mismatch={failed_pair:?} publication={publication:?} export={export:?} retry={retry_lookup:?} legacy_request_equal=true cold_physical_equal=true native_correspondences=0");
}

#[test]
fn independently_real_but_mismatched_pairs_and_other_recipe_scenes_refuse() {
    let (_dir, store, a, b) = setup_operable();
    let before = store.load().unwrap();
    let request = operable_request(&store, &a, &b);
    assert!(engine(&store)
        .prepare_owned_change(
            &store,
            &b,
            &request,
            &lifecycle(&store, &b, &request),
            "one", // already used by a real business operation
            ProofBudget::default(),
            cancel(),
        )
        .is_err());
    assert_eq!(store.load().unwrap(), before);
    let p = prepared(&store, &a, &b, "recipe-one");
    let other = prepared(&store, &a, &b, "recipe-two");
    let e = engine(&store);
    let first = scenario(
        &store,
        "first-scene",
        vec![SemanticInput::Observe {
            point: "result".into(),
        }],
    );
    let second = scenario(
        &store,
        "second-scene",
        vec![SemanticInput::Observe {
            point: "result".into(),
        }],
    );
    let left = e
        .accept_owned_current_scene(&store, &p, &first, Disclosure::Synthetic)
        .unwrap();
    let right = e
        .accept_owned_scene(&store, &p, &second, Disclosure::Synthetic)
        .unwrap();
    assert!(e
        .prepare_owned_rehearsed_choice(
            &store,
            p.clone(),
            choice(&p, "pending", DecisionOutcome::Deferred),
            vec![left, right],
            &[],
            "record"
        )
        .is_err());
    let foreign = e
        .accept_owned_scene(&store, &other, &first, Disclosure::Synthetic)
        .unwrap();
    let accepted = choice(
        &p,
        "accept",
        DecisionOutcome::Accept {
            artifact: p.target().artifact.program_digest.clone(),
        },
    );
    let mut scenes = action_scenes(&store, &p);
    assert!(e
        .prepare_owned_choice(
            &store,
            p.clone(),
            accepted.clone(),
            scenes.clone(),
            p.operation_id(),
        )
        .is_ok());
    scenes.push(foreign);
    assert!(e
        .prepare_owned_choice(&store, p.clone(), accepted, scenes, p.operation_id(),)
        .is_err());
    assert_eq!(store.load().unwrap(), before);
}
#[cfg(unix)]
#[test]
fn replaced_store_path_cannot_receive_an_old_verified_choice() {
    let (dir, store, a, b) = setup_operable();
    let p = prepared(&store, &a, &b, "replace");
    let change = pending_choice(&store, &p, "pending", "record", DecisionOutcome::Deferred);
    let before = store.load().unwrap();
    std::fs::rename(dir.path().join("store"), dir.path().join("old-store")).unwrap();
    let replacement = ProductStore::create(dir.path().join("store"), &a, 20000).unwrap();
    let fresh = replacement.load().unwrap();
    assert!(engine(&store).adopt(&store, &change).is_err());
    assert_eq!(replacement.load().unwrap(), fresh);
    assert_eq!(
        ProductStore::open(dir.path().join("old-store"))
            .unwrap()
            .load()
            .unwrap(),
        before
    );
}

#[test]
fn selected_owned_choice_covers_create_and_existing_record_actions() {
    let (_dir, store, a, b) = setup_operable();
    apply_store(
        &store,
        "add-unselected",
        invoke("add", [("title".into(), text_value("unselected"))].into()),
    );
    let before = store.load().unwrap();
    let mut request = operable_request(&store, &a, &b);
    request.population = ScopePopulation::SelectedUnfinished {
        records: vec![row(&before.data, "live"), row(&before.data, "complete-me")],
    };
    let e = engine(&store);
    let (prepared, report) = e
        .prepare_owned_change(
            &store,
            &b,
            &request,
            &lifecycle(&store, &b, &request),
            "selected-owned",
            ProofBudget::default(),
            cancel(),
        )
        .unwrap();
    assert_eq!(report.disposition, CheckDisposition::Ready);
    let scenes = action_scenes(&store, &prepared);
    let chosen = choice(
        &prepared,
        "selected-choice",
        DecisionOutcome::Accept {
            artifact: prepared.target().artifact.program_digest.clone(),
        },
    );
    let verified = e
        .prepare_owned_choice(
            &store,
            prepared.clone(),
            chosen,
            scenes,
            prepared.operation_id(),
        )
        .expect("all actually exercised owned actions must support the selected-existing cohort");
    let outside = verified
        .report()
        .checks
        .iter()
        .find(|c| c.scope == ScopeMatch::Outside)
        .expect("pure create stays Outside");
    assert_eq!(outside.state, CheckState::Outside);
    let evidence = outside
        .evidence
        .as_ref()
        .expect("boundary coverage retains actual replay evidence");
    assert!(verified
        .report()
        .runs
        .iter()
        .any(|run| run.identity().as_ref() == Ok(evidence) && run.binding == outside.binding));
    let adopted = e.adopt(&store, &verified).unwrap();
    assert_eq!(
        e.check_current(&adopted).unwrap().disposition,
        CheckDisposition::Ready
    );
    assert_eq!(
        adopted.decisions.decisions.last().unwrap().scope,
        prepared.scope()
    );
    assert_live_population_behavior(&store, true, false);
    let (_dir, restored) = recover(&store);
    assert_eq!(
        engine(&restored)
            .check_current(&restored.load().unwrap())
            .unwrap()
            .disposition,
        CheckDisposition::Ready
    );
}

fn prepare_population(
    store: &ProductStore,
    a: &CapturedProgram,
    b: &CapturedProgram,
    population: ScopePopulation,
    excluded_records: Vec<RecordRef>,
    operation: &str,
) -> PreparedOwnedScopedChangeV2 {
    let mut request = operable_request(store, a, b);
    request.population = population;
    request.excluded_records = excluded_records;
    engine(store)
        .prepare_owned_change(
            store,
            b,
            &request,
            &lifecycle(store, b, &request),
            operation,
            ProofBudget::default(),
            cancel(),
        )
        .unwrap()
        .0
}

// Discover generated references by actually executing the common factual prefix.
// This is only test input construction. Each final scene is independently
// accepted and replayed through the production owned preparation afterward.
fn prefix_data(store: &ProductStore, inputs: &[SemanticInput]) -> DataSnapshot {
    let current = store.load().unwrap();
    let original = scenario(store, "discover-prefix-references", inputs.to_vec());
    let runtime = product_runtime::LocalRuntime::default();
    let mut run = runtime
        .start(
            current.program().unwrap(),
            &original.seed,
            &original.session,
            original.clock_day,
            original.random_seed,
            RuntimeLimits::default(),
        )
        .unwrap();
    for (input, operation) in inputs.iter().zip(original.replay_operation_ids().unwrap()) {
        runtime.apply(&mut run, input, &operation).unwrap();
    }
    runtime.data(&run).clone()
}

fn future_action_scenes(
    store: &ProductStore,
    prepared: &PreparedOwnedScopedChangeV2,
) -> Vec<AcceptedScene> {
    let add = invoke("add", [("title".into(), text_value("future"))].into());
    let created = prefix_data(store, std::slice::from_ref(&add));
    let future = row(&created, "future");
    let register = invoke(
        "register",
        [
            ("owner".into(), reference(&future)),
            ("name".into(), text_value("material")),
        ]
        .into(),
    );
    let registered = prefix_data(store, &[add.clone(), register.clone()]);
    let material = registered
        .records
        .iter()
        .find(|r| r.entity == "material")
        .unwrap();
    let material = reference(&RecordRef {
        entity: material.entity.clone(),
        record: material.id.clone(),
    });
    let link = registered
        .records
        .iter()
        .find(|r| r.entity == "requirement" && r.values.get("job") == Some(&reference(&future)))
        .unwrap();
    let link = reference(&RecordRef {
        entity: link.entity.clone(),
        record: link.id.clone(),
    });
    let begin = invoke("begin", [("job".into(), reference(&future))].into());
    let withdraw = invoke(
        "withdraw",
        [
            ("material".into(), material.clone()),
            ("note".into(), text_value("future departure")),
        ]
        .into(),
    );
    let arrive = invoke(
        "arrive",
        [
            ("material".into(), material),
            ("note".into(), text_value("future arrival")),
        ]
        .into(),
    );
    [
        ("add", vec![add.clone()]),
        (
            "complete",
            vec![
                add.clone(),
                invoke("complete", [("job".into(), reference(&future))].into()),
            ],
        ),
        ("begin", vec![add.clone(), begin.clone()]),
        ("register", vec![add.clone(), register.clone()]),
        (
            "remove",
            vec![
                add.clone(),
                register.clone(),
                invoke("remove", [("link".into(), link)].into()),
            ],
        ),
        (
            "withdraw",
            vec![
                add.clone(),
                register.clone(),
                begin.clone(),
                withdraw.clone(),
            ],
        ),
        ("arrive", vec![add, register, begin, withdraw, arrive]),
    ]
    .into_iter()
    .map(|(action, mut inputs)| {
        inputs.push(SemanticInput::Observe {
            point: "result".into(),
        });
        engine(store)
            .accept_owned_scene(
                store,
                prepared,
                &scenario(store, &format!("future-{action}"), inputs),
                Disclosure::Synthetic,
            )
            .unwrap()
    })
    .collect()
}
fn text_value(value: &str) -> DataValue {
    DataValue::Text {
        value: value.into(),
    }
}
fn adopt_scenes(
    store: &ProductStore,
    prepared: &PreparedOwnedScopedChangeV2,
    scenes: Vec<AcceptedScene>,
) -> product_store::ProjectSnapshot {
    let selected = choice(
        prepared,
        "population-choice",
        DecisionOutcome::Accept {
            artifact: prepared.target().artifact.program_digest.clone(),
        },
    );
    let e = engine(store);
    let change = e
        .prepare_owned_choice(
            store,
            prepared.clone(),
            selected,
            scenes,
            prepared.operation_id(),
        )
        .unwrap();
    e.adopt(store, &change).unwrap()
}

#[test]
fn future_owned_choice_covers_actions_on_actually_created_roots() {
    let (_dir, store, a, b) = setup_operable();
    let before = store.load().unwrap();
    let prepared = prepare_population(
        &store,
        &a,
        &b,
        ScopePopulation::FutureWork,
        vec![],
        "future-owned",
    );
    let scenes = future_action_scenes(&store, &prepared);
    assert_eq!(store.load().unwrap(), before);
    let adopted = adopt_scenes(&store, &prepared, scenes);
    assert_eq!(
        adopted.decisions.decisions.last().unwrap().scope,
        prepared.scope()
    );
    assert_eq!(
        engine(&store).check_current(&adopted).unwrap().disposition,
        CheckDisposition::Ready
    );
    assert_live_population_behavior(&store, false, true);
    let (_dir, restored) = recover(&store);
    assert_eq!(
        engine(&restored)
            .check_current(&restored.load().unwrap())
            .unwrap()
            .disposition,
        CheckDisposition::Ready
    );
}

#[test]
fn future_and_selected_owned_choice_preserves_frozen_exclusions() {
    let (_dir, store, a, b) = setup_operable();
    apply_store(
        &store,
        "add-excluded",
        invoke("add", [("title".into(), text_value("unselected"))].into()),
    );
    let before = store.load().unwrap();
    let excluded = vec![
        row(&before.data, "unselected"),
        row(&before.data, "finished"),
    ];
    let prepared = prepare_population(
        &store,
        &a,
        &b,
        ScopePopulation::All,
        excluded.clone(),
        "combined-owned",
    );
    let adopted = adopt_scenes(&store, &prepared, action_scenes(&store, &prepared));
    assert_eq!(
        adopted.decisions.decisions.last().unwrap().scope,
        prepared.scope()
    );
    assert_eq!(prepared.scope().excluded_records, excluded);
    assert_eq!(prepared.scope().population, Population::All);
    assert_eq!(
        engine(&store).check_current(&adopted).unwrap().disposition,
        CheckDisposition::Ready
    );
    assert_eq!(adopted.data.events, before.data.events);
    for old in &before.data.records {
        let actual = adopted
            .data
            .records
            .iter()
            .find(|r| r.entity == old.entity && r.id == old.id)
            .unwrap();
        assert_eq!(actual.revision, old.revision);
        for (key, value) in &old.values {
            assert_eq!(actual.values.get(key), Some(value));
        }
    }
    assert_live_population_behavior(&store, true, true);
    let (_dir, restored) = recover(&store);
    assert_eq!(
        engine(&restored)
            .check_current(&restored.load().unwrap())
            .unwrap()
            .disposition,
        CheckDisposition::Ready
    );
}

#[test]
fn selected_owned_choice_refuses_unexecuted_and_new_record_only_actions() {
    let (_dir, store, a, b) = setup_operable();
    let before = store.load().unwrap();
    let prepared = prepare_population(
        &store,
        &a,
        &b,
        ScopePopulation::SelectedUnfinished {
            records: vec![row(&before.data, "live"), row(&before.data, "complete-me")],
        },
        vec![],
        "selected-coverage-negatives",
    );
    let selected = choice(
        &prepared,
        "selected-negatives",
        DecisionOutcome::Accept {
            artifact: prepared.target().artifact.program_digest.clone(),
        },
    );
    for missing in ["add", "begin"] {
        let scenes: Vec<_> = action_scenes(&store, &prepared)
            .into_iter()
            .filter(|scene| scene.scenario().id != missing)
            .collect();
        let error = engine(&store)
            .prepare_owned_choice(
                &store,
                prepared.clone(),
                selected.clone(),
                scenes,
                prepared.operation_id(),
            )
            .err()
            .expect("an unexecuted action cannot gain boundary coverage")
            .to_string();
        let coverage = error
            .split("No applicable independently replayed accepted scene covers operation(s): ")
            .nth(1)
            .expect("failure must be the real coverage gate");
        assert!(
            coverage.split('"').next().unwrap().contains(missing),
            "{error}"
        );
        assert_eq!(store.load().unwrap(), before);
    }
    let mut scenes: Vec<_> = action_scenes(&store, &prepared)
        .into_iter()
        .filter(|scene| scene.scenario().id != "complete")
        .collect();
    let outside_complete = future_action_scenes(&store, &prepared)
        .into_iter()
        .find(|scene| scene.scenario().id == "future-complete")
        .unwrap();
    scenes.push(outside_complete);
    let error = engine(&store)
        .prepare_owned_choice(
            &store,
            prepared.clone(),
            selected,
            scenes,
            prepared.operation_id(),
        )
        .err()
        .expect("completing a newly created root is not coverage for the existing selection")
        .to_string();
    let coverage = error
        .split("No applicable independently replayed accepted scene covers operation(s): ")
        .nth(1)
        .unwrap();
    assert!(
        coverage.split('"').next().unwrap().contains("complete"),
        "{error}"
    );
    assert_eq!(store.load().unwrap(), before);
}

#[test]
fn selected_owned_boundary_evidence_cannot_outlive_its_exact_basis() {
    let (_dir, store, a, b) = setup_operable();
    let before = store.load().unwrap();
    let prepared = prepare_population(
        &store,
        &a,
        &b,
        ScopePopulation::SelectedUnfinished {
            records: vec![row(&before.data, "live"), row(&before.data, "complete-me")],
        },
        vec![],
        "selected-stale",
    );
    let scenes = action_scenes(&store, &prepared);
    apply_store(
        &store,
        "intervening-work",
        invoke("add", [("title".into(), text_value("intervening"))].into()),
    );
    let current = store.load().unwrap();
    let selected = choice(
        &prepared,
        "stale-choice",
        DecisionOutcome::Accept {
            artifact: prepared.target().artifact.program_digest.clone(),
        },
    );
    let error = engine(&store)
        .prepare_owned_choice(
            &store,
            prepared.clone(),
            selected,
            scenes,
            prepared.operation_id(),
        )
        .err()
        .expect("stale private preparation must refuse")
        .to_string();
    assert!(error.contains("stale"), "{error}");
    assert_eq!(store.load().unwrap(), current);
}

#[test]
fn ordinary_selected_scope_cannot_claim_owned_boundary_coverage() {
    let (_dir, store, a, _b) = setup_operable();
    let before = store.load().unwrap();
    let original = scenario(
        &store,
        "ordinary-outside-create",
        vec![
            invoke("add", [("title".into(), text_value("outside"))].into()),
            SemanticInput::Observe {
                point: "result".into(),
            },
        ],
    );
    let accepted = accept_scene(
        &product_runtime::LocalRuntime::default(),
        &a,
        &original,
        Disclosure::Synthetic,
        RuntimeLimits::default(),
    )
    .unwrap();
    let selected = Choice {
        id: "ordinary-record-selection".into(),
        request: "This ordinary selection has no owned creation proof".into(),
        rationale: None,
        scope: DecisionScope {
            operations: ["add".into()].into(),
            population: Population::Records {
                records: vec![row(&before.data, "live")],
            },
            conditions: Values::new(),
            excluded_records: vec![],
            unknowns: vec![],
        },
        outcome: DecisionOutcome::KeepCurrent,
        obligations: vec![],
        binding: IntentionBinding::ObservedOutcome,
    };
    let error = engine(&store)
        .prepare_choice(&store, &a, selected, vec![accepted], "ordinary-outside")
        .err()
        .expect("ordinary coverage must remain conservative")
        .to_string();
    assert!(
        error.contains(
            "No applicable independently replayed accepted scene covers operation(s): add"
        ),
        "{error}"
    );
    assert_eq!(store.load().unwrap(), before);
}

// Real post-adoption work distinguishes selected/future behavior from ordinary
// behavior, while one shared factual event is retained for each material action.
fn assert_live_population_behavior(
    store: &ProductStore,
    existing_selected: bool,
    future_selected: bool,
) {
    let before = store.load().unwrap();
    let finished = before
        .data
        .records
        .iter()
        .find(|r| r.entity == "job" && r.values.get("title") == Some(&text_value("finished")))
        .unwrap()
        .clone();
    apply_store(
        store,
        "population-add-future",
        invoke("add", [("title".into(), text_value("later-future"))].into()),
    );
    let mut roots = vec![(row(&before.data, "live"), existing_selected)];
    let current = store.load().unwrap();
    let future = row(&current.data, "later-future");
    let unselected = current
        .data
        .records
        .iter()
        .find(|r| r.entity == "job" && r.values.get("title") == Some(&text_value("unselected")))
        .map(|r| RecordRef {
            entity: r.entity.clone(),
            record: r.id.clone(),
        });
    let mut register = vec![future.clone()];
    if let Some(unselected) = unselected {
        roots.push((unselected.clone(), false));
        register.push(unselected);
    }
    roots.push((future, future_selected));
    for (index, root) in register.iter().enumerate() {
        apply_store(
            store,
            &format!("population-register-{index}"),
            invoke(
                "register",
                [
                    ("owner".into(), reference(root)),
                    ("name".into(), text_value("material")),
                ]
                .into(),
            ),
        );
    }
    for (index, (root, _)) in roots.iter().enumerate() {
        apply_store(
            store,
            &format!("population-begin-{index}"),
            invoke("begin", [("job".into(), reference(root))].into()),
        );
    }
    let current = store.load().unwrap();
    let material = current
        .data
        .records
        .iter()
        .find(|r| r.entity == "material")
        .unwrap();
    let material = reference(&RecordRef {
        entity: material.entity.clone(),
        record: material.id.clone(),
    });
    let event_count = current
        .data
        .records
        .iter()
        .filter(|r| r.entity == "event")
        .count();
    for action in ["withdraw", "arrive"] {
        apply_store(
            store,
            &format!("population-{action}"),
            invoke(
                action,
                [
                    ("material".into(), material.clone()),
                    ("note".into(), text_value(action)),
                ]
                .into(),
            ),
        );
    }
    let after = store.load().unwrap();
    for (root, selected) in &roots {
        let actual = after
            .data
            .records
            .iter()
            .find(|r| r.entity == root.entity && r.id == root.record)
            .unwrap();
        assert_eq!(
            actual.values.get("status"),
            Some(&text_value(if *selected { "active" } else { "ready" })),
            "wrong behavior for {root:?}, selected={selected}"
        );
        assert_eq!(
            after
                .data
                .records
                .iter()
                .filter(|r| r.entity == "pause" && r.values.get("job") == Some(&reference(root)))
                .count(),
            usize::from(*selected),
            "auxiliary memory must match the exact cohort"
        );
    }
    assert_eq!(
        after
            .data
            .records
            .iter()
            .find(|r| r.entity == finished.entity && r.id == finished.id),
        Some(&finished)
    );
    assert_eq!(
        after
            .data
            .records
            .iter()
            .filter(|r| r.entity == "event")
            .count(),
        event_count + 2,
        "shared factual event is neither dropped nor duplicated across cohorts"
    );
    assert_eq!(
        engine(store).check_current(&after).unwrap().disposition,
        CheckDisposition::Ready
    );
}

#[test]
fn future_owned_choice_rejects_shared_events_as_root_coverage() {
    let (_dir, store, a, b) = setup_operable();
    let before = store.load().unwrap();
    let prepared = prepare_population(
        &store,
        &a,
        &b,
        ScopePopulation::FutureWork,
        vec![],
        "future-shared-only",
    );
    // Other actions really exercise future roots. The two material actions below
    // exercise existing roots only and append ordinary shared factual events.
    let mut scenes: Vec<_> = future_action_scenes(&store, &prepared)
        .into_iter()
        .filter(|scene| {
            !matches!(
                scene.scenario().id.as_str(),
                "future-withdraw" | "future-arrive"
            )
        })
        .collect();
    scenes.extend(
        action_scenes(&store, &prepared)
            .into_iter()
            .filter(|scene| matches!(scene.scenario().id.as_str(), "withdraw" | "arrive")),
    );
    let selected = choice(
        &prepared,
        "future-shared-only-choice",
        DecisionOutcome::Accept {
            artifact: prepared.target().artifact.program_digest.clone(),
        },
    );
    let result = engine(&store).prepare_owned_choice(
        &store,
        prepared.clone(),
        selected,
        scenes,
        prepared.operation_id(),
    );
    let error = result
        .err()
        .expect("new shared events cannot cover future-root actions")
        .to_string();
    assert!(error.contains("operation(s): arrive, withdraw"), "{error}");
    assert_eq!(store.load().unwrap(), before);
}

#[test]
fn all_excluded_owned_choice_rejects_shared_events_as_root_coverage() {
    let (_dir, store, a, b) = setup_operable();
    let before = store.load().unwrap();
    let excluded = before
        .data
        .records
        .iter()
        .filter(|r| r.entity == "job")
        .map(|r| RecordRef {
            entity: r.entity.clone(),
            record: r.id.clone(),
        })
        .collect();
    let p = prepare_population(
        &store,
        &a,
        &b,
        ScopePopulation::All,
        excluded,
        "excluded-shared",
    );
    let mut scenes: Vec<_> = future_action_scenes(&store, &p)
        .into_iter()
        .filter(|s| {
            !matches!(
                s.scenario().id.as_str(),
                "future-withdraw" | "future-arrive"
            )
        })
        .collect();
    scenes.extend(
        action_scenes(&store, &p)
            .into_iter()
            .filter(|s| matches!(s.scenario().id.as_str(), "withdraw" | "arrive")),
    );
    let result = engine(&store).prepare_owned_choice(
        &store,
        p.clone(),
        choice(
            &p,
            "excluded-choice",
            DecisionOutcome::Accept {
                artifact: p.target().artifact.program_digest.clone(),
            },
        ),
        scenes,
        p.operation_id(),
    );
    let error = result
        .err()
        .expect("shared events cannot cover actions on excluded roots")
        .to_string();
    assert!(error.contains("operation(s): arrive, withdraw"), "{error}");
    assert_eq!(store.load().unwrap(), before);
}

#[test]
fn owned_property_witness_needs_an_actual_root_participant() {
    for action in ["register", "withdraw", "observe"] {
        for recording in [false, true] {
            let (_dir, store, a, b) = setup_operable();
            let before = store.load().unwrap();
            let p = prepare_population(
                &store,
                &a,
                &b,
                ScopePopulation::FutureWork,
                vec![],
                "property-root",
            );
            let e = engine(&store);
            let accepted = if action == "observe" {
                e.accept_owned_scene(
                    &store,
                    &p,
                    &scenario(
                        &store,
                        "observe-only",
                        vec![SemanticInput::Observe {
                            point: "result".into(),
                        }],
                    ),
                    Disclosure::Synthetic,
                )
                .unwrap()
            } else {
                action_scenes(&store, &p)
                    .into_iter()
                    .find(|s| s.scenario().id == action)
                    .unwrap()
            };
            let expected = accepted
                .observations()
                .iter()
                .find(|o| o.point == "result")
                .unwrap()
                .values["ready_count"]
                .clone();
            let mut c = choice(
                &p,
                "property-root-choice",
                if recording {
                    DecisionOutcome::Deferred
                } else {
                    DecisionOutcome::Accept {
                        artifact: p.target().artifact.program_digest.clone(),
                    }
                },
            );
            c.binding = IntentionBinding::PropertiesOnly;
            c.obligations = vec![AcceptedProperty {
                id: "count".into(),
                description: "A true count is not population evidence".into(),
                predicate: PropertyPredicate::Equal {
                    left: PropertyTerm::Observed {
                        point: "result".into(),
                        observable: "ready_count".into(),
                        value_type: Type::Integer,
                    },
                    right: PropertyTerm::Literal {
                        value_type: Type::Integer,
                        value: expected,
                    },
                },
            }];
            let result = if recording {
                let mut original = accepted.scenario().clone();
                original.seed = before.data.clone();
                let current = e
                    .accept_owned_current_scene(&store, &p, &original, Disclosure::Synthetic)
                    .unwrap();
                e.prepare_owned_rehearsed_choice(
                    &store,
                    p.clone(),
                    c,
                    vec![current, accepted],
                    &[],
                    "record-property-root",
                )
            } else {
                e.prepare_owned_choice(&store, p.clone(), c, vec![accepted], p.operation_id())
            };
            let error = result
                .err()
                .expect("nonroot and observe-only scenes cannot verify an owned property")
                .to_string();
            assert!(
                error.contains("No applicable scene verifies the property-only intention"),
                "{action}/{recording}: {error}"
            );
            assert_eq!(store.load().unwrap(), before);
        }
    }
}

#[test]
fn owned_coverage_authority_binds_exact_source_target_recipe_and_scope() {
    let (_dir, store, a, b) = setup_operable();
    let before = store.load().unwrap();
    let p = prepare_population(
        &store,
        &a,
        &b,
        ScopePopulation::SelectedUnfinished {
            records: vec![row(&before.data, "live"), row(&before.data, "complete-me")],
        },
        vec![],
        "bound-coverage",
    );
    let context =
        ScopedExecutionContext::owned_prepared(&before, &p, None, &OwnedChoiceMode::Activate)
            .unwrap();
    let accepted = action_scenes(&store, &p)
        .into_iter()
        .find(|s| s.scenario().id == "add")
        .unwrap();
    let (evidence, contexts) = product_decisions::execute_admitted(
        &product_runtime::LocalRuntime::default(),
        p.target(),
        accepted.scenario(),
        &before.decisions,
        RuntimeLimits::default(),
        "coverage-proof",
        Some(&context),
    )
    .unwrap();
    assert_eq!(evidence.state, EvidenceState::Observed);
    assert_eq!(evidence.observations, accepted.observations());
    let scope = p.scope();
    assert_eq!(
        context
            .owned_boundary_coverage(p.target(), p.target(), &scope, &contexts, cancel())
            .unwrap()
            .operations(),
        &["add".into()].into()
    );
    assert!(context
        .owned_boundary_coverage(p.target(), &a, &scope, &contexts, cancel())
        .unwrap()
        .operations()
        .is_empty());
    assert!(context
        .owned_boundary_coverage(&a, p.target(), &scope, &contexts, cancel())
        .unwrap()
        .operations()
        .is_empty());
    for changed in [
        DecisionScope {
            population: Population::All,
            ..scope.clone()
        },
        DecisionScope {
            conditions: [("invented".into(), text_value("x"))].into(),
            ..scope.clone()
        },
        DecisionScope {
            operations: ["add".into()].into(),
            ..scope.clone()
        },
    ] {
        assert!(context
            .owned_boundary_coverage(p.target(), p.target(), &changed, &contexts, cancel())
            .unwrap()
            .operations()
            .is_empty());
        let binding = context
            .applicability(p.target(), p.target(), &changed, None, false)
            .unwrap();
        assert_eq!(binding.matches(&changed, &contexts[0]), ScopeMatch::Unknown);
    }
    let unsupported = context
        .applicability(p.target(), &a, &scope, None, false)
        .unwrap();
    assert_eq!(
        unsupported.matches(&scope, &contexts[0]),
        ScopeMatch::Unknown
    );
    let current_in_owned_claim = context.applicability(&a, &a, &scope, None, true).unwrap();
    assert_eq!(
        current_in_owned_claim.matches(&scope, &contexts[0]),
        ScopeMatch::Unknown
    );
    let ordinary = context.applicability(&a, &a, &scope, None, false).unwrap();
    assert_eq!(ordinary.matches(&scope, &contexts[0]), ScopeMatch::Outside);
    let other = prepare_population(
        &store,
        &a,
        &b,
        ScopePopulation::FutureWork,
        vec![],
        "other-coverage",
    );
    let other_context =
        ScopedExecutionContext::owned_prepared(&before, &other, None, &OwnedChoiceMode::Activate)
            .unwrap();
    assert!(other_context
        .owned_boundary_coverage(p.target(), p.target(), &scope, &contexts, cancel())
        .unwrap()
        .operations()
        .is_empty());
    assert_eq!(store.load().unwrap(), before);
}

#[test]
fn selected_owned_mixed_trace_preserves_applicable_checks_and_full_facts() {
    let (_dir, store, a, b) = setup_operable();
    let before = store.load().unwrap();
    let live = row(&before.data, "live");
    let p = prepare_population(
        &store,
        &a,
        &b,
        ScopePopulation::SelectedUnfinished {
            records: vec![live.clone(), row(&before.data, "complete-me")],
        },
        vec![],
        "mixed-coverage",
    );
    let e = engine(&store);
    let mixed = e
        .accept_owned_scene(
            &store,
            &p,
            &scenario(
                &store,
                "arbitrary-name",
                vec![
                    invoke("add", [("title".into(), text_value("mixed-new"))].into()),
                    invoke("begin", [("job".into(), reference(&live))].into()),
                    SemanticInput::Observe {
                        point: "result".into(),
                    },
                ],
            ),
            Disclosure::Synthetic,
        )
        .unwrap();
    let mut scenes: Vec<_> = action_scenes(&store, &p)
        .into_iter()
        .filter(|s| !matches!(s.scenario().id.as_str(), "add" | "begin"))
        .collect();
    scenes.push(mixed.clone());
    let selected = choice(
        &p,
        "mixed-choice",
        DecisionOutcome::Accept {
            artifact: p.target().artifact.program_digest.clone(),
        },
    );
    let good = e
        .prepare_owned_choice(
            &store,
            p.clone(),
            selected.clone(),
            scenes.clone(),
            p.operation_id(),
        )
        .unwrap();
    assert_eq!(good.report().disposition, CheckDisposition::Ready);
    assert!(good
        .report()
        .runs
        .iter()
        .any(|run| run.observations == mixed.observations()));
    let mut false_property = selected;
    false_property.obligations = vec![AcceptedProperty {
        id: "false-count".into(),
        description: "A boundary cannot excuse a violated property".into(),
        predicate: PropertyPredicate::Equal {
            left: PropertyTerm::Observed {
                point: "result".into(),
                observable: "ready_count".into(),
                value_type: Type::Integer,
            },
            right: PropertyTerm::Literal {
                value_type: Type::Integer,
                value: DataValue::Integer { value: -1 },
            },
        },
    }];
    assert!(e
        .prepare_owned_choice(&store, p.clone(), false_property, scenes, p.operation_id())
        .is_err());
    assert_eq!(store.load().unwrap(), before);
    e.adopt(&store, &good).unwrap();
}


// Exact legacy correspondence reader fixture from product_owned_persistence_test
// with byte-identical setup/witnesses/verify/cancel/request functions and
// manually constructed receipt. This is not a production receipt writer.
fn prepare(s: &ProductStore, b: &CapturedProgram, r: &OwnedPreviewRequest) -> PreparedOwnedPreview {
    let proof = verify(s, b, r).unwrap();
    s.prepare_owned_preview(&proof, ProofBudget::default(), cancel())
        .unwrap()
}
fn rehash_recording(snapshot: &mut product_store::ProjectSnapshot) {
    let ScopeEnvelope::OwnedV2(state) = &mut snapshot.scope else {
        panic!()
    };
    state.rehearsals = state
        .rehearsals
        .values()
        .cloned()
        .map(|p| (p.identity().unwrap(), p))
        .collect();
    state.correspondences = state
        .correspondences
        .values()
        .cloned()
        .map(|p| (p.identity().unwrap(), p))
        .collect();
    for proof in state.rehearsals.values() {
        let a = snapshot
            .adoptions
            .iter()
            .find(|a| a.plan.id == proof.recorded_by)
            .unwrap();
        let correspondences: Vec<_> = state
            .correspondences
            .values()
            .filter(|r| r.operation == proof.recorded_by)
            .map(|r| r.proof.clone())
            .collect();
        let recording = canonical_digest(
            IdentityDomain::Adoption,
            &("owned-rehearsal-recording/2", &(proof, &correspondences)),
        )
        .unwrap();
        snapshot.operations.get_mut(&a.plan.id).unwrap().request = canonical_digest(
            IdentityDomain::Adoption,
            &(
                "owned-decision-recording/2",
                &(&a.plan, &snapshot.decisions, recording),
            ),
        )
        .unwrap();
    }
}
#[test]
fn correspondence_names_are_isolated_by_owned_recipe_retained_initialization_reader() {
    let (a, b) = pair();
    let (_dir, store) = setup(&a);
    let preview = prepare(&store, &b, &request(&store, &a, &b));
    let mut first = owned_snapshot_for_test(&preview, "first-recipe", true).unwrap();
    let proof = first
        .owned_scope()
        .unwrap()
        .rehearsals
        .values()
        .next()
        .unwrap()
        .clone();
    let basis = &proof.manifest.basis.frozen;
    let source = first.program().unwrap().clone();
    let target = first
        .programs
        .iter()
        .find(|p| canonical_digest(IdentityDomain::Source, *p).unwrap() == proof.manifest.output)
        .unwrap();
    let original = ScenarioSpec {
        version: 1,
        id: "same-comparison".into(),
        label: "Same original comparison".into(),
        seed: basis.data.clone(),
        session: basis.session.clone(),
        clock_day: basis.day,
        random_seed: 0,
        inputs: vec![SemanticInput::Observe {
            point: "result".into(),
        }],
        validity: vec![],
    };
    let (_, projected) = ScopedExecutionContext::committed(&first)
        .unwrap()
        .project_owned_scenario(&source, &original, target)
        .unwrap();
    let init = proof.initialization.as_ref().unwrap();
    let receipt = OwnedCorrespondenceReceiptV2 {
        operation: proof.recorded_by.clone(),
        revision: proof.recorded_revision,
        proof: OwnedCorrespondenceV2 {
            version: 2,
            source: source.clone(),
            original: original.seed.clone(),
            target: proof.manifest.output.clone(),
            day: basis.day,
            projected: proof.seed.clone(),
            operation_seed: original.seed.identity().unwrap(),
            scenario: Some(ScopeScenarioCorrespondence {
                original: original.clone(),
                projected,
            }),
            layer: init.layer.clone(),
            composition: proof.manifest.identity().unwrap(),
            initialization: init.identity().unwrap(),
            basis: basis.snapshot.clone(),
            session: basis.session.clone(),
            decisions: basis.decisions.clone(),
            random_seed: 0,
        },
    };
    let ScopeEnvelope::OwnedV2(state) = &mut first.scope else {
        panic!()
    };
    state
        .correspondences
        .insert(receipt.identity().unwrap(), receipt);
    rehash_recording(&mut first);
    first.validate().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let pending =
        ProductStore::create_recovered_with(dir.path().join("pending"), &first, |_| Ok(()))
            .unwrap();
    let mut r = request(&pending, &a, &b);
    r.population = ScopePopulation::FutureWork;
    let second =
        owned_snapshot_for_test(&prepare(&pending, &b, &r), "second-recipe", true).unwrap();
    second.validate().unwrap();
    let proof = second
        .owned_scope()
        .unwrap()
        .rehearsals
        .values()
        .find(|p| p.recorded_by == "second-recipe")
        .unwrap();
    let target = second
        .programs
        .iter()
        .find(|p| canonical_digest(IdentityDomain::Source, *p).unwrap() == proof.manifest.output)
        .unwrap();
    let context = ScopedExecutionContext::committed(&second).unwrap();
    let (_, projected) = context
        .project_owned_scenario(&source, &original, target)
        .unwrap();
    assert_eq!(
        context.replay_operation_ids(target, &projected).unwrap(),
        original.replay_operation_ids().unwrap(),
        "another recipe's retained correspondence cannot shadow this one"
    );
}
