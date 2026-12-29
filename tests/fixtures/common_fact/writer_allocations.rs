//! Actual durable writer allocation refusals on the original verified change.
use crate::product_alloc::{observe_writer_growths_for_test, AllocationContext, AllocationFailure, AllocationFailureKind, AllocationSite};
use crate::product_decisions::{DecisionEngine, DecisionError, VerifiedChange};
use crate::product_contract::{CompatibilityReport, DataValue, DecisionStatus, Digest, EntityDefinition, Expr, FieldDefinition, Id, RecordRef, SemanticKey, SortKey, Type};
use crate::product_runtime::LocalRuntime;
use crate::product_store::{scope::{MetadataAddition, OwnedAdoptionV2, OwnedCompositionV2, OwnedInitializationV2,
    CommonFactAction, CommonFactCertificate, CommonFactPhase, CommonFactPhaseKind, CommonFactSpan,
    OwnedAuxiliary, OwnedCommonStatement, OwnedImplementationCorrespondenceV2,
    OwnedLayerV2, OwnedProjectionDestination, OwnedProjectionRecipe, OwnedRehearsalV2, OwnedSpanEdit, OwnedSpanEndpoint, OwnedStatementKind, OwnedStructuralChange,
    OwnedWriter, ScopePopulation},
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
fn data_shape(shape: &mut Vec<ExpectedGrowth>, prefix: &str, data: &DataValue) {
    match data {
        DataValue::Null | DataValue::Boolean { .. } | DataValue::Integer { .. } | DataValue::Date { .. } => {}
        DataValue::Text { value } => string(shape, format!("{prefix}.text"), value.len()),
        DataValue::Reference { entity, record } => {
            string(shape, format!("{prefix}.entity"), entity.len());
            string(shape, format!("{prefix}.record"), record.len());
        }
        DataValue::List { item_type, items } => {
            type_shape(shape, &format!("{prefix}.item_type"), item_type);
            vector::<DataValue>(shape, format!("{prefix}.values"), items.len());
            for item in items { data_shape(shape, prefix, item); }
        }
    }
}
fn expr_box_shape(shape: &mut Vec<ExpectedGrowth>, prefix: &str, expr: &Expr) {
    expr_shape(shape, prefix, expr);
    shape.push(ExpectedGrowth { label: format!("{prefix}.expr.box"), site: AllocationSite::Box,
        bytes: size_of::<Expr>() });
}
fn expr_shape(shape: &mut Vec<ExpectedGrowth>, prefix: &str, expr: &Expr) {
    let label = |suffix: &str| format!("{prefix}.expr.{suffix}");
    match expr {
        Expr::Literal { value_type, value } => {
            type_shape(shape, &label("literal.type"), value_type);
            data_shape(shape, &label("literal.data"), value);
        }
        Expr::Variable { name } => string(shape, label("variable"), name.len()),
        Expr::Field { record, field } => {
            expr_box_shape(shape, prefix, record);
            string(shape, label("field"), field.len());
        }
        Expr::State { state } => string(shape, label("state"), state.len()),
        Expr::Today => {}
        Expr::Query { entity, binding, predicate, sort, .. } => {
            string(shape, label("query.entity"), entity.len());
            string(shape, label("query.binding"), binding.len());
            expr_box_shape(shape, prefix, predicate);
            vector::<SortKey>(shape, label("query.sort"), sort.len());
            for key in sort { expr_shape(shape, prefix, &key.value); }
        }
        Expr::Filter { items, binding, predicate } | Expr::Any { items, binding, predicate }
            | Expr::All { items, binding, predicate } => {
            expr_box_shape(shape, prefix, items);
            string(shape, label("binding"), binding.len());
            expr_box_shape(shape, prefix, predicate);
        }
        Expr::Map { items, binding, value } => {
            expr_box_shape(shape, prefix, items);
            string(shape, label("binding"), binding.len());
            expr_box_shape(shape, prefix, value);
        }
        Expr::Count { items } | Expr::Sum { items } => expr_box_shape(shape, prefix, items),
        Expr::Contains { items, value } => {
            expr_box_shape(shape, prefix, items);
            expr_box_shape(shape, prefix, value);
        }
        Expr::Equal { left, right } | Expr::Less { left, right } | Expr::Add { left, right }
            | Expr::Subtract { left, right } | Expr::Concat { left, right } => {
            expr_box_shape(shape, prefix, left);
            expr_box_shape(shape, prefix, right);
        }
        Expr::TextContains { text, search } => {
            expr_box_shape(shape, prefix, text);
            expr_box_shape(shape, prefix, search);
        }
        Expr::Lower { value } | Expr::Not { value } => expr_box_shape(shape, prefix, value),
        Expr::And { values } | Expr::Or { values } => {
            vector::<Expr>(shape, label("values.vector"), values.len());
            for value in values { expr_shape(shape, prefix, value); }
        }
        Expr::If { condition, then_value, else_value } => {
            expr_box_shape(shape, prefix, condition);
            expr_box_shape(shape, prefix, then_value);
            expr_box_shape(shape, prefix, else_value);
        }
        Expr::Coalesce { value, fallback } => {
            expr_box_shape(shape, prefix, value);
            expr_box_shape(shape, prefix, fallback);
        }
        Expr::DateAdd { date, days } => {
            expr_box_shape(shape, prefix, date);
            expr_box_shape(shape, prefix, days);
        }
        Expr::DateDifference { later, earlier } => {
            expr_box_shape(shape, prefix, later);
            expr_box_shape(shape, prefix, earlier);
        }
    }
}
fn projection_shape(shape: &mut Vec<ExpectedGrowth>, recipe: &OwnedProjectionRecipe) {
    string(shape, "layer.projection.location".into(), recipe.location.len());
    match &recipe.destination {
        OwnedProjectionDestination::ViewColumn { view, column } => {
            string(shape, "layer.projection.view".into(), view.len());
            string(shape, "layer.projection.column".into(), column.len());
        }
        OwnedProjectionDestination::RootCount { observable, .. } =>
            string(shape, "layer.projection.observable".into(), observable.len()),
    }
    string(shape, "layer.projection.binding".into(), recipe.binding.len());
    type_shape(shape, "layer.projection.value_type", &recipe.value_type);
    type_shape(shape, "layer.projection.host_type", &recipe.host_value_type);
    if let Some(value) = &recipe.absent_value { data_shape(shape, "layer.projection.absent", value); }
    if let Some(expr) = &recipe.baseline { expr_shape(shape, "layer.projection.baseline", expr); }
    expr_shape(shape, "layer.projection.candidate", &recipe.candidate);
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
fn edits_shape(shape: &mut Vec<ExpectedGrowth>, prefix: &str, edits: &[OwnedSpanEdit]) {
    vector::<OwnedSpanEdit>(shape, format!("{prefix}.vector"), edits.len());
    for edit in edits {
        string(shape, format!("{prefix}.id"), edit.id.len());
        endpoint_shape(shape, &format!("{prefix}.before"), &edit.before);
        endpoint_shape(shape, &format!("{prefix}.after"), &edit.after);
    }
}
fn records_shape(shape: &mut Vec<ExpectedGrowth>, prefix: &str, records: &[RecordRef]) {
    vector::<RecordRef>(shape, format!("{prefix}.vector"), records.len());
    for record in records {
        string(shape, format!("{prefix}.entity"), record.entity.len());
        string(shape, format!("{prefix}.record"), record.record.len());
    }
}
fn span_shape(shape: &mut Vec<ExpectedGrowth>, prefix: &str, span: &CommonFactSpan) {
    let path_label = if span.path.len() > 1 { "nested_path" } else { "path" };
    vector::<usize>(shape, format!("{prefix}.{path_label}"), span.path.len());
    string(shape, format!("{prefix}.digest"), span.digest.as_str().len());
    vector::<Expr>(shape, format!("{prefix}.controls.vector"), span.controls.len());
    for expr in &span.controls { expr_shape(shape, &format!("{prefix}.controls"), expr); }
    if let Some(id) = &span.previous { string(shape, format!("{prefix}.previous"), id.as_str().len()); }
    if let Some(id) = &span.next { string(shape, format!("{prefix}.next"), id.as_str().len()); }
}
fn actions_shape(shape: &mut Vec<ExpectedGrowth>, actions: &[CommonFactAction]) {
    vector::<CommonFactAction>(shape, "layer.actions.vector".into(), actions.len());
    for action in actions {
        string(shape, "layer.action.id".into(), action.action.len());
        vector::<Expr>(shape, "layer.action.guards.vector".into(), action.guards.len());
        for expr in &action.guards { expr_shape(shape, "layer.action.guards", expr); }
        vector::<Expr>(shape, "layer.action.ensures.vector".into(), action.ensures.len());
        for expr in &action.ensures { expr_shape(shape, "layer.action.ensures", expr); }
        string(shape, "layer.action.before_identity".into(), action.before_identity.as_str().len());
        string(shape, "layer.action.after_identity".into(), action.after_identity.as_str().len());
        vector::<CommonFactPhase>(shape, "layer.action.phases.vector".into(), action.phases.len());
        for phase in &action.phases {
            if let Some(edit) = &phase.edit { string(shape, "layer.phase.edit".into(), edit.len()); }
            span_shape(shape, "layer.phase.before", &phase.before);
            span_shape(shape, "layer.phase.after", &phase.after);
        }
    }
}
fn layer_shape(shape: &mut Vec<ExpectedGrowth>, layer: &OwnedLayerV2) {
    string(shape, "layer.operation".into(), layer.operation.len());
    string(shape, "layer.candidate".into(), layer.candidate.as_str().len());
    let request = &layer.request;
    string(shape, "layer.request.snapshot".into(), request.inventory.snapshot.as_str().len());
    let sources = &request.inventory.sources;
    string(shape, "layer.request.sources.before".into(), sources.before.as_str().len());
    string(shape, "layer.request.sources.after".into(), sources.after.as_str().len());
    string(shape, "layer.request.sources.root_entity".into(), sources.root_entity.len());
    edits_shape(shape, "layer.request.sources.edits", &sources.edits);
    let lifecycle = &request.inventory.lifecycle;
    string(shape, "layer.lifecycle.entity".into(), lifecycle.entity.len());
    expr_shape(shape, "layer.lifecycle.before", &lifecycle.before);
    expr_shape(shape, "layer.lifecycle.after", &lifecycle.after);
    string(shape, "layer.lifecycle.meaning".into(), lifecycle.meaning.len());
    vector::<OwnedAuxiliary>(shape, "layer.request.auxiliary.vector".into(), request.auxiliary.len());
    for aux in &request.auxiliary {
        string(shape, "layer.request.auxiliary.entity".into(), aux.entity.len());
        string(shape, "layer.request.auxiliary.owner_field".into(), aux.owner_field.len());
    }
    if let ScopePopulation::SelectedUnfinished { records } = &request.population {
        records_shape(shape, "layer.request.population", records);
    }
    records_shape(shape, "layer.request.excluded", &request.excluded_records);
    string(shape, "layer.request.purpose".into(), request.purpose.len());
    let inventory = &layer.inventory;
    let structure = &inventory.structure;
    string(shape, "layer.structure.before".into(), structure.before.as_str().len());
    string(shape, "layer.structure.after".into(), structure.after.as_str().len());
    string(shape, "layer.structure.root_entity".into(), structure.root_entity.len());
    edits_shape(shape, "layer.structure.edits", &structure.edits);
    vector::<OwnedCommonStatement>(shape, "layer.structure.common.vector".into(), structure.common_statements.len());
    for statement in &structure.common_statements {
        string(shape, "layer.structure.common.action".into(), statement.action.len());
        vector::<usize>(shape, "layer.structure.common.before".into(), statement.before.len());
        vector::<usize>(shape, "layer.structure.common.after".into(), statement.after.len());
    }
    vector::<OwnedWriter>(shape, "layer.structure.writers.vector".into(), structure.writers.len());
    for writer in &structure.writers {
        string(shape, "layer.structure.writer.source".into(), writer.source.as_str().len());
        string(shape, "layer.structure.writer.action".into(), writer.action.len());
        vector::<usize>(shape, "layer.structure.writer.path".into(), writer.path.len());
        string(shape, "layer.structure.writer.entity".into(), writer.entity.len());
        if let Some(id) = &writer.field { string(shape, "layer.structure.writer.field".into(), id.len()); }
        if let Some(typ) = &writer.value_type { type_shape(shape, "layer.structure.writer.type", typ); }
    }
    vector::<OwnedStructuralChange>(shape, "layer.structure.changes.vector".into(), structure.changes.len());
    for change in &structure.changes {
        if let Some(id) = &change.container { string(shape, "layer.structure.change.container".into(), id.len()); }
        string(shape, "layer.structure.change.id".into(), change.id.len());
        if let Some(id) = &change.before { string(shape, "layer.structure.change.before".into(), id.as_str().len()); }
        string(shape, "layer.structure.change.after".into(), change.after.as_str().len());
        if let Some(typ) = &change.before_type { type_shape(shape, "layer.structure.change.before_type", typ); }
        if let Some(typ) = &change.after_type { type_shape(shape, "layer.structure.change.after_type", typ); }
    }
    vector::<CommonFactCertificate>(shape, "layer.certificates.vector".into(), inventory.certificates.len());
    for cert in &inventory.certificates {
        string(shape, "layer.certificate.site".into(), cert.site.len());
        string(shape, "layer.certificate.rule".into(), cert.rule.len());
        string(shape, "layer.certificate.identity".into(), cert.identity.as_str().len());
    }
    vector::<OwnedProjectionRecipe>(shape, "layer.projections.vector".into(), inventory.projections.len());
    for recipe in &inventory.projections { projection_shape(shape, recipe); }
    actions_shape(shape, &inventory.phases);
    vector::<String>(shape, "layer.outcomes.vector".into(), inventory.outcome_comparison.len());
    for outcome in &inventory.outcome_comparison { string(shape, "layer.outcome".into(), outcome.len()); }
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
fn initialization_shape(shape: &mut Vec<ExpectedGrowth>, prefix: &str, init: &OwnedInitializationV2) {
    string(shape, format!("{prefix}.operation"), init.operation.len());
    for (name, digest) in [("layer", &init.layer), ("before_data", &init.before_data),
        ("after_data", &init.after_data), ("before_schema", &init.before_schema), ("after_schema", &init.after_schema)] {
        string(shape, format!("{prefix}.{name}"), digest.as_str().len());
    }
    vector::<MetadataAddition>(shape, format!("{prefix}.additions.vector"), init.additions.len());
    for addition in &init.additions {
        string(shape, format!("{prefix}.addition.entity"), addition.record.entity.len());
        string(shape, format!("{prefix}.addition.id"), addition.record.record.len());
        // The values BTreeMap is still a legacy clone, not a reached writer allocation.
    }
    vector::<EntityDefinition>(shape, format!("{prefix}.auxiliary.vector"), init.auxiliary.len());
    for entity in &init.auxiliary {
        string(shape, format!("{prefix}.aux.id"), entity.id.len());
        string(shape, format!("{prefix}.aux.label"), entity.label.len());
        vector::<FieldDefinition>(shape, format!("{prefix}.aux.fields.vector"), entity.fields.len());
        for field in &entity.fields {
            string(shape, format!("{prefix}.aux.field.id"), field.id.len());
            string(shape, format!("{prefix}.aux.field.label"), field.label.len());
            type_shape(shape, &format!("{prefix}.aux.field.type"), &field.value_type);
        }
        vector::<Vec<Id>>(shape, format!("{prefix}.aux.unique.vector"), entity.unique.len());
        for tuple in &entity.unique {
            vector::<Id>(shape, format!("{prefix}.aux.unique.tuple"), tuple.len());
            for id in tuple { string(shape, format!("{prefix}.aux.unique.id"), id.len()); }
        }
        vector::<Expr>(shape, format!("{prefix}.aux.constraints.vector"), entity.constraints.len());
        for expr in &entity.constraints { expr_shape(shape, &format!("{prefix}.aux.constraint"), expr); }
    }
    for (name, digest) in [("business_projection", &init.business_projection), ("original_events", &init.original_events),
        ("capture_program", &init.capture_program), ("prior_snapshot", &init.prior_snapshot)] {
        string(shape, format!("{prefix}.{name}"), digest.as_str().len());
    }
}
fn rehearsal_shape(shape: &mut Vec<ExpectedGrowth>, prefix: &str, receipt: &OwnedRehearsalV2) {
    let mut nested = Vec::new();
    manifest_shape(&mut nested, &receipt.manifest);
    shape.extend(nested.drain(..).map(|mut growth| {
        growth.label = format!("{prefix}.{}", growth.label);
        growth
    }));
    string(shape, format!("{prefix}.seed"), receipt.seed.as_str().len());
    if let Some(layer) = &receipt.layer {
        layer_shape(&mut nested, layer);
        shape.extend(nested.drain(..).map(|mut growth| {
            growth.label = format!("{prefix}.{}", growth.label);
            growth
        }));
    }
    if let Some(init) = &receipt.initialization {
        initialization_shape(shape, &format!("{prefix}.init"), init);
    }
    compatibility_shape(shape, &format!("{prefix}.compat"), &receipt.compatibility);
    string(shape, format!("{prefix}.recorded_by"), receipt.recorded_by.len());
    for (id, digest) in &receipt.witnesses {
        string(shape, format!("{prefix}.witness.id"), id.len());
        string(shape, format!("{prefix}.witness.digest"), digest.as_str().len());
    }
}
fn original_initializations(snapshot: &ProjectSnapshot) -> &[OwnedInitializationV2] {
    snapshot.owned_scope().map(|s| s.initializations.as_slice()).unwrap_or(&[])
}
fn original_adoptions(snapshot: &ProjectSnapshot) -> &[OwnedAdoptionV2] {
    snapshot.owned_scope().map(|s| s.adoptions.as_slice()).unwrap_or(&[])
}
fn expected_writer_shape(original: &ProjectSnapshot, change: &VerifiedChange) -> WriterShape {
    let mut fixed = Vec::new();
    string(&mut fixed, "magic".into(), original.magic.len());
    string(&mut fixed, "active".into(), original.active_revision.as_str().len());
    let retained_initializations = original_initializations(original);
    vector::<OwnedInitializationV2>(&mut fixed, "retained.initializations.vector".into(), retained_initializations.len());
    for (index, init) in retained_initializations.iter().enumerate() {
        initialization_shape(&mut fixed, &format!("retained.init.{index}"), init);
    }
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
    if let Ok(scope) = original.owned_scope() {
        for (index, (key, receipt)) in scope.rehearsals.iter().enumerate() {
            let prefix = format!("retained.rehearsal.{index}");
            string(&mut fixed, format!("{prefix}.key"), key.as_str().len());
            rehearsal_shape(&mut fixed, &prefix, receipt);
        }
    }
    let manifest = change.writer_manifest_for_test().expect("actual owned writer manifest");
    let layer = change.writer_layer_for_test();
    let record = change.writer_adoption_inputs_for_test().is_none();
    if !record {
        if let Some(layer) = layer { layer_shape(&mut fixed, layer); }
    }
    manifest_shape(&mut fixed, manifest);
    if record {
        if let Some(layer) = layer { layer_shape(&mut fixed, layer); }
    }
    if let Some(init) = change.writer_initialization_for_test() {
        initialization_shape(&mut fixed, "new.init", init);
        if !record {
            // The initial Activate fixture appends to a genuinely empty vector.
            assert!(retained_initializations.is_empty());
            vector::<OwnedInitializationV2>(&mut fixed, "new.initializations.append".into(), 1);
        }
    }
    if let Some(report) = change.writer_rehearsal_compatibility_for_test() {
        compatibility_shape(&mut fixed, "new.rehearsal.compat", report);
        string(&mut fixed, "new.rehearsal.recorded_by".into(), change.plan().id.len());
    }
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
    let old_rehearsals = original.owned_scope().ok().map(|scope| &scope.rehearsals);
    let old_rehearsal_count = old_rehearsals.map_or(0, |receipts| receipts.len());
    if let Some(receipts) = old_rehearsals {
        for (index, (key, receipt)) in receipts.iter().enumerate() {
            assert_eq!(*key, receipt.identity().unwrap());
            assert_eq!(state.rehearsals.get(key), Some(receipt));
            assert!(receipt.layer.is_some() && receipt.initialization.is_some());
            assert!(!receipt.witnesses.is_empty());
            eprintln!("WRITER_REHEARSAL retained_index={} key={} recorded_by={} revision={} layer={} initialization={} compat_records={} compat_events={} compat_fields={} compat_issues={} witnesses={}",
                index, key.as_str(), receipt.recorded_by, receipt.recorded_revision,
                receipt.layer.is_some(), receipt.initialization.is_some(),
                receipt.compatibility.retained_records.len(), receipt.compatibility.retained_events.len(),
                receipt.compatibility.retained_fields.len(), receipt.compatibility.issues.len(), receipt.witnesses.len());
        }
    }
    match (change.writer_rehearsal_compatibility_for_test(), change.writer_adoption_inputs_for_test()) {
        (Some(report), None) => {
            assert_eq!(state.rehearsals.len(), old_rehearsal_count + 1);
            let (key, receipt) = state.rehearsals.iter().find(|(_, receipt)| receipt.recorded_by == change.plan().id).unwrap();
            assert_eq!(&receipt.compatibility, report);
            assert_eq!(receipt.recorded_by, change.plan().id);
            assert_eq!(*key, receipt.identity().unwrap());
            assert!(receipt.layer.is_some() && receipt.initialization.is_some());
            assert!(!receipt.witnesses.is_empty());
            eprintln!("WRITER_REHEARSAL new key={} recorded_by={} revision={} layer={} initialization={} compat_records={} compat_events={} compat_fields={} compat_issues={} witnesses={}",
                key.as_str(), receipt.recorded_by, receipt.recorded_revision, receipt.layer.is_some(), receipt.initialization.is_some(),
                receipt.compatibility.retained_records.len(), receipt.compatibility.retained_events.len(),
                receipt.compatibility.retained_fields.len(), receipt.compatibility.issues.len(), receipt.witnesses.len());
        }
        (None, Some((_, _, true))) => {
            let receipts = old_rehearsals.unwrap();
            assert_eq!(receipts.len(), 2);
            assert_eq!(&state.rehearsals, receipts);
            assert!(receipts.values().any(|r| r.recorded_by == "record-one"));
            assert!(receipts.values().any(|r| r.recorded_by == "record-two"));
        }
        (None, Some((_, _, false))) => {
            assert_eq!(old_rehearsal_count, 0, "real archived transition fixture has no pending rehearsal");
            assert!(state.rehearsals.is_empty());
            eprintln!("WRITER_REHEARSAL retained_count=0 transition=true");
        }
        _ => panic!("unexpected rehearsal owner in selected writer route"),
    }
    let old_inits = original_initializations(original);
    assert_eq!(&state.initializations[..old_inits.len()], old_inits);
    let init = match (change.writer_initialization_for_test(), change.writer_adoption_inputs_for_test()) {
        (Some(want), Some((_, _, true))) => {
            assert_eq!(state.initializations.len(), old_inits.len() + 1);
            let installed = state.initializations.last().unwrap();
            assert_eq!(installed, want);
            assert_eq!(actual.last().unwrap().initialization.as_ref(), Some(&want.identity().unwrap()));
            installed
        }
        (Some(want), None) => {
            assert_eq!(state.initializations.len(), old_inits.len());
            let stored = state.rehearsals.values().find(|r| r.recorded_by == change.plan().id)
                .unwrap().initialization.as_ref().unwrap();
            assert_eq!(stored, want);
            assert_eq!(stored.identity().unwrap(), want.identity().unwrap());
            stored
        }
        (None, Some((_, _, false))) => {
            assert_eq!(state.initializations.as_slice(), old_inits);
            assert_eq!(old_inits.len(), 1, "real archived policy fixture contains one original initialization");
            &state.initializations[0]
        }
        _ => panic!("unexpected owner of initialization in selected durable writer route"),
    };
    let mut init_shape = Vec::new();
    initialization_shape(&mut init_shape, "observed", init);
    eprintln!("WRITER_INITIALIZATION retained={} additions={} value_entries_legacy={} auxiliary={} fields={} unique_tuples={} unique_ids={} constraints={} type_boxes={} identity={}",
        old_inits.len(), init.additions.len(), init.additions.iter().map(|a| a.values.len()).sum::<usize>(),
        init.auxiliary.len(), init.auxiliary.iter().map(|e| e.fields.len()).sum::<usize>(),
        init.auxiliary.iter().map(|e| e.unique.len()).sum::<usize>(),
        init.auxiliary.iter().flat_map(|e| &e.unique).map(Vec::len).sum::<usize>(),
        init.auxiliary.iter().map(|e| e.constraints.len()).sum::<usize>(),
        init_shape.iter().filter(|g| g.site == AllocationSite::Box && g.label.starts_with("observed.aux.field.type")).count(),
        init.identity().unwrap().as_str());
    let stored = if change.writer_adoption_inputs_for_test().is_some() {
        let receipt = actual.last().unwrap();
        state.compositions.get(&receipt.composition).unwrap()
    } else {
        let rehearsal = state.rehearsals.values().find(|r| r.recorded_by == change.plan().id).unwrap();
        &rehearsal.manifest
    };
    assert_eq!(stored, manifest);
    assert_eq!(stored.identity().unwrap(), manifest.identity().unwrap());
    if let Some(layer) = change.writer_layer_for_test() {
        let key = layer.identity().unwrap();
        let installed = if change.writer_adoption_inputs_for_test().is_some() {
            state.layers.get(&key).unwrap()
        } else {
            state.rehearsals.values().find(|r| r.recorded_by == change.plan().id)
                .unwrap().layer.as_ref().unwrap()
        };
        assert_eq!(installed, layer);
        assert_eq!(installed.identity().unwrap(), key);
        let request = &installed.request;
        let body = &installed.inventory.structure;
        let authored = &request.inventory.sources.edits;
        let endpoints: Vec<_> = body.edits.iter().flat_map(|edit| [&edit.before, &edit.after]).collect();
        eprintln!("WRITER_LAYER authored={} derived={} auxiliary={} selected={} excluded={} common={} common_paths={} writers={} writer_paths={} writer_fields={} writer_types={} changes={} change_types={} certificates={} outcomes={} derived_roots={} derived_paths={}",
            authored.len(), body.edits.len(), request.auxiliary.len(),
            match &request.population { ScopePopulation::SelectedUnfinished { records } => records.len(), _ => 0 },
            request.excluded_records.len(), body.common_statements.len(),
            body.common_statements.iter().filter(|s| !s.before.is_empty() && !s.after.is_empty()).count(),
            body.writers.len(), body.writers.iter().filter(|w| !w.path.is_empty()).count(),
            body.writers.iter().filter(|w| w.field.is_some()).count(),
            body.writers.iter().filter(|w| w.value_type.is_some()).count(),
            body.changes.len(), body.changes.iter().filter(|c| c.before_type.is_some() || c.after_type.is_some()).count(),
            installed.inventory.certificates.len(), installed.inventory.outcome_comparison.len(),
            endpoints.iter().filter(|e| e.root.is_some()).count(),
            endpoints.iter().filter(|e| !e.list_path.is_empty()).count());
        let projections = &installed.inventory.projections;
        let mut expr_growths = Vec::new();
        expr_shape(&mut expr_growths, "before", &request.inventory.lifecycle.before);
        expr_shape(&mut expr_growths, "after", &request.inventory.lifecycle.after);
        for recipe in projections { projection_shape(&mut expr_growths, recipe); }
        eprintln!("WRITER_LAYER_EXPR projections={} view={} root_count={} host_optional={} absent={} baseline={} expr_boxes={} type_boxes={} expr_vectors={} text_literals={}",
            projections.len(), projections.iter().filter(|r| matches!(&r.destination, OwnedProjectionDestination::ViewColumn { .. })).count(),
            projections.iter().filter(|r| matches!(&r.destination, OwnedProjectionDestination::RootCount { .. })).count(),
            projections.iter().filter(|r| matches!(&r.host_value_type, Type::Optional { .. })).count(),
            projections.iter().filter(|r| r.absent_value.is_some()).count(),
            projections.iter().filter(|r| r.baseline.is_some()).count(),
            expr_growths.iter().filter(|g| g.label.ends_with(".expr.box")).count(),
            expr_growths.iter().filter(|g| g.site == AllocationSite::Box && !g.label.ends_with(".expr.box")).count(),
            expr_growths.iter().filter(|g| g.label.ends_with(".expr.values.vector") || g.label.ends_with(".expr.query.sort")).count(),
            expr_growths.iter().filter(|g| g.label.ends_with(".expr.literal.data.text")).count());
        let actions = &installed.inventory.phases;
        let phases: Vec<_> = actions.iter().flat_map(|action| action.phases.iter()).collect();
        let spans: Vec<_> = phases.iter().flat_map(|phase| [&phase.before, &phase.after]).collect();
        let mut phase_growths = Vec::new();
        actions_shape(&mut phase_growths, actions);
        eprintln!("WRITER_LAYER_PHASE actions={} guards={} ensures={} common_subtree={} common_header={} variant={} edits_some={} edits_none={} gaps={} paths={} nested_paths={} controls={} control_boxes={} control_vectors={} previous={} next={} parameter_entries={} environment_entries={}",
            actions.len(), actions.iter().map(|a| a.guards.len()).sum::<usize>(),
            actions.iter().map(|a| a.ensures.len()).sum::<usize>(),
            phases.iter().filter(|p| p.kind == CommonFactPhaseKind::CommonSubtree).count(),
            phases.iter().filter(|p| p.kind == CommonFactPhaseKind::CommonHeader).count(),
            phases.iter().filter(|p| p.kind == CommonFactPhaseKind::Variant).count(),
            phases.iter().filter(|p| p.edit.is_some()).count(), phases.iter().filter(|p| p.edit.is_none()).count(),
            spans.iter().filter(|s| s.len == 0).count(), spans.iter().filter(|s| !s.path.is_empty()).count(),
            spans.iter().filter(|s| s.path.len() > 1).count(), spans.iter().map(|s| s.controls.len()).sum::<usize>(),
            phase_growths.iter().filter(|g| g.label.contains(".controls.") && g.label.ends_with(".expr.box")).count(),
            phase_growths.iter().filter(|g| g.label.contains(".controls.") && (g.label.ends_with(".expr.values.vector") || g.label.ends_with(".expr.query.sort"))).count(),
            spans.iter().filter(|s| s.previous.is_some()).count(), spans.iter().filter(|s| s.next.is_some()).count(),
            actions.iter().map(|a| a.parameters.len()).sum::<usize>(),
            spans.iter().map(|s| s.environment.len()).sum::<usize>());
    }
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
            "choice_record" => &["new.rehearsal.compat.records.vector", "new.rehearsal.recorded_by",
                "new.init.additions.vector", "new.init.addition.id", "new.init.auxiliary.vector",
                "manifest.layers.vector", "manifest.operation",
                "layer.request.sources.edits.vector", "layer.lifecycle.before.expr.box",
                "layer.request.auxiliary.vector", "layer.structure.writers.vector", "layer.certificates.vector",
                "layer.projections.vector", "layer.projection.host_type.box",
                "layer.actions.vector", "layer.action.guards.vector", "layer.action.phases.vector",
                "layer.phase.edit", "layer.outcome"],
            "choice_activate" => &["retained.rehearsal.0.key", "retained.rehearsal.0.init.additions.vector",
                "retained.rehearsal.1.compat.records.vector", "retained.rehearsal.1.witness.digest",
                "new.init.aux.field.id", "new.initializations.append",
                "layer.structure.edits.before.root.type.entity",
                "layer.structure.common.before", "layer.structure.writer.field",
                "layer.structure.changes.vector", "layer.certificate.identity",
                "layer.projection.candidate.expr.box", "layer.projection.candidate.expr.values.vector",
                "layer.projection.candidate.expr.literal.data.text",
                "layer.phase.before.nested_path", "layer.phase.before.controls.vector",
                "layer.phase.before.controls.expr.box",
                "new.decisions.vector", "new.compat.records.vector",
                "new.compat.records.id", "new.compat.fields.vector", "new.compat.fields.entity",
                "new.adoptions.append"],
            "evolution" => &["retained.initializations.vector", "retained.init.0.before_data",
                "retained.adoptions.vector", "retained.0.decisions.vector",
                "retained.0.decisions.id", "retained.0.initialization", "retained.0.compat.records.vector",
                "manifest.correspondences.vector", "manifest.request.edits.vector",
                "manifest.edit.before.list_path", "manifest.edit.before.root.type.entity"],
            "withdrawal" => {
                let retained = original_adoptions(&original);
                assert_eq!(retained.len(), 2);
                assert!(retained[1].initialization.is_none() && retained[1].decisions.is_empty());
                &["retained.init.0.aux.fields.vector", "retained.1.compat.fields.id", "manifest.request.before",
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
