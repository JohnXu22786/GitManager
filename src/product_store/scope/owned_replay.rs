//! Immutable owned-family execution registry. Candidate recipes are indexed,
//! never unioned into one live state. Only first entry can initialize an ordinary
//! historical clone; transition and owned replay seeds retain protected history.
use super::common_fact_admission::{refuse, ProofMeter};
use super::owned_epoch::OwnedExecutionRecipe;
use super::*;
use std::sync::{atomic::AtomicBool, Arc};
pub(super) fn err(message: &str) -> StoreError {
    refuse("owned protected history", message)
}
fn metered_text_equal(left: &str, right: &str, meter: &mut ProofMeter) -> Result<bool> {
    meter.charge(1 + left.len() as u64 + right.len() as u64)?;
    Ok(left == right)
}
fn metered_type_equal(left: &Type, right: &Type, meter: &mut ProofMeter) -> Result<bool> {
    meter.charge(1)?;
    Ok(match (left, right) {
        (Type::Boolean, Type::Boolean)
        | (Type::Integer, Type::Integer)
        | (Type::Text, Type::Text)
        | (Type::Date, Type::Date) => true,
        (Type::Reference { entity: a }, Type::Reference { entity: b }) => metered_text_equal(a,b,meter)?,
        (Type::List { item: a }, Type::List { item: b })
        | (Type::Optional { item: a }, Type::Optional { item: b }) => metered_type_equal(a,b,meter)?,
        _ => false,
    })
}
fn metered_data_value_equal(left: &DataValue, right: &DataValue, meter: &mut ProofMeter) -> Result<bool> {
    meter.charge(1)?;
    Ok(match (left, right) {
        (DataValue::Null, DataValue::Null) => true,
        (DataValue::Boolean { value: a }, DataValue::Boolean { value: b }) => a == b,
        (DataValue::Integer { value: a }, DataValue::Integer { value: b }) => a == b,
        (DataValue::Text { value: a }, DataValue::Text { value: b }) => metered_text_equal(a,b,meter)?,
        (DataValue::Date { days: a }, DataValue::Date { days: b }) => a == b,
        (DataValue::Reference { entity: ae, record: ar }, DataValue::Reference { entity: be, record: br }) => {
            metered_text_equal(ae,be,meter)? && metered_text_equal(ar,br,meter)?
        }
        (DataValue::List { item_type: at, items: av }, DataValue::List { item_type: bt, items: bv }) => {
            if !metered_type_equal(at,bt,meter)? || av.len() != bv.len() { false }
            else {
                meter.charge(av.len() as u64)?;
                let mut equal = true;
                for (a,b) in av.iter().zip(bv) { if !metered_data_value_equal(a,b,meter)? { equal=false; break; } }
                equal
            }
        }
        _ => false,
    })
}
fn metered_values_equal(left: &Values, right: &Values, meter: &mut ProofMeter) -> Result<bool> {
    meter.charge(left.len().saturating_add(right.len()) as u64)?;
    if left.len() != right.len() { return Ok(false); }
    for ((ak,av),(bk,bv)) in left.iter().zip(right) {
        if !metered_text_equal(ak,bk,meter)? || !metered_data_value_equal(av,bv,meter)? { return Ok(false); }
    }
    Ok(true)
}
fn metered_record_equal(left: &Record, right: &Record, meter: &mut ProofMeter) -> Result<bool> {
    meter.charge(4)?;
    Ok(metered_text_equal(&left.entity,&right.entity,meter)?
        && metered_text_equal(&left.id,&right.id,meter)?
        && left.revision == right.revision
        && metered_text_equal(left.created_program.as_str(),right.created_program.as_str(),meter)?
        && left.archived == right.archived
        && metered_values_equal(&left.values,&right.values,meter)?)
}
fn metered_record_option_equal(left: Option<&Record>, right: Option<&Record>, meter: &mut ProofMeter) -> Result<bool> {
    meter.charge(1)?;
    match (left,right) { (None,None) => Ok(true), (Some(a),Some(b)) => metered_record_equal(a,b,meter), _ => Ok(false) }
}
fn metered_event_equal(left: &crate::product_contract::BusinessEvent, right: &crate::product_contract::BusinessEvent, meter: &mut ProofMeter) -> Result<bool> {
    meter.charge(6 + left.changes.len().saturating_add(right.changes.len()) as u64)?;
    if !metered_text_equal(&left.id,&right.id,meter)?
        || left.sequence != right.sequence
        || !metered_text_equal(&left.operation_id,&right.operation_id,meter)?
        || !metered_text_equal(&left.action,&right.action,meter)?
        || left.day != right.day
        || !metered_text_equal(left.program.as_str(),right.program.as_str(),meter)?
        || left.changes.len() != right.changes.len()
        || left.outputs.len() != right.outputs.len() { return Ok(false); }
    for (a,b) in left.changes.iter().zip(&right.changes) {
        meter.charge(1)?;
        if !metered_text_equal(&a.entity,&b.entity,meter)? || !metered_text_equal(&a.record,&b.record,meter)?
            || !match (&a.before,&b.before) { (None,None)=>true, (Some(x),Some(y))=>metered_values_equal(x,y,meter)?, _=>false }
            || !metered_values_equal(&a.after,&b.after,meter)? || a.archived != b.archived { return Ok(false); }
    }
    for (a,b) in left.outputs.iter().zip(&right.outputs) {
        if !metered_text_equal(a.as_str(),b.as_str(),meter)? { return Ok(false); }
    }
    Ok(true)
}
fn metered_flag(row: &Record, key: &str, meter: &mut ProofMeter) -> Result<Option<bool>> {
    for (candidate, value) in &row.values {
        if metered_text_equal(candidate, key, meter)? {
            return Ok(match value { DataValue::Boolean { value } => Some(*value), _ => None });
        }
    }
    Ok(None)
}
pub(super) fn flag(row: &Record, key: &str) -> Result<bool> {
    match row.values.get(key) {
        Some(DataValue::Boolean { value }) => Ok(*value),
        _ => Err(err("missing protected Boolean cell")),
    }
}
pub(super) fn member(proof: &VerifiedOwnedPreviewPlan, row: &Record, existing: bool) -> bool {
    let reference = history::row_ref(row);
    !proof.request.excluded_records.contains(&reference)
        && match &proof.request.population {
            ScopePopulation::All => true,
            ScopePopulation::FutureWork => !existing,
            ScopePopulation::SelectedUnfinished { records } => {
                existing && records.contains(&reference)
            }
        }
}

/// A private receipt for a transition from a fully validated snapshot. It can
/// reuse projections only for unchanged prior-validated events/rows or for a
/// row sealed by the exact instrumented action represented by its trace step.
pub(super) struct AppliedTransitionEvidence<'a> {
    before: &'a ProjectSnapshot,
    after: &'a ProjectSnapshot,
    operation: &'a str,
    step: &'a TraceStep,
}
impl<'a> AppliedTransitionEvidence<'a> {
    pub(super) fn new(
        before: &'a ProjectSnapshot,
        after: &'a ProjectSnapshot,
        operation: &'a str,
        step: &'a TraceStep,
        request: &Digest,
        meter: &mut ProofMeter,
    ) -> Result<Option<Self>> {
        macro_rules! charged {
            ($condition:expr) => {{
                meter.charge(1)?;
                $condition
            }};
        }
        meter.charge(12)?;
        let receipt = after.operations.get(operation);
        let receipt_matches = match receipt {
            Some(receipt) => {
                meter.charge(1)?;
                let operation_matches = metered_text_equal(&receipt.operation, operation, meter)?;
                meter.charge(1)?;
                let request_matches = metered_text_equal(receipt.request.as_str(), request.as_str(), meter)?;
                meter.charge(1)?;
                operation_matches && request_matches && receipt.revision == after.revision
            }
            None => false,
        };
        // This receipt is constructed only by ProductStore::apply_inner,
        // which clones `before` and writes runtime data/session/day/artifacts,
        // revision and one operation receipt. The retained source, decision,
        // adoption and owned-proof fields are therefore unchanged by the
        // trusted transition construction; the runtime itself applies to a
        // cloned state and appends to its immutable event history. The trace
        // step comes from that exact runtime call using `input` on these exact
        // data/session objects; the operation receipt's request digest was
        // derived from that same input. The trace identity digests were
        // already computed under the runtime meter, so this receipt does not
        // hash them a second time. An empty output receipt means the runtime
        // did not emit an action output.
        if !charged!(step.outcome == StepOutcome::Applied)
            || !charged!(before.clock_day == after.clock_day)
            || !charged!(step.outputs.is_empty())
            || !charged!(before.revision.checked_add(1) == Some(after.revision))
            || !charged!(after.operations.len() == before.operations.len().saturating_add(1))
            || !charged!(receipt_matches)
            || !charged!(after.data.events.len() > before.data.events.len())
        {
            return Ok(None);
        }
        Ok(Some(Self { before, after, operation, step }))
    }

    pub(super) fn binds_after(&self, snapshot: &ProjectSnapshot) -> bool {
        std::ptr::eq(self.after, snapshot)
    }

    pub(super) fn binds_before(&self, snapshot: &ProjectSnapshot) -> bool {
        std::ptr::eq(self.before, snapshot)
    }

    pub(super) fn operation(&self) -> &str {
        self.operation
    }

    pub(crate) fn matches_sealed_row(
        &self,
        recipe: &OwnedExecutionRecipe,
        event: &crate::product_contract::BusinessEvent,
        row: &Record,
        prior: Option<&Record>,
        day: i32,
        meter: &mut ProofMeter,
    ) -> Result<bool> {
        let Some(prior) = prior else {
            return Ok(false);
        };
        // `before` was loaded through ProductStore's full snapshot validator.
        // If this exact completion event and its final row are unchanged in
        // both snapshots, that validation already checked the projection over
        // the deterministically replayed event-time frame. Reuse only that
        // row's evidence; all current protected-row and policy checks above
        // this call still run. The private apply path obtains this event from
        // the runtime result whose input history is the validated `before`
        // snapshot, so its prior event prefix is preserved by construction.
        let row_ref = history::row_ref(row);
        let mut prior_validated_event = false;
        for candidate in &self.before.data.events {
            if metered_text_equal(&candidate.operation_id, &event.operation_id, meter)?
                && metered_text_equal(&candidate.id, &event.id, meter)?
            {
                prior_validated_event = metered_event_equal(candidate, event, meter)?;
                break;
            }
        }
        let mut before_row = None;
        for candidate in &self.before.data.records {
            if metered_text_equal(&candidate.entity, &row_ref.entity, meter)?
                && metered_text_equal(&candidate.id, &row_ref.record, meter)?
            {
                before_row = Some(candidate);
                break;
            }
        }
        let mut after_row = None;
        for candidate in &self.after.data.records {
            if metered_text_equal(&candidate.entity, &row_ref.entity, meter)?
                && metered_text_equal(&candidate.id, &row_ref.record, meter)?
            {
                after_row = Some(candidate);
                break;
            }
        }
        let mut matching_change = false;
        for change in &event.changes {
            meter.charge(1)?;
            if metered_text_equal(&change.entity, &row_ref.entity, meter)?
                && metered_text_equal(&change.record, &row_ref.record, meter)?
                && metered_values_equal(&change.after, &row.values, meter)?
            {
                matching_change = true;
                break;
            }
        }
        if prior_validated_event
            && event.day == day
            && matching_change
            && metered_record_option_equal(before_row, Some(row), meter)?
            && metered_record_option_equal(after_row, Some(row), meter)?
        {
            return Ok(true);
        }
        let row_preconditions = self.step.outcome == StepOutcome::Applied
            // Both snapshots were fully validated, and `apply_inner` retains
            // the active revision while it executes this exact target. The
            // content-addressed revision binds the program without serializing
            // its full source again for every protected row.
            && metered_text_equal(self.before.active_revision.as_str(), recipe.target().artifact.program_digest.as_str(), meter)?
            && metered_text_equal(self.after.active_revision.as_str(), recipe.target().artifact.program_digest.as_str(), meter)?
            && day == self.after.clock_day
            && !prior.archived
            && !row.archived
            && metered_text_equal(prior.created_program.as_str(), row.created_program.as_str(), meter)?
            && metered_flag(prior, &recipe.metadata().sealed, meter)? == Some(false)
            && metered_flag(row, &recipe.metadata().sealed, meter)? == Some(true);
        if !row_preconditions {
            return Ok(false);
        }
        let mut old = None;
        for candidate in &self.before.data.records {
            if metered_text_equal(&candidate.entity, &row_ref.entity, meter)?
                && metered_text_equal(&candidate.id, &row_ref.record, meter)?
            {
                old = Some(candidate);
                break;
            }
        }
        let mut current = None;
        for candidate in &self.after.data.records {
            if metered_text_equal(&candidate.entity, &row_ref.entity, meter)?
                && metered_text_equal(&candidate.id, &row_ref.record, meter)?
            {
                current = Some(candidate);
                break;
            }
        }
        if !metered_record_option_equal(old, Some(prior), meter)?
            || !metered_record_option_equal(current, Some(row), meter)?
        {
            return Ok(false);
        }
        let mut matched = false;
        for event in self.after.data.events.iter().skip(self.before.data.events.len()) {
            meter.charge(1)?;
            let mut changed = false;
            for change in &event.changes {
                meter.charge(1)?;
                if metered_text_equal(&change.entity, &row_ref.entity, meter)?
                    && metered_text_equal(&change.record, &row_ref.record, meter)?
                    && metered_values_equal(&change.after, &row.values, meter)?
                {
                    changed = true;
                    break;
                }
            }
            if metered_text_equal(&event.operation_id, self.operation, meter)?
                && event.day == day
                && changed
            {
                matched = true;
                break;
            }
        }
        Ok(matched)
    }
}
macro_rules! metered_projection {
    ($prepared:ident, $data:expr, $row:ident, $day:expr, $meter:ident, $metadata:ident) => {{
        let runtime = LocalRuntime::with_cancellation($meter.cancelled());
        let mut checks = crate::product_runtime::ProjectionValidation::default();
        let mut captured = BTreeSet::new();
        for (i, projection) in $prepared.projections().iter().enumerate() {
            if !captured.insert(&$metadata.saved[i]) {
                continue;
            }
            let projection_identity = canonical_digest(
                IdentityDomain::Data,
                &(projection, $prepared.active()),
            )?;
            let row_local = crate::product_store::scope::owned_replay::row_local_projection(
                &projection.candidate, &projection.binding,
            )
                && projection.baseline.as_ref().is_none_or(|baseline|
                    crate::product_store::scope::owned_replay::row_local_projection(
                        baseline, &projection.binding,
                    ));
            let query_scope = if row_local { None } else {
                crate::product_store::scope::owned_replay::correlated_query_scope(
                    projection, $prepared.active(),
                )
            };
            let row_identity = if row_local || query_scope.is_some() {
                crate::product_store::scope::owned_replay::row_local_projection_identity(
                    projection, $row,
                )?
            } else {
                canonical_digest(IdentityDomain::Data, $row)?
            };
            let data_identity = if row_local {
                $meter.charge(canonical_bytes(&($data.project_id.clone(), &$data.schema))?.len() as u64)?;
                canonical_digest(
                    IdentityDomain::Data,
                    &("row-local-projection", &$data.project_id, &$data.schema),
                )?
            } else if let Some(query_scope) = &query_scope {
                let row_reference = DataValue::Reference {
                    entity: $row.entity.clone(),
                    record: $row.id.clone(),
                };
                $meter.charge($data.records.len() as u64)?;
                let related_records: Vec<_> = $data.records.iter().filter(|record| {
                    query_scope.get(&record.entity).is_some_and(|fields| fields.iter().any(|field|
                        record.values.get(field) == Some(&row_reference)
                    ))
                }).collect();
                let scoped = (&$data.project_id, &$data.schema, &$row.entity, &$row.id, &related_records);
                $meter.charge(canonical_bytes(&scoped)?.len() as u64)?;
                canonical_digest(IdentityDomain::Data, &scoped)?
            } else {
                $meter.charge(canonical_bytes(&(&$data.project_id, &$data.schema, &$data.records))?.len() as u64)?;
                canonical_digest(
                    IdentityDomain::Data,
                    &(&$data.project_id, &$data.schema, &$data.records),
                )?
            };
            let projection_key = (
                $prepared.target().artifact.program_digest.clone(),
                0,
                $day,
                data_identity,
                projection_identity,
                row_identity.clone(),
            );
            let value = if let Some(value) = $meter.cached_protected_projection(&projection_key) {
                $meter.charge(canonical_bytes(&value)?.len() as u64)?;
                $meter.charge(0)?;
                value
            } else {
                let available = $meter.remaining_for_admission();
                let limits = $meter.projection_runtime()?;
                let (value, fuel_used) = runtime.evaluate_record_projection_and_fuel_with(
                    &mut checks,
                    limits,
                    $prepared.target(),
                    $data,
                    &history::row_ref($row),
                    &projection.binding,
                    &$prepared.capture_expression(projection)?,
                    &projection.host_value_type,
                    $day,
                ).map_err(|error| {
                    if available < RuntimeLimits::default().fuel
                        && matches!(&error, crate::product_contract::AdapterError::BudgetExhausted(message)
                            if message == "evaluation fuel exhausted")
                    {
                        crate::product_store::scope::common_fact_admission::refuse(
                            "budget", "cumulative proof/initialization budget exhausted",
                        )
                    } else {
                        crate::product_store::StoreError::Runtime(error)
                    }
                })?;
                $meter.charge(fuel_used)?;
                $meter.remember_protected_projection(projection_key, value.clone());
                value
            };
            if $row.values.get(&$metadata.saved[i]) != Some(&value) {
                return Err(crate::product_store::scope::owned_replay::err(
                    "saved completion value does not regenerate from its historical frame",
                ));
            }
        }
    }};
}
pub(super) use metered_projection;

macro_rules! protected_row_body {
    ($prepared:ident, $data:expr, $row:ident, $prior:ident, $day:expr, $meter:ident, $evidence:expr, $event:expr, [$($early_success:tt)*], [$($finish:tt)*]) => {
        crate::product_store::scope::owned_replay::protected_row_body!($prepared, $data, $row, $prior, $day, $meter, $evidence, $event,
            [$($early_success)*], [$($finish)*], metadata, [
                crate::product_store::scope::owned_replay::metered_projection!($prepared, $data, $row, $day, $meter, metadata);
            ])
    };
    ($prepared:ident, $data:expr, $row:ident, $prior:ident, $day:expr, $meter:ident, $evidence:expr, $event:expr, [$($early_success:tt)*], [$($finish:tt)*], $metadata:ident, [$($projection:tt)*]) => {{
    let proof = &$prepared.initial().proof;
    let $metadata = $prepared.metadata();
    for field in $metadata.fields(proof) {
        validate_value(
            $row.values
                .get(&field.id)
                .ok_or_else(|| crate::product_store::scope::owned_replay::err("missing capture cell is not captured Null"))?,
            &field.value_type,
            0,
        )?;
    }
    if let Some(key) = &$metadata.revision {
        if $row.values.get(key)
            != Some(&DataValue::Integer {
                value: i64::try_from($row.revision)
                    .map_err(|_| crate::product_store::scope::owned_replay::err("root revision exceeds counter"))?,
            })
        {
            return Err(crate::product_store::scope::owned_replay::err("root revision differs from protected event counter"));
        }
    }
    let expected = $prior
        .map(|r| crate::product_store::scope::owned_replay::flag(r, &$metadata.member))
        .transpose()?
        .unwrap_or_else(|| $prepared.active() && crate::product_store::scope::owned_replay::member(proof, $row, false));
    if crate::product_store::scope::owned_replay::flag($row, &$metadata.member)? != expected {
        return Err(crate::product_store::scope::owned_replay::err("immutable owned population changed"));
    }
    if let Some($prior) = $prior {
        if $row.archived != $prior.archived || $row.created_program != $prior.created_program {
            return Err(crate::product_store::scope::owned_replay::err("owned identity/archive changed"));
        }
        if crate::product_store::scope::owned_replay::flag($prior, &$metadata.sealed)? {
            if $row != $prior {
                return Err(crate::product_store::scope::owned_replay::err("sealed business row or capture changed"));
            }
            $($early_success)*
        }
    } else if $row.archived || $row.created_program != $prepared.target().artifact.program_digest {
        return Err(crate::product_store::scope::owned_replay::err("future root lacks actual compiler provenance"));
    }
    if crate::product_store::scope::owned_replay::flag($row, &$metadata.sealed)? {
        if !$prepared.completed($row)?
            || $row.values.get(&$metadata.day) != Some(&DataValue::Date { days: $day })
            || $row.values.get(&$metadata.origin)
                != Some(&DataValue::Text {
                    value: $metadata.identity.as_str().into(),
                })
        {
            return Err(crate::product_store::scope::owned_replay::err("seal lacks exact completion provenance"));
        }
        let applied_evidence: Option<&crate::product_store::scope::owned_replay::AppliedTransitionEvidence<'_>> = $evidence;
        let reused_projection = match applied_evidence {
            Some(evidence) => match $event {
                Some(event) => evidence.matches_sealed_row($prepared, event, $row, $prior, $day, $meter)?,
                None => false,
            },
            None => false,
        };
        if !reused_projection {
            $($projection)*
        }
    } else {
        if $prepared.completed($row)?
            || $metadata
                .defaults(proof, expected)?
                .iter()
                .any(|(k, v)| Some(k) != $metadata.revision.as_ref() && $row.values.get(k) != Some(v))
        {
            return Err(crate::product_store::scope::owned_replay::err("unsealed root has completed or altered capture state"));
        }
    }
    $($finish)*
    }};
}

pub(super) fn row_local_projection(expression: &Expr, binding: &str) -> bool {
    match expression {
        Expr::Literal { .. } | Expr::State { .. } | Expr::Today => true,
        Expr::Variable { name } => name == binding,
        Expr::Field { record, .. } => matches!(record.as_ref(), Expr::Variable { name } if name == binding),
        Expr::Lower { value: record }
        | Expr::Not { value: record } => row_local_projection(record, binding),
        Expr::Equal { left, right }
        | Expr::Less { left, right }
        | Expr::Add { left, right }
        | Expr::Subtract { left, right }
        | Expr::Concat { left, right }
        | Expr::TextContains {
            text: left,
            search: right,
        }
        | Expr::Coalesce {
            value: left,
            fallback: right,
        }
        | Expr::DateAdd {
            date: left,
            days: right,
        }
        | Expr::DateDifference {
            later: left,
            earlier: right,
        } => row_local_projection(left, binding) && row_local_projection(right, binding),
        Expr::If {
            condition,
            then_value,
            else_value,
        } => {
            row_local_projection(condition, binding)
                && row_local_projection(then_value, binding)
                && row_local_projection(else_value, binding)
        }
        Expr::And { values } | Expr::Or { values } => values
            .iter()
            .all(|value| row_local_projection(value, binding)),
        Expr::Query { .. }
        | Expr::Filter { .. }
        | Expr::Map { .. }
        | Expr::Count { .. }
        | Expr::Any { .. }
        | Expr::All { .. }
        | Expr::Sum { .. }
        | Expr::Contains { .. } => false,
    }
}

fn bound_record_path(expression: &Expr, binding: &str) -> Option<Vec<String>> {
    match expression {
        Expr::Variable { name } if name == binding => Some(Vec::new()),
        Expr::Field { record, field } => {
            let mut path = bound_record_path(record, binding)?;
            path.push(field.clone());
            Some(path)
        }
        _ => None,
    }
}

fn collect_bound_record_fields(expression: &Expr, binding: &str, fields: &mut BTreeSet<String>) {
    match expression {
        Expr::Field { record, field } => {
            if let Some(path) = bound_record_path(record, binding) {
                fields.insert(path.first().cloned().unwrap_or_else(|| field.clone()));
            }
            collect_bound_record_fields(record, binding, fields);
        }
        Expr::Lower { value } | Expr::Not { value } => {
            collect_bound_record_fields(value, binding, fields);
        }
        Expr::Equal { left, right }
        | Expr::Less { left, right }
        | Expr::Add { left, right }
        | Expr::Subtract { left, right }
        | Expr::Concat { left, right }
        | Expr::TextContains {
            text: left,
            search: right,
        }
        | Expr::Coalesce {
            value: left,
            fallback: right,
        }
        | Expr::DateAdd {
            date: left,
            days: right,
        }
        | Expr::DateDifference {
            later: left,
            earlier: right,
        } => {
            collect_bound_record_fields(left, binding, fields);
            collect_bound_record_fields(right, binding, fields);
        }
        Expr::If {
            condition,
            then_value,
            else_value,
        } => {
            collect_bound_record_fields(condition, binding, fields);
            collect_bound_record_fields(then_value, binding, fields);
            collect_bound_record_fields(else_value, binding, fields);
        }
        Expr::And { values } | Expr::Or { values } => {
            for value in values {
                collect_bound_record_fields(value, binding, fields);
            }
        }
        Expr::Query {
            predicate, sort, ..
        } => {
            collect_bound_record_fields(predicate, binding, fields);
            for key in sort {
                collect_bound_record_fields(&key.value, binding, fields);
            }
        }
        Expr::Count { items } => collect_bound_record_fields(items, binding, fields),
        Expr::Literal { .. }
        | Expr::Variable { .. }
        | Expr::State { .. }
        | Expr::Today
        | Expr::Filter { .. }
        | Expr::Map { .. }
        | Expr::Any { .. }
        | Expr::All { .. }
        | Expr::Sum { .. }
        | Expr::Contains { .. } => {}
    }
}

pub(super) fn row_local_projection_identity(
    projection: &OwnedProjectionRecipe,
    row: &Record,
) -> Result<Digest> {
    let mut fields = BTreeSet::new();
    collect_bound_record_fields(&projection.candidate, &projection.binding, &mut fields);
    if let Some(baseline) = &projection.baseline {
        collect_bound_record_fields(baseline, &projection.binding, &mut fields);
    }
    Ok(canonical_digest(
        IdentityDomain::Data,
        &(
            &row.entity,
            &row.id,
            fields
                .into_iter()
                .map(|field| {
                    let value = row.values.get(&field);
                    (field, value)
                })
                .collect::<Vec<_>>(),
        ),
    )?)
}

fn direct_query_row_field<'a>(expression: &'a Expr, query_binding: &str) -> Option<&'a str> {
    match expression {
        Expr::Field { record, field } if matches!(&**record, Expr::Variable { name } if name == query_binding) => {
            Some(field)
        }
        _ => None,
    }
}

fn correlated_query_field(
    expression: &Expr,
    query_binding: &str,
    row_binding: &str,
) -> Option<String> {
    match expression {
        Expr::Equal { left, right } => {
            if direct_query_row_field(left, query_binding).is_some()
                && matches!(&**right, Expr::Variable { name } if name == row_binding)
            {
                direct_query_row_field(left, query_binding).map(str::to_owned)
            } else if direct_query_row_field(right, query_binding).is_some()
                && matches!(&**left, Expr::Variable { name } if name == row_binding)
            {
                direct_query_row_field(right, query_binding).map(str::to_owned)
            } else {
                None
            }
        }
        Expr::And { values } => values
            .iter()
            .find_map(|value| correlated_query_field(value, query_binding, row_binding)),
        _ => None,
    }
}

fn contains_query(expression: &Expr) -> bool {
    match expression {
        Expr::Query { .. } => true,
        Expr::Field { record, .. }
        | Expr::Lower { value: record }
        | Expr::Not { value: record } => contains_query(record),
        Expr::Equal { left, right }
        | Expr::Less { left, right }
        | Expr::Add { left, right }
        | Expr::Subtract { left, right }
        | Expr::Concat { left, right }
        | Expr::TextContains {
            text: left,
            search: right,
        }
        | Expr::Coalesce {
            value: left,
            fallback: right,
        }
        | Expr::DateAdd {
            date: left,
            days: right,
        }
        | Expr::DateDifference {
            later: left,
            earlier: right,
        } => contains_query(left) || contains_query(right),
        Expr::If {
            condition,
            then_value,
            else_value,
        } => contains_query(condition) || contains_query(then_value) || contains_query(else_value),
        Expr::And { values } | Expr::Or { values } => values.iter().any(contains_query),
        Expr::Count { items }
        | Expr::Any { items, .. }
        | Expr::All { items, .. }
        | Expr::Sum { items, .. }
        | Expr::Filter { items, .. }
        | Expr::Map { items, .. } => contains_query(items),
        Expr::Contains { items, value } => contains_query(items) || contains_query(value),
        Expr::Literal { .. } | Expr::Variable { .. } | Expr::State { .. } | Expr::Today => false,
    }
}

fn collect_correlated_queries(
    expression: &Expr,
    row_binding: &str,
    scopes: &mut BTreeMap<String, BTreeSet<String>>,
) -> bool {
    match expression {
        Expr::Query {
            entity,
            binding,
            predicate,
            sort,
            ..
        } => {
            if binding == row_binding
                || !collect_correlated_queries(predicate, row_binding, &mut BTreeMap::new())
                || sort.iter().any(|key| !collect_correlated_queries(&key.value, row_binding, &mut BTreeMap::new()))
                || contains_query(predicate)
                || sort.iter().any(|key| contains_query(&key.value))
            {
                return false;
            }
            let Some(field) = correlated_query_field(predicate, binding, row_binding) else {
                return false;
            };
            scopes.entry(entity.clone()).or_default().insert(field);
            true
        }
        Expr::Any { .. } | Expr::All { .. } | Expr::Sum { .. } => false,
        Expr::Count { items } => collect_correlated_queries(items, row_binding, scopes),
        Expr::Equal { left, right }
        | Expr::Less { left, right }
        | Expr::Add { left, right }
        | Expr::Subtract { left, right }
        | Expr::Concat { left, right }
        | Expr::TextContains {
            text: left,
            search: right,
        }
        | Expr::Coalesce {
            value: left,
            fallback: right,
        }
        | Expr::DateAdd {
            date: left,
            days: right,
        }
        | Expr::DateDifference {
            later: left,
            earlier: right,
        } => {
            collect_correlated_queries(left, row_binding, scopes)
                && collect_correlated_queries(right, row_binding, scopes)
        }
        Expr::If {
            condition,
            then_value,
            else_value,
        } => {
            collect_correlated_queries(condition, row_binding, scopes)
                && collect_correlated_queries(then_value, row_binding, scopes)
                && collect_correlated_queries(else_value, row_binding, scopes)
        }
        Expr::And { values } | Expr::Or { values } => values
            .iter()
            .all(|value| collect_correlated_queries(value, row_binding, scopes)),
        Expr::Field { record, .. } => matches!(record.as_ref(), Expr::Variable { .. }),
        Expr::Lower { value: record }
        | Expr::Not { value: record } => collect_correlated_queries(record, row_binding, scopes),
        Expr::Filter { .. } | Expr::Map { .. } | Expr::Contains { .. } => false,
        Expr::Literal { .. } | Expr::Variable { .. } | Expr::State { .. } | Expr::Today => true,
    }
}

pub(super) fn correlated_query_scope(
    projection: &OwnedProjectionRecipe,
    active: bool,
) -> Option<BTreeMap<String, BTreeSet<String>>> {
    let expression = if active {
        &projection.candidate
    } else {
        projection.baseline.as_ref()?
    };
    let mut scopes = BTreeMap::new();
    if collect_correlated_queries(expression, &projection.binding, &mut scopes)
        && !scopes.is_empty()
    {
        Some(scopes)
    } else {
        None
    }
}

#[cfg(test)]
mod projection_memo_tests {
    use super::*;

    #[test]
    fn row_local_projection_memo_requires_exact_binding_and_rejects_data_queries() {
        let local = Expr::Equal {
            left: Box::new(Expr::Field {
                record: Box::new(Expr::Variable {
                    name: "record".into(),
                }),
                field: "status".into(),
            }),
            right: Box::new(Expr::Literal {
                value_type: Type::Text,
                value: DataValue::Text {
                    value: "done".into(),
                },
            }),
        };
        assert!(row_local_projection(&local, "record"));
        assert!(!row_local_projection(&local, "other"));

        let query = Expr::Query {
            entity: "job".into(),
            binding: "candidate".into(),
            predicate: Box::new(local.clone()),
            sort: Vec::new(),
            limit: MAX_COLLECTION,
            include_archived: false,
        };
        assert!(!row_local_projection(&query, "record"));
    }

    #[test]
    fn row_local_projection_identity_ignores_unread_fields_but_binds_read_values() {
        let projection = OwnedProjectionRecipe {
            location: "completion.status".into(),
            destination: OwnedProjectionDestination::RootCount {
                observable: "completed".into(),
                include_archived: false,
            },
            binding: "record".into(),
            value_type: Type::Text,
            host_value_type: Type::Text,
            absent_value: None,
            baseline: None,
            candidate: Expr::Field {
                record: Box::new(Expr::Variable {
                    name: "record".into(),
                }),
                field: "status".into(),
            },
            capture_required: true,
        };
        let program = canonical_digest(IdentityDomain::Data, &"program").unwrap();
        let row = |revision, status: &str, audit: &str| Record {
            entity: "job".into(),
            id: "one".into(),
            revision,
            created_program: program.clone(),
            archived: false,
            values: [
                (
                    "status".into(),
                    DataValue::Text {
                        value: status.into(),
                    },
                ),
                (
                    "audit".into(),
                    DataValue::Text {
                        value: audit.into(),
                    },
                ),
            ]
            .into_iter()
            .collect(),
        };
        assert_eq!(
            row_local_projection_identity(&projection, &row(1, "done", "first")).unwrap(),
            row_local_projection_identity(&projection, &row(8, "done", "later")).unwrap(),
        );
        assert_ne!(
            row_local_projection_identity(&projection, &row(8, "done", "later")).unwrap(),
            row_local_projection_identity(&projection, &row(9, "open", "later")).unwrap(),
        );

        let query_projection = OwnedProjectionRecipe {
            candidate: Expr::Query {
                entity: "job".into(),
                binding: "candidate".into(),
                predicate: Box::new(Expr::And {
                    values: vec![
                        Expr::Equal {
                            left: Box::new(Expr::Field {
                                record: Box::new(Expr::Variable {
                                    name: "candidate".into(),
                                }),
                                field: "owner".into(),
                            }),
                            right: Box::new(Expr::Variable {
                                name: "record".into(),
                            }),
                        },
                        Expr::Equal {
                            left: Box::new(Expr::Field {
                                record: Box::new(Expr::Variable {
                                    name: "candidate".into(),
                                }),
                                field: "status".into(),
                            }),
                            right: Box::new(Expr::Field {
                                record: Box::new(Expr::Variable {
                                    name: "record".into(),
                                }),
                                field: "status".into(),
                            }),
                        },
                    ],
                }),
                sort: Vec::new(),
                limit: MAX_COLLECTION,
                include_archived: false,
            },
            ..projection
        };
        assert_ne!(
            row_local_projection_identity(&query_projection, &row(8, "done", "later")).unwrap(),
            row_local_projection_identity(&query_projection, &row(9, "open", "later")).unwrap(),
            "correlated-query row reads must be bound into the projection memo key",
        );
        let counted = OwnedProjectionRecipe {
            candidate: Expr::Count { items: Box::new(query_projection.candidate.clone()) },
            ..query_projection
        };
        assert_ne!(
            row_local_projection_identity(&counted, &row(8, "done", "later")).unwrap(),
            row_local_projection_identity(&counted, &row(8, "open", "later")).unwrap(),
        );
    }

    #[test]
    fn query_cache_scope_requires_a_positive_row_reference_equality() {
        let query = |predicate| Expr::Count {
            items: Box::new(Expr::Query {
                entity: "pause".into(),
                binding: "pause_row".into(),
                predicate: Box::new(predicate),
                sort: Vec::new(),
                limit: MAX_COLLECTION,
                include_archived: false,
            }),
        };
        let recipe = |candidate| OwnedProjectionRecipe {
            location: "pause-count".into(),
            destination: OwnedProjectionDestination::RootCount {
                observable: "pause-count".into(),
                include_archived: false,
            },
            binding: "record".into(),
            value_type: Type::Integer,
            host_value_type: Type::Integer,
            absent_value: None,
            baseline: None,
            candidate,
            capture_required: true,
        };
        let relation = Expr::Equal {
            left: Box::new(Expr::Field {
                record: Box::new(Expr::Variable {
                    name: "pause_row".into(),
                }),
                field: "job".into(),
            }),
            right: Box::new(Expr::Variable {
                name: "record".into(),
            }),
        };
        assert_eq!(
            correlated_query_scope(&recipe(query(relation)), true).unwrap(),
            [("pause".into(), ["job".into()].into_iter().collect())]
                .into_iter()
                .collect(),
        );
        let uncorrelated = Expr::Equal {
            left: Box::new(Expr::Field {
                record: Box::new(Expr::Variable {
                    name: "pause_row".into(),
                }),
                field: "pending".into(),
            }),
            right: Box::new(Expr::Literal {
                value_type: Type::Boolean,
                value: DataValue::Boolean { value: true },
            }),
        };
        assert!(correlated_query_scope(&recipe(query(uncorrelated)), true).is_none());
    }
}

macro_rules! native_completed_projection {
    ($prepared:ident, $data:expr, $row:ident, $day:expr, $meter:expr, $limits:expr, $metadata:ident) => {{
        let runtime = LocalRuntime::with_cancellation($meter.cancelled());
        let mut checks = crate::product_runtime::ProjectionValidation::default();
        let mut captured = BTreeSet::new();
        for (i, projection) in $prepared.projections().iter().enumerate() {
            if !captured.insert(&$metadata.saved[i]) {
                continue;
            }
            let value = runtime.evaluate_record_projection_with(
                &mut checks,
                $limits,
                $prepared.target(),
                $data,
                &history::row_ref($row),
                &projection.binding,
                &$prepared.capture_expression(projection)?,
                &projection.host_value_type,
                $day,
            )?;
            if $row.values.get(&$metadata.saved[i]) != Some(&value) {
                return Err(crate::product_store::scope::owned_replay::err(
                    "saved completion value does not regenerate from its historical frame",
                ));
            }
        }
    }};
}
pub(super) use native_completed_projection;
pub(super) use protected_row_body;

pub(super) fn protected_row(
    prepared: &OwnedExecutionRecipe,
    data: &DataSnapshot,
    row: &Record,
    prior: Option<&Record>,
    day: i32,
    meter: &mut ProofMeter,
) -> Result<()> {
    protected_row_with_evidence(prepared, data, row, prior, day, meter, None, None)
}
pub(super) fn protected_row_with_evidence(
    prepared: &OwnedExecutionRecipe,
    data: &DataSnapshot,
    row: &Record,
    prior: Option<&Record>,
    day: i32,
    meter: &mut ProofMeter,
    evidence: Option<&AppliedTransitionEvidence<'_>>,
    event: Option<&crate::product_contract::BusinessEvent>,
) -> Result<()> {
    protected_row_body!(prepared, data, row, prior, day, meter, evidence, event, [return Ok(());], [Ok(())])
}

pub(super) fn owned_entity(prepared: &OwnedExecutionRecipe, entity: &str) -> bool {
    entity == prepared.metadata().root
        || prepared.auxiliaries()
            .any(|a| a.entity == entity)
}
pub(super) fn event_revision(prepared: &OwnedExecutionRecipe, values: &Values, previous: u64) -> Result<u64> {
    let key = prepared
        .metadata()
        .revision
        .as_ref()
        .ok_or_else(|| err("owned revision counter missing"))?;
    let Some(DataValue::Integer { value }) = values.get(key) else {
        return Err(err("owned event revision stamp missing"));
    };
    let actual = u64::try_from(*value).map_err(|_| err("negative owned revision stamp"))?;
    if actual <= previous || actual - previous > RuntimeLimits::default().transaction_writes as u64
    {
        return Err(err(
            "owned event revision stamp exceeds real transaction-write bounds",
        ));
    }
    Ok(actual)
}
/// Rebuild every event's exact value frame before checking new seals. Evaluating
/// against the final shared facts would silently rewrite completed history.
pub(super) fn validate_history(
    prepared: &OwnedExecutionRecipe,
    data: &DataSnapshot,
    day: i32,
    meter: &mut ProofMeter,
) -> Result<()> {
    validate_recipe_history_from(
        prepared,
        prepared.seed(),
        prepared.basis().clock_day,
        data,
        day,
        meter,
    )
}
pub(super) fn validate_recipe_history_from(
    prepared: &OwnedExecutionRecipe,
    seed: &DataSnapshot,
    seed_day: i32,
    data: &DataSnapshot,
    day: i32,
    meter: &mut ProofMeter,
) -> Result<()> {
    validate_recipe_history_with(prepared, seed, seed_day, data, day, meter, &mut |_, _| {
        Ok(())
    })
}
/// The visitor receives the same complete authenticated frames as capture and
/// owner validation. It cannot replace or skip any history proof.
macro_rules! recipe_history_body {
    ($prepared:ident, $seed:expr, $seed_day:expr, $data:expr, $day:expr, $meter:expr,
     [$($seed_call:tt)*], [$($row_call:tt)*], [$($event_call:tt)*], [$($final_call:tt)*], $frame:ident, $row:ident, $old:ident, $event:ident) => {
        crate::product_store::scope::owned_replay::recipe_history_body!($prepared, $seed, $seed_day, $data, $day, $meter,
            [$($seed_call)*], [$($row_call)*], [$($event_call)*], [$($final_call)*], $frame, $row, $old, $event,
            [$meter.charge(canonical_bytes($data)?.len() as u64)?;])
    };
    ($prepared:ident, $seed:expr, $seed_day:expr, $data:expr, $day:expr, $meter:expr,
     [$($seed_call:tt)*], [$($row_call:tt)*], [$($event_call:tt)*], [$($final_call:tt)*], $frame:ident, $row:ident, $old:ident, $event:ident,
     [$($serialization:tt)*]) => {{
    $($serialization)*
    $data.validate()?;
    validate_day($day)?;
    if $data.schema != $seed.schema
        || $data.project_id != $seed.project_id
        || !$data.events.starts_with(&$seed.events)
        || $data.generation < $seed.generation
        || $day < $seed_day
    {
        return Err(crate::product_store::scope::owned_replay::err(
            "source schema, original events or historical clock changed",
        ));
    }
    $($seed_call)*
    let mut $frame = $seed.clone();
    let mut revisions =
        revision_history::RevisionHistory::new($seed, |r| !crate::product_store::scope::owned_replay::owned_entity($prepared, &r.entity));
    let mut prior_day = $seed_day;
    for $event in &$data.events[$seed.events.len()..] {
        $meter.charge(1)?;
        let event_id = canonical_digest(
            IdentityDomain::Input,
            &(
                &$event.operation_id,
                &$prepared.target().artifact.program_digest,
            ),
        )?;
        if $frame.generation.checked_add(1) != Some($event.sequence)
            || $event.day < prior_day
            || $event.id != format!("event-{}", &event_id.as_str()[..32])
        {
            return Err(crate::product_store::scope::owned_replay::err(
                "event sequence/day/identity differs from the actual runtime chain",
            ));
        }
        prior_day = $event.day;
        if $event.program != $prepared.target().artifact.program_digest
            || $event.day > $day
            || !$prepared
                .target()
                .program
                .actions
                .iter()
                .any(|a| a.id == $event.action)
            || !$event.outputs.is_empty()
        {
            return Err(crate::product_store::scope::owned_replay::err(
                "event has unsupported producer, action, clock or output",
            ));
        }
        let prior = $frame.clone();
        let mut shared_writes = Vec::new();
        let mut exact_writes = 0u64;
        for change in &$event.changes {
            $meter.charge(1)?;
            if !$prepared.active()
                && $prepared.auxiliaries()
                    .any(|a| a.entity == change.entity)
            {
                return Err(crate::product_store::scope::owned_replay::err("inactive producer mutated dormant auxiliary history"));
            }
            if let Some($row) = $frame
                .records
                .iter_mut()
                .find(|r| r.entity == change.entity && r.id == change.record)
            {
                if change.before.as_ref() != Some(&$row.values) || $row.archived {
                    return Err(crate::product_store::scope::owned_replay::err("event before-values or archived facts changed"));
                }
                if $row.entity == $prepared.metadata().root && crate::product_store::scope::owned_replay::flag($row, &$prepared.metadata().sealed)?
                {
                    return Err(crate::product_store::scope::owned_replay::err("event attempted an Update on an already sealed root"));
                }
                $row.values = change.after.clone();
                $row.archived = change.archived;
                let old_revision = $row.revision;
                $row.revision = if crate::product_store::scope::owned_replay::owned_entity($prepared, &$row.entity) {
                    crate::product_store::scope::owned_replay::event_revision($prepared, &change.after, old_revision)?
                } else {
                    old_revision
                        .checked_add(1)
                        .ok_or_else(|| crate::product_store::scope::owned_replay::err("record revision overflow"))?
                };
                if crate::product_store::scope::owned_replay::owned_entity($prepared, &$row.entity) {
                    exact_writes = exact_writes
                        .checked_add($row.revision - old_revision)
                        .ok_or_else(|| crate::product_store::scope::owned_replay::err("owned write count overflow"))?;
                } else {
                    shared_writes.push(($row.entity.clone(), $row.id.clone()));
                }
            } else {
                if change.before.is_some() || change.archived {
                    return Err(crate::product_store::scope::owned_replay::err("record birth is missing or archived"));
                }
                let revision = if crate::product_store::scope::owned_replay::owned_entity($prepared, &change.entity) {
                    crate::product_store::scope::owned_replay::event_revision($prepared, &change.after, 0)?
                } else {
                    1
                };
                if crate::product_store::scope::owned_replay::owned_entity($prepared, &change.entity) {
                    exact_writes = exact_writes
                        .checked_add(revision)
                        .ok_or_else(|| crate::product_store::scope::owned_replay::err("owned birth write count overflow"))?;
                } else {
                    shared_writes.push((change.entity.clone(), change.record.clone()));
                }
                $frame.records.push(Record {
                    entity: change.entity.clone(),
                    id: change.record.clone(),
                    revision,
                    created_program: $event.program.clone(),
                    archived: false,
                    values: change.after.clone(),
                });
            }
        }
        revisions.event(shared_writes, exact_writes, $meter)?;
        $frame.generation = $event.sequence;
        $frame.events.push($event.clone());
        $frame.validate()?;
        for change in &$event.changes {
            let $row = $frame
                .records
                .iter()
                .find(|r| r.entity == change.entity && r.id == change.record)
                .ok_or_else(|| crate::product_store::scope::owned_replay::err("changed row missing"))?;
            let $old = prior
                .records
                .iter()
                .find(|r| r.entity == $row.entity && r.id == $row.id);
            if $row.entity == $prepared.metadata().root {
                $($row_call)*
            }
            for auxiliary in $prepared.auxiliaries()
                .filter(|a| a.entity == $row.entity)
            {
                let Some(DataValue::Reference { entity, record }) =
                    $row.values.get(&auxiliary.owner_field)
                else {
                    return Err(crate::product_store::scope::owned_replay::err("auxiliary owner is not a required reference"));
                };
                let owner = $frame
                    .records
                    .iter()
                    .find(|r| {
                        &r.entity == entity
                            && &r.id == record
                            && r.entity == $prepared.metadata().root
                    })
                    .ok_or_else(|| crate::product_store::scope::owned_replay::err("auxiliary root missing or foreign"))?;
                if !crate::product_store::scope::owned_replay::flag(owner, &$prepared.metadata().member)? {
                    return Err(crate::product_store::scope::owned_replay::err("auxiliary escaped its frozen cohort"));
                }
                if let Some($old) = $old {
                    if $old.values.get(&auxiliary.owner_field)
                        != $row.values.get(&auxiliary.owner_field)
                        || $row.archived != $old.archived
                        || $row.created_program != $old.created_program
                    {
                        return Err(crate::product_store::scope::owned_replay::err("auxiliary immutable owner/identity changed"));
                    }
                    if prior.records.iter().any(|r| {
                        &r.entity == entity
                            && &r.id == record
                            && crate::product_store::scope::owned_replay::flag(r, &$prepared.metadata().sealed).unwrap_or(false)
                    }) {
                        return Err(crate::product_store::scope::owned_replay::err("sealed owner's auxiliary was updated"));
                    }
                } else if $row.archived
                    || crate::product_store::scope::owned_replay::flag(owner, &$prepared.metadata().sealed)?
                    || $row.created_program != $prepared.target().artifact.program_digest
                {
                    return Err(crate::product_store::scope::owned_replay::err("auxiliary birth lacks live owned provenance"));
                }
            }
        }
        $($event_call)*
    }
    if $frame.generation != $data.generation
        || $frame
            .records
            .iter()
            .map(|r| (&r.entity, &r.id))
            .collect::<Vec<_>>()
            != $data
                .records
                .iter()
                .map(|r| (&r.entity, &r.id))
                .collect::<Vec<_>>()
    {
        return Err(crate::product_store::scope::owned_replay::err(
            "current generation or record order differs from event history",
        ));
    }
    if $frame.records.len() != $data.records.len() {
        return Err(crate::product_store::scope::owned_replay::err("record disappeared or lacks event provenance"));
    }
    for expected in &$frame.records {
        let actual = $data
            .records
            .iter()
            .find(|r| r.entity == expected.entity && r.id == expected.id)
            .ok_or_else(|| crate::product_store::scope::owned_replay::err("retained record missing"))?;
        if actual.values != expected.values
            || actual.archived != expected.archived
            || actual.created_program != expected.created_program
            || actual.revision < expected.revision
        {
            return Err(crate::product_store::scope::owned_replay::err("current row differs from authenticated event history"));
        }
        // Owned revision stamps are emitted in the same actual business Update,
        // including the completion capture Update. They add no write or ordinal.
        if crate::product_store::scope::owned_replay::owned_entity($prepared, &expected.entity)
            && (actual.revision != expected.revision
                || actual.revision > (i64::MAX as u64).saturating_sub(10_000_000))
        {
            return Err(crate::product_store::scope::owned_replay::err(
                "current owned revision differs from its exact protected history",
            ));
        }
        // Initial sealed rows never receive any business write at all.
        if $seed.records.iter().any(|r| {
            r.entity == expected.entity
                && r.id == expected.id
                && r.entity == $prepared.metadata().root
                && crate::product_store::scope::owned_replay::flag(r, &$prepared.metadata().sealed).unwrap_or(false)
                && actual != r
        }) {
            return Err(crate::product_store::scope::owned_replay::err("initial completed record/revision changed"));
        }
    }
    revisions.validate($data, $meter)?;
    $($final_call)*
    }};
}
pub(super) use recipe_history_body;

pub(super) fn validate_recipe_history_with(
    prepared: &OwnedExecutionRecipe,
    seed: &DataSnapshot,
    seed_day: i32,
    data: &DataSnapshot,
    day: i32,
    meter: &mut ProofMeter,
    visit: &mut dyn FnMut(&DataSnapshot, &mut ProofMeter) -> Result<()>,
) -> Result<()> {
    recipe_history_body!(prepared, seed, seed_day, data, day, meter,
        [visit(seed, meter)?;], [protected_row(prepared, &frame, row, old, event.day, meter)?;],
        [visit(&frame, meter)?;], [visit(data, meter)], frame, row, old, event)
}

/// Validate only the runtime event appended to a fully validated current
/// snapshot. The previous events and producer intervals are already covered by
/// the exact registry bound to `before`; rebuilding those immutable frames on
/// every ordinary action needlessly spends the same cumulative proof budget.
pub(super) fn validate_applied_event_append(
    prepared: &OwnedExecutionRecipe,
    before: &ProjectSnapshot,
    after: &ProjectSnapshot,
    meter: &mut ProofMeter,
) -> Result<()> {
    if after.data.events.len() != before.data.events.len().saturating_add(1)
        || !after.data.events.starts_with(&before.data.events)
    {
        return Err(err("applied runtime transition is not one exact event append"));
    }
    validate_recipe_history_with(
        prepared,
        &before.data,
        before.clock_day,
        &after.data,
        after.clock_day,
        meter,
        &mut |_, _| Ok(()),
    )
}

#[derive(Clone)]
pub(super) struct OwnedExecutionContext {
    pub snapshot: ProjectSnapshot,
    pub registry: Arc<owned_persist::ReconstructedOwned>,
    pub budget: ProofBudget,
    prepared_target: Option<Digest>,
    proposed_graph: Option<DecisionGraph>,
    preparation_cancelled: Option<Arc<AtomicBool>>,
}
impl OwnedExecutionContext {
    pub fn new(snapshot: &ProjectSnapshot) -> Result<Self> {
        let mut meter = ProofMeter::new(ProofBudget::default(), Arc::new(AtomicBool::new(false)))?;
        Ok(Self {
            snapshot: snapshot.clone(),
            registry: Arc::new(owned_persist::reconstruct(snapshot, &mut meter)?),
            budget: ProofBudget::default(),
            prepared_target: None,
            proposed_graph: None,
            preparation_cancelled: None,
        })
    }
    pub(super) fn for_lifecycle(snapshot: &ProjectSnapshot, meter: &mut ProofMeter) -> Result<Self> {
        Ok(Self {
            snapshot: snapshot.clone(),
            registry: meter.predecessor(snapshot)?,
            budget: ProofBudget::default(),
            prepared_target: None, proposed_graph: None, preparation_cancelled: None,
        })
    }
    pub(crate) fn from_validated_registry(
        validated: &super::ValidatedOwnedSnapshot,
    ) -> Result<Self> {
        let snapshot = validated.snapshot();
        let registry = validated.registry();
        Ok(Self {
            snapshot: snapshot.clone(),
            registry: registry.registry(),
            budget: ProofBudget::default(),
            prepared_target: None,
            proposed_graph: None,
            preparation_cancelled: None,
        })
    }
    pub(super) fn for_prepared(
        snapshot: &ProjectSnapshot,
        prepared: &PreparedOwnedScopedChangeV2,
        graph: Option<&DecisionGraph>,
    ) -> Result<Self> {
        snapshot.validate()?;
        prepared.check_basis(snapshot)?;
        let mut registry_allocations = crate::product_alloc::AllocationContext::new();
        let mut recipe_allocations = crate::product_alloc::AllocationContext::new();
        let mut initialization_allocations = crate::product_alloc::AllocationContext::new();
        let mut epoch_allocations = crate::product_alloc::AllocationContext::new();
        let mut manifest_allocations = crate::product_alloc::AllocationContext::new();
        let mut registry = match &snapshot.scope {
            ScopeEnvelope::ScalarV1(s) if *s == ScopeState::default() => {
                owned_persist::ReconstructedOwned {
                    snapshot: canonical_digest(IdentityDomain::Data, snapshot)?,
                    proofs: owned_persist::ArenaProofMap::new(),
                    recipes: owned_persist::ArenaRecipeMap::new(),
                    epochs: vec![],
                    manifests: owned_persist::ArenaManifestMap::new(),
                    initializations: owned_persist::ArenaInitializationMap::new(),
                }
            }
            ScopeEnvelope::OwnedV2(_) => {
                let mut meter = ProofMeter::new(prepared.budget, prepared.cancelled.clone())?;
                std::mem::swap(&mut meter.registry_allocations, &mut registry_allocations);
                std::mem::swap(&mut meter.recipe_allocations, &mut recipe_allocations);
                std::mem::swap(&mut meter.initialization_allocations, &mut initialization_allocations);
                std::mem::swap(&mut meter.epoch_allocations, &mut epoch_allocations);
                std::mem::swap(&mut meter.manifest_allocations, &mut manifest_allocations);
                let result = owned_persist::reconstruct(snapshot, &mut meter);
                std::mem::swap(&mut meter.manifest_allocations, &mut manifest_allocations);
                std::mem::swap(&mut meter.epoch_allocations, &mut epoch_allocations);
                std::mem::swap(&mut meter.initialization_allocations, &mut initialization_allocations);
                std::mem::swap(&mut meter.recipe_allocations, &mut recipe_allocations);
                std::mem::swap(&mut meter.registry_allocations, &mut registry_allocations);
                result?
            }
            _ => return Err(err("owned preparation cannot enter scalar history")),
        };
        let id = revision(prepared.target())?;
        registry
            .proofs
            .try_insert(id.try_copy_with(&mut registry_allocations)?, prepared.execution.clone(), &mut registry_allocations)?;
        registry.recipes.try_insert_copy_key(
            &id, &mut recipe_allocations, Digest::try_copy_with,
            || OwnedExecutionRecipe::Initial(prepared.execution.clone()),
        )?;
        registry
            .manifests
            .try_insert_wire(&id, &prepared.manifest, &mut manifest_allocations)?;
        registry
            .initializations
            .try_insert_wire(&id,&prepared.initialization,&mut initialization_allocations)?;
        if let Some(next) = graph {
            next.validate()?;
            if snapshot
                .decisions
                .decisions
                .iter()
                .filter(|d| d.status == DecisionStatus::Active)
                .any(|d| !next.decisions.contains(d))
            {
                return Err(err("owned choice changed an independent active intention"));
            }
        }
        Ok(Self {
            snapshot: snapshot.clone(),
            registry: Arc::new(registry),
            budget: prepared.budget,
            prepared_target: Some(id),
            proposed_graph: graph.cloned(),
            preparation_cancelled: Some(prepared.cancelled.clone()),
        })
    }
    pub(super) fn for_transition(
        snapshot: &ProjectSnapshot,
        prepared: &PreparedOwnedTransitionV2,
        graph: Option<&DecisionGraph>,
    ) -> Result<Self> {
        prepared.check_basis(snapshot)?;
        let mut meter = ProofMeter::new(prepared.budget, prepared.cancelled.clone())?;
        let mut registry = owned_persist::reconstruct(snapshot, &mut meter)?;
        let execution = &prepared.execution;
        if execution.current() != snapshot {
            return Err(err("transition context changed its exact current basis"));
        }
        if let Some(next) = graph {
            owned_epoch::validate_transition_graph(snapshot, &execution.manifest, next, None)?;
        } else if execution.manifest.transition == ScopeTransition::Withdrawal {
            return Err(err("withdrawal replay requires its exact proposed graph"));
        }
        let id = revision(&execution.target)?;
        if registry
            .recipes
            .try_insert_copy_key(
                &id,&mut meter.recipe_allocations,Digest::try_copy_with,
                || OwnedExecutionRecipe::Transition(execution.clone()),
            )?
            .is_some()
        {
            return Err(err("prepared transition aliases a retained producer"));
        }
        registry
            .manifests
            .try_insert_wire(&id, &execution.manifest, &mut meter.manifest_allocations)?;
        registry
            .initializations
            .try_insert_wire(&id,&execution.initialization,&mut meter.initialization_allocations)?;
        Ok(Self {
            snapshot: snapshot.clone(),
            registry: Arc::new(registry),
            budget: prepared.budget,
            prepared_target: Some(id),
            proposed_graph: graph.cloned(),
            preparation_cancelled: Some(prepared.cancelled.clone()),
        })
    }
    fn meter(&self, cancelled: Arc<AtomicBool>) -> Result<ProofMeter> {
        let mut meter = ProofMeter::new(self.budget, cancelled)?;
        if let Some(token) = &self.preparation_cancelled {
            meter.watch_cancellation(token);
        }
        meter.charge(1)?;
        Ok(meter)
    }
    fn permits_graph(&self, graph: &DecisionGraph) -> bool {
        graph == &self.snapshot.decisions || self.proposed_graph.as_ref() == Some(graph)
    }
    pub(super) fn permits_target(&self, target: &CapturedProgram) -> Result<bool> {
        Ok(target == self.snapshot.program()?
            || self.prepared_target.as_ref() == Some(&revision(target)?)
                && self.prepared(target)?.is_some())
    }
    fn prepared(&self, target: &CapturedProgram) -> Result<Option<&OwnedExecutionRecipe>> {
        Ok(self.prepared_entry(target)?.map(|(_, recipe)| recipe))
    }
    fn prepared_entry(
        &self, target: &CapturedProgram,
    ) -> Result<Option<(&Digest, &OwnedExecutionRecipe)>> {
        target.validate()?;
        if target.binding.project_id != self.snapshot.data.project_id {
            return Err(err("foreign replay source"));
        }
        if let Some((key, recipe)) = self.registry.recipes.get_key_value(&revision(target)?) {
            if recipe.target() != target {
                return Err(err("owned source/provenance differs"));
            }
            Ok(Some((key, recipe)))
        } else {
            compiler::reject_reserved(&target.program)?;
            Ok(None)
        }
    }
    pub(super) fn applicability(
        &self,
        source: &CapturedProgram,
        target: &CapturedProgram,
        scope: &DecisionScope,
        require_owned: bool,
    ) -> Result<ScopeApplicability> {
        let Some(recipe) = self.prepared(source)? else {
            return Ok(if require_owned {
                ScopeApplicability::UnverifiedOwned
            } else {
                ScopeApplicability::Ordinary
            });
        };
        let same_lineage = self
            .prepared(target)?
            .is_some_and(|next| next.initial().metadata == recipe.initial().metadata);
        if !self.permits_target(target)? || !same_lineage || scope != &recipe.scope() {
            return Ok(ScopeApplicability::UnverifiedOwned);
        }
        Ok(ScopeApplicability::OwnedRoot(
            recipe.metadata().root.clone(),
        ))
    }
    pub(super) fn owns_decision(&self, decision: &ScopedDecision) -> bool {
        self.snapshot.decisions.decisions.contains(decision)
            && self.snapshot.owned_scope().is_ok_and(|scope| {
                scope
                    .rehearsals
                    .values()
                    .any(|receipt| receipt.witnesses.get(&decision.id) == Some(&decision.witness))
                    || scope
                        .adoptions
                        .iter()
                        .any(|receipt| receipt.decisions.contains(&decision.id))
            })
    }
    pub(super) fn boundary_coverage(
        &self,
        target: &CapturedProgram,
        scope: &DecisionScope,
        contexts: &[ScopeContext],
        cancelled: Arc<AtomicBool>,
    ) -> Result<OwnedBoundaryCoverage> {
        if !self.permits_target(target)? {
            return Ok(OwnedBoundaryCoverage::default());
        }
        let Some(recipe) = self.prepared(target)? else {
            return Ok(OwnedBoundaryCoverage::default());
        };
        let mut meter = self.meter(cancelled)?;
        match recipe {
            OwnedExecutionRecipe::Initial(p) => {
                owned_coverage::derive(p, scope, contexts, &mut meter)
            }
            // A later compiler is not an original pure-create proof. Unsupported
            // boundary coverage stays Unknown rather than borrowing old syntax.
            OwnedExecutionRecipe::Transition(_) => Ok(OwnedBoundaryCoverage::default()),
        }
    }
    pub fn contains(&self, source: &CapturedProgram) -> bool {
        self.prepared(source).is_ok_and(|p| p.is_some())
    }
    fn verify_seed_with_meter(
        &self,
        target: &CapturedProgram,
        data: &DataSnapshot,
        day: i32,
        meter: &mut ProofMeter,
    ) -> Result<()> {
        let Some(recipe) = self.prepared(target)? else {
            data.validate()?;
            return Ok(());
        };
        let isolated = data == recipe.seed() && day == recipe.basis().clock_day;
        let current = target == self.snapshot.program()?
            && data == &self.snapshot.data
            && day == self.snapshot.clock_day;
        if !isolated && !current {
            return Err(err(
                "protected seed lacks its exact initializer or current transition frame",
            ));
        }
        if current {
            self.registry.validate_endpoint(
                &self.snapshot,
                data,
                day,
                self.snapshot.revision,
                meter,
            )
        } else if matches!(recipe, OwnedExecutionRecipe::Transition(_)) {
            self.registry.validate_historical_frame(
                &self.snapshot,
                recipe.basis().program()?,
                data,
                day,
                meter,
            )
        } else {
            validate_history(recipe, data, day, meter)
        }
    }
    pub fn verify_seed(
        &self,
        target: &CapturedProgram,
        data: &DataSnapshot,
        day: i32,
    ) -> Result<()> {
        let mut meter = self.meter(Arc::new(AtomicBool::new(false)))?;
        self.verify_seed_with_meter(target, data, day, &mut meter)
    }
    pub fn verify_state(
        &self,
        target: &CapturedProgram,
        data: &DataSnapshot,
        day: i32,
    ) -> Result<()> {
        let Some(recipe) = self.prepared(target)? else {
            data.validate()?;
            return Ok(());
        };
        let mut meter = self.meter(Arc::new(AtomicBool::new(false)))?;
        if target == self.snapshot.program()? && data.events.starts_with(&self.snapshot.data.events)
        {
            self.registry.validate_endpoint(
                &self.snapshot,
                &self.snapshot.data,
                self.snapshot.clock_day,
                self.snapshot.revision,
                &mut meter,
            )?;
            validate_recipe_history_from(
                recipe,
                &self.snapshot.data,
                self.snapshot.clock_day,
                data,
                day,
                &mut meter,
            )
        } else {
            if let OwnedExecutionRecipe::Transition(p) = recipe {
                self.registry.validate_historical_frame(
                    &self.snapshot,
                    p.current().program()?,
                    p.seed(),
                    p.current().clock_day,
                    &mut meter,
                )?;
            }
            validate_history(recipe, data, day, &mut meter)
        }
    }
    pub fn project_seed(
        &self,
        source: &CapturedProgram,
        original: &DataSnapshot,
        target: &CapturedProgram,
        mapped: &DataSnapshot,
        day: i32,
    ) -> Result<DataSnapshot> {
        self.verify_seed(source, original, day)?;
        let Some(recipe) = self.prepared(target)? else {
            if merged_data(target, original)? != *mapped {
                return Err(err("ordinary mapped seed differs"));
            }
            return Ok(original.clone());
        };
        match recipe {
            OwnedExecutionRecipe::Initial(p) => {
                if p.proof.snapshot.program()? != source
                    || p.proof.snapshot.data != *original
                    || p.proof.snapshot.clock_day != day
                    || original != mapped
                {
                    return Err(err(
                        "initial owned correspondence changed its original frame",
                    ));
                }
                Ok(p.initialized.clone())
            }
            OwnedExecutionRecipe::Transition(p) => {
                if p.current().program()? != source
                    || p.seed() != original
                    || original != mapped
                    || day != p.current().clock_day
                {
                    return Err(err(
                        "transition handoff changed its exact current identity frame",
                    ));
                }
                Ok(original.clone())
            }
        }
    }
    pub fn project_scenario(
        &self,
        source: &CapturedProgram,
        original: &ScenarioSpec,
        target: &CapturedProgram,
        mapped: &ScenarioSpec,
    ) -> Result<ScenarioSpec> {
        original.validate(&source.program)?;
        if source == target {
            if original != mapped {
                return Err(err("identity owned replay changed its original frame"));
            }
            self.verify_seed(source, &original.seed, original.clock_day)?;
            self.operation_ids(target, original)?;
            return Ok(original.clone());
        }
        let mut expected = original.clone();
        expected.seed = mapped.seed.clone();
        if expected != *mapped {
            return Err(err(
                "owned correspondence changed session/random/input/label frame",
            ));
        }
        if let Some(recipe) = self.prepared(target)? {
            if original.session != recipe.basis().session || original.random_seed != 0 {
                return Err(err(
                    "new owned experience changed its exact session/random frame",
                ));
            }
        }
        expected.seed = self.project_seed(
            source,
            &original.seed,
            target,
            &mapped.seed,
            original.clock_day,
        )?;
        expected.validate(&target.program)?;
        Ok(expected)
    }
    pub fn operation_ids(
        &self,
        target: &CapturedProgram,
        scenario: &ScenarioSpec,
    ) -> Result<Vec<Id>> {
        let Some(recipe) = self.prepared(target)? else {
            return Ok(scenario.replay_operation_ids()?);
        };
        let mut original = scenario.clone();
        if scenario.seed == *recipe.seed()
            && scenario.session == recipe.basis().session
            && scenario.clock_day == recipe.basis().clock_day
            && scenario.random_seed == 0
        {
            if let OwnedExecutionRecipe::Initial(p) = recipe {
                original.seed = p.proof.snapshot.data.clone();
            }
        } else if target != self.snapshot.program()?
            || scenario.seed != self.snapshot.data
            || scenario.session != self.snapshot.session
            || scenario.clock_day != self.snapshot.clock_day
            || scenario.random_seed != 0
        {
            return Err(err("owned replay session/day/random frame changed"));
        }
        let target_identity = revision(target)?;
        for receipt in self
            .snapshot
            .owned_scope()
            .ok()
            .into_iter()
            .flat_map(|s| s.correspondences.values())
            .filter(|r| r.proof.target == target_identity)
        {
            if let Some(pair) = &receipt.proof.scenario {
                if pair.projected.id == scenario.id && pair.projected != *scenario {
                    return Err(err("retained original/projected scenario binding changed"));
                }
            }
        }
        Ok(original.replay_operation_ids()?)
    }
    pub fn presentation(&self) -> Result<crate::product_protocol::PreservedHistory> {
        use crate::product_protocol::{HistoryOrigin, PreservedHistory, PreservedResult};
        let mut result = PreservedHistory {
            results: vec![],
            events: self.snapshot.data.events.clone(),
        };
        let Some(current) = self.registry.recipes.get(&self.snapshot.active_revision) else {
            return Ok(result);
        };
        // An inherited seal in a later seed does not change its provenance.
        let first = self.registry.epochs.iter()
            .filter_map(|epoch| self.registry.recipes.get(&epoch.output))
            .find(|recipe| recipe.metadata().sealed == current.metadata().sealed
                && recipe.metadata().origin == current.metadata().origin)
            .ok_or_else(|| err("original capture recipe missing"))?;
        let original = first.initial();
        for row in self
            .snapshot
            .data
            .records
            .iter()
            .filter(|r| r.entity == current.metadata().root)
        {
            if !flag(row, &current.metadata().sealed)? {
                continue;
            }
            let initial = original.initialized.records.iter().any(|r| {
                r.entity == row.entity
                    && r.id == row.id
                    && flag(r, &original.metadata.sealed).unwrap_or(false)
            });
            let events: Vec<_> = self
                .snapshot
                .data
                .events
                .iter()
                .filter(|e| {
                    e.changes.iter().any(|c| {
                        c.entity == row.entity
                            && c.record == row.id
                            && c.before
                                .as_ref()
                                .and_then(|v| v.get(&current.metadata().sealed))
                                == Some(&DataValue::Boolean { value: false })
                            && c.after.get(&current.metadata().sealed)
                                == Some(&DataValue::Boolean { value: true })
                    })
                })
                .collect();
            if !initial && events.len() != 1 {
                return Err(err("completion has no unique genuine event"));
            }
            let event = if initial {
                None
            } else {
                events.first().copied()
            };
            let producer = if let Some(event) = event {
                let producers: Vec<_> = self
                    .registry
                    .epochs
                    .iter()
                    .filter_map(|epoch| self.registry.recipes.get(&epoch.output))
                    .filter(|recipe| {
                        recipe.target().artifact.program_digest == event.program
                            && row.values.get(&recipe.metadata().origin)
                                == Some(&DataValue::Text {
                                    value: recipe.metadata().identity.as_str().into(),
                                })
                    })
                    .collect();
                if producers.len() != 1 {
                    return Err(err("historical capture producer is missing or ambiguous"));
                }
                producers[0]
            } else {
                first
            };
            let day = match row.values.get(&producer.metadata().day) {
                Some(DataValue::Date { days }) => *days,
                _ => return Err(err("sealed capture day missing")),
            };
            for (index, projection) in producer.projections().iter().enumerate() {
                if !producer.projection_present(projection) {
                    continue;
                }
                let key = producer
                    .metadata()
                    .saved
                    .get(index)
                    .ok_or_else(|| err("original capture slot missing"))?;
                let value = row
                    .values
                    .get(key)
                    .ok_or_else(|| err("saved value missing"))?;
                validate_value(value, &projection.host_value_type, 0)?;
                result.results.push(PreservedResult {
                    record: history::row_ref(row),
                    label: projection.location.clone(),
                    value: value.clone(),
                    day,
                    origin: if initial {
                        HistoryOrigin::CapturedAtAdoption
                    } else {
                        HistoryOrigin::ObservedAtCompletion
                    },
                    program: event.map(|e| e.program.clone()).unwrap_or(
                        original
                            .proof
                            .snapshot
                            .program()?
                            .artifact
                            .program_digest
                            .clone(),
                    ),
                    event: event.map(|e| e.id.clone()),
                });
            }
        }
        Ok(result)
    }
    pub fn begin_replay(
        &self,
        target: &CapturedProgram,
        scenario: &ScenarioSpec,
        graph: &DecisionGraph,
        cancelled: Arc<AtomicBool>,
    ) -> Result<Box<dyn crate::product_runtime::ReplayAdmission>> {
        Ok(self.begin_replay_metered(target, scenario, graph, self.meter(cancelled)?)?)
    }
    fn begin_replay_metered(
        &self, target: &CapturedProgram, scenario: &ScenarioSpec, graph: &DecisionGraph,
        mut meter: ProofMeter,
    ) -> Result<Box<OwnedRunAdmission>> {
        let operations = self.prepare_replay(target, scenario, graph, &mut meter)?;
        Ok(self.mint_prepared_replay(target, scenario, graph, operations, false, meter))
    }

    fn prepare_replay(
        &self, target: &CapturedProgram, scenario: &ScenarioSpec, graph: &DecisionGraph,
        meter: &mut ProofMeter,
    ) -> Result<Vec<Id>> {
        let historical = self.registry.recipes.values().any(|recipe| {
            let basis = recipe.basis();
            graph == &basis.decisions
                && scenario.session == basis.session
                && scenario.clock_day == basis.clock_day
                && scenario.random_seed == 0
                && ((target == recipe.target() && scenario.seed == *recipe.seed())
                    || (basis.program().is_ok_and(|p| p == target) && scenario.seed == basis.data))
        });
        if !self.permits_graph(graph) && !historical {
            return Err(err("replay graph differs from authenticated context"));
        }
        meter.charge(0)?;
        meter.charge(canonical_bytes(&(scenario, graph))?.len() as u64)?;
        self.verify_seed_with_meter(target, &scenario.seed, scenario.clock_day, meter)?;
        let operations = self.operation_ids(target, scenario)?;
        if operations.len() != scenario.inputs.len() {
            return Err(err("incomplete replay operation IDs"));
        }
        Ok(operations)
    }

    /// The live caller keeps its meter if preflight rejects.
    pub(super) fn begin_lifecycle_replay(
        &self, target: &CapturedProgram, scenario: &ScenarioSpec, graph: &DecisionGraph,
        meter: &mut ProofMeter,
    ) -> Result<Box<OwnedRunAdmission>> {
        meter.charge(1)?;
        let operations = self.prepare_replay(target, scenario, graph, meter)?;
        Ok(self.mint_prepared_replay(target, scenario, graph, operations, false,
            meter.take_for_replay_after_charge()))
    }

    /// Mint a one-run admission only for the exact append-only source candidate
    /// used by ordinary lifecycle acceptance. Its inherited code and reserved
    /// schema are validated against the checked active recipe first.
    pub(super) fn begin_append_only_candidate_replay(
        &self, target: &CapturedProgram, scenario: &ScenarioSpec, graph: &DecisionGraph,
        request: &OwnedPreviewRequest, meter: &mut ProofMeter,
    ) -> Result<Box<OwnedRunAdmission>> {
        meter.charge(1)?;
        let operations = self.prepare_append_only_candidate_replay(target, scenario, graph, request, meter)?;
        Ok(self.mint_prepared_replay(target, scenario, graph, operations, true,
            meter.take_for_replay_after_charge()))
    }

    fn prepare_append_only_candidate_replay(
        &self, target: &CapturedProgram, scenario: &ScenarioSpec, graph: &DecisionGraph,
        request: &OwnedPreviewRequest, meter: &mut ProofMeter,
    ) -> Result<Vec<Id>> {
        if graph != &self.snapshot.decisions
            || scenario.seed != self.snapshot.data
            || scenario.session != self.snapshot.session
            || scenario.clock_day != self.snapshot.clock_day
            || scenario.random_seed != 0
        {
            return Err(err("append-only candidate replay frame differs from current owned basis"));
        }
        meter.charge(0)?;
        let active = self.snapshot.program()?;
        compiler::validate_owned_append_only_candidate(
            active,
            target,
            &request.inventory.sources,
            meter,
        )?;
        if request.inventory.snapshot != canonical_digest(IdentityDomain::Data, &self.snapshot)?
            || request.inventory.sources.before != canonical_digest(IdentityDomain::Source, active)?
            || request.inventory.sources.after != canonical_digest(IdentityDomain::Source, target)?
        {
            return Err(err("append-only candidate replay request/source binding differs"));
        }
        meter.charge(canonical_bytes(&(scenario, graph))?.len() as u64)?;
        let operations = scenario.replay_operation_ids()?;
        Ok(operations)
    }

    fn mint_prepared_replay(
        &self, target: &CapturedProgram, scenario: &ScenarioSpec, graph: &DecisionGraph,
        operations: Vec<Id>, allow_unregistered_candidate: bool, meter: ProofMeter,
    ) -> Box<OwnedRunAdmission> {
        Box::new(OwnedRunAdmission {
            context: self.clone(),
            target: target.clone(),
            scenario: scenario.clone(),
            graph: graph.clone(),
            initial_frame: (scenario.seed.clone(), scenario.clock_day),
            operations,
            allow_unregistered_candidate,
            checked_retained_target: None,
            meter: std::sync::Mutex::new(meter),
        })
    }
    pub(super) fn project_retained_scene(
        &self,
        token: &super::replay::RetainedScene<'_>,
        target: &CapturedProgram,
        graph: &DecisionGraph,
        cancelled: Arc<AtomicBool>,
    ) -> Result<(
        ScenarioSpec,
        Box<dyn crate::product_runtime::ReplayAdmission>,
    )> {
        let (actual, admission) = self.retained_run(token, target, graph, cancelled)?;
        Ok((actual, Box::new(admission)))
    }
    fn retained_run(
        &self,
        token: &super::replay::RetainedScene<'_>,
        target: &CapturedProgram,
        graph: &DecisionGraph,
        cancelled: Arc<AtomicBool>,
    ) -> Result<(ScenarioSpec, OwnedRunAdmission)> {
        let mut meter = self.meter(cancelled)?;
        if token.snapshot() != &canonical_digest(IdentityDomain::Data, &self.snapshot)?
            || !self.permits_graph(graph)
            || !self.permits_target(target)?
            || !self.snapshot.decisions.decisions.contains(token.decision())
            || !graph.decisions.contains(token.decision())
        {
            return Err(err(
                "retained scene snapshot, graph, decision or target changed",
            ));
        }
        let (target_key, recipe) = self
            .prepared_entry(target)?
            .ok_or_else(|| err("retained target recipe missing"))?;
        let original = token.scenario();
        original.validate(&token.program().program)?;
        meter.charge(canonical_bytes(&(original, graph))?.len() as u64)?;
        let (seed, operations) = if let Some(source_recipe) = self.prepared(token.program())? {
            if source_recipe.initial().metadata != recipe.initial().metadata {
                return Err(err(
                    "retained owned scene belongs to another original lineage",
                ));
            }
            self.registry.validate_historical_frame(
                &self.snapshot,
                token.program(),
                &original.seed,
                original.clock_day,
                &mut meter,
            )?;
            // Already-owned frames retain every protected cell and old producer.
            // Initial P4 scenarios derived operation IDs before initialization;
            // later transition scenarios use their exact protected identity seed.
            let mut operation_frame = original.clone();
            if let OwnedExecutionRecipe::Initial(initial) = source_recipe {
                if original.seed == initial.initialized
                    && original.session == initial.proof.snapshot.session
                    && original.clock_day == initial.proof.snapshot.clock_day
                    && original.random_seed == 0
                {
                    operation_frame.seed = initial.proof.snapshot.data.clone();
                }
            }
            (
                original.seed.clone(),
                operation_frame.replay_operation_ids()?,
            )
        } else {
            let initial = recipe.initial();
            if initial.proof.snapshot.program()? != token.program()
                || !initial
                    .proof
                    .snapshot
                    .decisions
                    .decisions
                    .contains(token.decision())
            {
                return Err(err(
                    "retained ordinary scene lacks exact original source/decision receipt",
                ));
            }
            meter.charge(
                (token.program().source_bytes.len() + initial.proof.candidate.source_bytes.len())
                    as u64,
            )?;
            let inventory = common_fact_inventory::derive(
                &initial.proof.snapshot,
                &initial.proof.candidate,
                &initial.proof.request.inventory,
            )?;
            let (certificates, projections, comparison) = common_fact_rules::verify_frame(
                &initial.proof.snapshot,
                &initial.proof.candidate,
                &initial.proof.request,
                &inventory,
                &original.seed,
                &mut meter,
            )?;
            if certificates != initial.proof.report.certificates
                || projections != initial.proof.report.projections
                || comparison != initial.proof.report.outcome_comparison
            {
                return Err(err(
                    "historical frame does not reproduce its original source proof",
                ));
            }
            let captures = common_fact_admission::capture_frame(
                token.program(),
                &original.seed,
                original.clock_day,
                &initial.proof.request,
                &projections,
                &mut meter,
            )?;
            // Only the original initializer may project an ordinary historical
            // clone. The actual target is never used as an initialization recipe.
            let seed = owned_preview::initialize_frame(
                &initial.proof,
                &initial.target,
                &initial.metadata,
                &original.seed,
                original.clock_day,
                &captures,
                &mut meter,
            )?;
            (seed, original.replay_operation_ids()?)
        };
        let mut actual = original.clone();
        actual.seed = seed.clone();
        actual.validate(&target.program)?;
        if operations.len() != actual.inputs.len() {
            return Err(err("historical operation vector changed"));
        }
        let admission = OwnedRunAdmission {
            context: self.clone(),
            target: target.clone(),
            scenario: actual.clone(),
            graph: graph.clone(),
            initial_frame: (seed, original.clock_day),
            operations,
            allow_unregistered_candidate: false,
            checked_retained_target: Some(CheckedRetainedTarget {
                key: target_key.clone(),
                registry: Arc::clone(&self.registry),
            }),
            meter: std::sync::Mutex::new(meter),
        };
        Ok((actual, admission))
    }
}
// Only the retained-scene mint owns this call-local proof. It binds the
// exact immutable registry and its already validated authoritative entry.
// Never transfer it across replay admissions or rebuilds.
struct CheckedRetainedTarget {
    key: Digest,
    registry: Arc<owned_persist::ReconstructedOwned>,
}
impl CheckedRetainedTarget {
    fn recipe<'a>(
        &self, context: &'a OwnedExecutionContext, target: &CapturedProgram,
    ) -> Result<&'a OwnedExecutionRecipe> {
        if !Arc::ptr_eq(&self.registry, &context.registry) {
            return Err(err("retained replay registry changed"));
        }
        let recipe = context.registry.recipes.get(&self.key)
            .ok_or_else(|| err("retained target recipe missing"))?;
        if recipe.target() != target {
            return Err(err("owned source/provenance differs"));
        }
        Ok(recipe)
    }
}

#[cfg(test)]
thread_local! {
    static CHECKED_RETAINED_REPLAY_COUNTS: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}
#[cfg(test)]
pub(crate) fn checked_retained_replay_counts() -> (usize, usize) {
    CHECKED_RETAINED_REPLAY_COUNTS.with(std::cell::Cell::get)
}

/// This run owns the same live meter used for historical authentication. The
/// isolated suffix uses original replay operation IDs, never durable receipts.
pub(super) struct OwnedRunAdmission {
    context: OwnedExecutionContext,
    target: CapturedProgram,
    scenario: ScenarioSpec,
    graph: DecisionGraph,
    initial_frame: (DataSnapshot, i32),
    operations: Vec<Id>,
    allow_unregistered_candidate: bool,
    checked_retained_target: Option<CheckedRetainedTarget>,
    pub(super) meter: std::sync::Mutex<ProofMeter>,
}
impl crate::product_runtime::ReplayAdmission for OwnedRunAdmission {
    fn begin_replay(
        &self,
        target: &CapturedProgram,
        scenario: &ScenarioSpec,
        graph: &DecisionGraph,
        _cancelled: Arc<AtomicBool>,
    ) -> std::result::Result<Option<Box<dyn crate::product_runtime::ReplayAdmission>>, AdapterError>
    {
        if target != &self.target || scenario != &self.scenario || graph != &self.graph {
            return Err(AdapterError::Unsupported(
                "Owned replay retained frame changed".into(),
            ));
        }
        self.meter
            .lock()
            .map_err(|_| AdapterError::Unsupported("Owned replay lock failed".into()))?
            .charge(1)
            .map_err(|e| AdapterError::Unsupported(e.to_string()))?;
        Ok(None)
    }
    fn replay_operation_ids(
        &self,
        target: &CapturedProgram,
        scenario: &ScenarioSpec,
    ) -> std::result::Result<Vec<Id>, AdapterError> {
        if target != &self.target || scenario != &self.scenario {
            return Err(AdapterError::Unsupported(
                "Owned replay input frame changed".into(),
            ));
        }
        Ok(self.operations.clone())
    }
    fn validate_seed(
        &self,
        target: &CapturedProgram,
        data: &DataSnapshot,
        day: i32,
    ) -> std::result::Result<(), AdapterError> {
        if target != &self.target || data != &self.scenario.seed || day != self.scenario.clock_day {
            return Err(AdapterError::Unsupported(
                "Owned replay seed frame changed".into(),
            ));
        }
        self.validate_state(target, data, day)?;
        #[cfg(test)]
        if self.checked_retained_target.is_some() {
            CHECKED_RETAINED_REPLAY_COUNTS.with(|cell| {
                let (seed, all) = cell.get();
                cell.set((seed + 1, all));
            });
        }
        Ok(())
    }
    fn validate_state(
        &self,
        target: &CapturedProgram,
        data: &DataSnapshot,
        day: i32,
    ) -> std::result::Result<(), AdapterError> {
        let checked = (|| {
            if target != &self.target {
                return Err(err("owned replay source changed"));
            }
            let mut meter = self
                .meter
                .lock()
                .map_err(|_| err("owned replay lock failed"))?;
            meter.charge(1)?;
            if self.allow_unregistered_candidate {
                data.validate()?;
            } else if let Some(recipe) = match &self.checked_retained_target {
                Some(checked) => Some(checked.recipe(&self.context, target)?),
                None => self.context.prepared(target)?,
            } {
                validate_recipe_history_from(
                    recipe,
                    &self.initial_frame.0,
                    self.initial_frame.1,
                    data,
                    day,
                    &mut meter,
                )?;
                #[cfg(test)]
                if self.checked_retained_target.is_some() {
                    CHECKED_RETAINED_REPLAY_COUNTS.with(|cell| {
                        let (seed, all) = cell.get();
                        cell.set((seed, all + 1));
                    });
                }
            } else {
                data.validate()?;
            }
            Ok(())
        })();
        checked.map_err(|e: StoreError| AdapterError::Unsupported(e.to_string()))
    }
}

#[cfg(test)]
pub(crate) fn assert_checked_retained_target_parity_for_test(
    snapshot: &ProjectSnapshot, token: &super::replay::RetainedScene<'_>,
) -> Result<()> {
    use crate::product_runtime::ReplayAdmission;
    use std::sync::atomic::Ordering;

    let context = OwnedExecutionContext::new(snapshot)?;
    let target = snapshot.program()?;
    let graph = &snapshot.decisions;
    let left_cancelled = Arc::new(AtomicBool::new(false));
    let right_cancelled = Arc::new(AtomicBool::new(false));
    let (actual, checked) = context.retained_run(token, target, graph, left_cancelled.clone())?;
    let (ordinary, mut original) =
        context.retained_run(token, target, graph, right_cancelled.clone())?;
    assert_eq!(actual, ordinary);
    let proof = original.checked_retained_target.take().expect("real retained proof");
    let other_context = OwnedExecutionContext::new(snapshot)?;
    assert!(proof.recipe(&other_context, target).is_err(),
        "equivalent content reconstructed into a new registry is not the same authority");
    let assert_results = |a: std::result::Result<(), AdapterError>,
                          b: std::result::Result<(), AdapterError>, accepted| {
        assert_eq!(a.is_ok(), accepted);
        assert_eq!(format!("{a:?}"), format!("{b:?}"));
        assert_eq!(checked.meter.lock().unwrap().remaining_for_admission(),
                   original.meter.lock().unwrap().remaining_for_admission());
    };
    assert_results(
        checked.validate_seed(target, &actual.seed, actual.clock_day),
        original.validate_seed(target, &actual.seed, actual.clock_day), true,
    );
    let mut changed_source = target.clone();
    changed_source.source_bytes.push(b' ');
    assert_eq!(changed_source.artifact, target.artifact);
    assert_results(
        checked.validate_state(&changed_source, &actual.seed, actual.clock_day),
        original.validate_state(&changed_source, &actual.seed, actual.clock_day), false,
    );
    assert_results(
        checked.validate_seed(target, &actual.seed, actual.clock_day - 1),
        original.validate_seed(target, &actual.seed, actual.clock_day - 1), false,
    );
    let mut changed_state = actual.seed.clone();
    let owned = changed_state.records.iter_mut().find(|row| row.values.keys().any(|k|
        k.starts_with(crate::product_runtime::PROTECTED_FIELD_PREFIX)))
        .expect("retained owned scene with protected records");
    owned.revision += 1;
    changed_state.validate()?;
    assert_results(
        checked.validate_state(target, &changed_state, actual.clock_day),
        original.validate_state(target, &changed_state, actual.clock_day), false,
    );
    left_cancelled.store(true, Ordering::Relaxed);
    right_cancelled.store(true, Ordering::Relaxed);
    let left = checked.validate_state(target, &changed_state, actual.clock_day);
    let right = original.validate_state(target, &changed_state, actual.clock_day);
    assert!(format!("{left:?}").contains("cancelled or cumulative elapsed budget exhausted"));
    assert_results(left, right, false);
    left_cancelled.store(false, Ordering::Relaxed);
    right_cancelled.store(false, Ordering::Relaxed);
    assert_results(
        checked.validate_state(target, &actual.seed, actual.clock_day),
        original.validate_state(target, &actual.seed, actual.clock_day), true,
    );
    Ok(())
}

#[cfg(test)]
impl PreparedOwnedScopedChangeV2{
    pub(crate) fn assert_prepared_epoch_inventory_for_test(&self,snapshot:&ProjectSnapshot){
        let context=OwnedExecutionContext::for_prepared(snapshot,self,None).unwrap();
        let output=revision(self.target()).unwrap();
        assert!(context.registry.recipes.contains_key(&output));
        assert!(!context.registry.epochs.iter().any(|e|e.output==output));
        let expected=match &snapshot.scope{
            ScopeEnvelope::ScalarV1(_)=>0,
            ScopeEnvelope::OwnedV2(state)=>state.adoptions.len(),
        };
        assert_eq!(context.registry.epochs.len(),expected);
        eprintln!("P5_EPOCH_PREPARED real_prospective=true epochs={expected}");
    }
}
