//! Closed, untrusted owned-v2 disk recipes. Deserializing any of these values
//! never grants preparation, execution, lifecycle acceptance or write authority.
use super::*;
use serde::{Deserialize, Serialize};

pub const OWNED_SCOPE_VERSION: u32 = 2;
pub const OWNED_LOWERING_VERSION: u32 = 2;
pub(crate) const SCOPE_VERIFIER_REVISION: u32 = 4;
pub(crate) const OWNED_TRANSITION_LOWERING_VERSION: u32 = 3;
pub(crate) const SUPPORTED_OWNED_LOWERINGS: [u32;2] = [OWNED_LOWERING_VERSION,OWNED_TRANSITION_LOWERING_VERSION];
pub type OwnedScopeRequestV2 = OwnedPreviewRequest;

pub(super) fn identity<T: Serialize>(tag: &str, value: &T) -> Result<Digest> {
    Ok(canonical_digest(IdentityDomain::Adoption, &(tag, value))?)
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnedBasisFamilyV2 {
    ScalarEmpty,
    OwnedV2,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnedBasisV2 {
    pub container_format: u32,
    pub family: OwnedBasisFamilyV2,
    pub frozen: FrozenBasis,
    /// Exact historical capture order, including ordinary independent sources.
    pub sources: Vec<Digest>,
    pub graph: DecisionGraph,
    pub artifacts: Vec<LocalArtifact>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnedAcceptanceOriginV2 {
    ExplicitHostUi,
    SyntheticOperatorFixture,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnedLifecycleV2 {
    pub version: u32,
    pub witnesses: Vec<LifecycleWitness>,
    pub evidence: Vec<RunEvidence>,
    pub disclosure: Digest,
    pub event: Digest,
    pub origin: OwnedAcceptanceOriginV2,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnedInventoryV2 {
    pub structure: OwnedStructuralReport,
    pub certificates: Vec<CommonFactCertificate>,
    pub projections: Vec<OwnedProjectionRecipe>,
    pub phases: Vec<CommonFactAction>,
    pub captured: BTreeMap<Id, Values>,
    pub outcome_comparison: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnedLayerV2 {
    pub version: u32,
    pub lowering: u32,
    pub operation: Id,
    pub basis: OwnedBasisV2,
    pub candidate: Digest,
    pub request: OwnedScopeRequestV2,
    pub lifecycle: OwnedLifecycleV2,
    pub inventory: OwnedInventoryV2,
}
impl OwnedLayerV2 {
    pub fn identity(&self) -> Result<Digest> {
        identity("owned-scope-layer/2", self)
    }
    // The actual new layer owner uses the existing writer domain for the
    // closed fields. Basis, lifecycle proof and open environment/value
    // families deliberately retain their original ownership.
    pub(super) fn clone_for_owned_writer(&self, cx: &mut crate::product_alloc::AllocationContext) -> Result<Self> {
        Ok(Self {
            version: self.version,
            lowering: self.lowering,
            operation: writer_copy_string(&self.operation, cx)?,
            basis: self.basis.clone(),
            candidate: self.candidate.try_copy_with(cx)?,
            request: writer_copy_preview_request(&self.request, cx)?,
            lifecycle: self.lifecycle.clone(),
            inventory: OwnedInventoryV2 {
                structure: writer_copy_structure(&self.inventory.structure, cx)?,
                certificates: writer_copy_vec(&self.inventory.certificates, cx, |certificate, cx| {
                    Ok(CommonFactCertificate {
                        side: certificate.side,
                        site: writer_copy_string(&certificate.site, cx)?,
                        rule: writer_copy_string(&certificate.rule, cx)?,
                        identity: certificate.identity.try_copy_with(cx)?,
                    })
                })?,
                projections: writer_copy_vec(&self.inventory.projections, cx, writer_copy_projection)?,
                phases: writer_copy_vec(&self.inventory.phases, cx, writer_copy_action)?,
                captured: self.inventory.captured.clone(),
                outcome_comparison: writer_copy_vec(&self.inventory.outcome_comparison, cx,
                    |outcome, cx| writer_copy_string(outcome, cx))?,
            },
        })
    }
    pub fn scope(&self) -> DecisionScope {
        DecisionScope {
            operations: self.request.operations.clone(),
            population: match &self.request.population {
                ScopePopulation::All => Population::All,
                ScopePopulation::FutureWork => Population::CreatedAfter {
                    generation: self.basis.frozen.data.generation,
                },
                ScopePopulation::SelectedUnfinished { records } => Population::Records {
                    records: records.clone(),
                },
            },
            conditions: Values::new(),
            excluded_records: self.request.excluded_records.clone(),
            unknowns: vec![],
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnedImplementationCorrespondenceV2 {
    pub version: u32,
    pub source: Digest,
    pub target: Digest,
    pub sources: OwnedSourceRequest,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnedCompositionV2 {
    pub version: u32,
    pub lowering: u32,
    pub basis: OwnedBasisV2,
    pub transition: ScopeTransition,
    pub business: Digest,
    pub layers: Vec<Digest>,
    pub active: BTreeSet<Digest>,
    pub previous: Option<Digest>,
    pub operation: Id,
    pub runtime: String,
    pub driver: String,
    pub output: Digest,
    pub correspondences: Vec<OwnedImplementationCorrespondenceV2>,
}
// Selected manifest field ranges are test evidence only. Production keeps
// the existing copy expressions and field order.
macro_rules! manifest_field {
    ($cx:ident,$field:expr,|$arg:ident|$work:expr)=>{{
        #[cfg(test)]
        let result=crate::product_alloc::observe_arena_field_for_test($cx,$field,|$arg|$work);
        #[cfg(not(test))]
        let result=$work;
        result
    }}
}
impl OwnedCompositionV2 {
    pub fn identity(&self) -> Result<Digest> {
        identity("owned-scope-composition/2", self)
    }

    // New persisted writer manifests use the caller's existing allocation
    // domain for these closed owners. The basis and active BTreeSet remain
    // legacy copies; this is not a claim of whole-manifest fallibility.
    pub(super) fn clone_for_owned_writer(&self, cx: &mut crate::product_alloc::AllocationContext) -> Result<Self> {
        Ok(Self {
            version: self.version,
            lowering: self.lowering,
            basis: self.basis.clone(),
            transition: self.transition,
            business: manifest_field!(cx,"manifest.business",|cx|self.business.try_copy_with(cx))?,
            layers: manifest_field!(cx,"manifest.layers",|cx|writer_copy_vec(&self.layers, cx, |id, cx| manifest_field!(cx,"manifest.layer-key",|cx|Ok(id.try_copy_with(cx)?))))?,
            active: self.active.clone(),
            previous: manifest_field!(cx,"manifest.previous",|cx|self.previous.as_ref().map(|id| id.try_copy_with(cx)).transpose())?,
            operation: manifest_field!(cx,"manifest.operation",|cx|writer_copy_string(&self.operation, cx))?,
            runtime: manifest_field!(cx,"manifest.runtime",|cx|writer_copy_string(&self.runtime, cx))?,
            driver: manifest_field!(cx,"manifest.driver",|cx|writer_copy_string(&self.driver, cx))?,
            output: manifest_field!(cx,"manifest.output",|cx|self.output.try_copy_with(cx))?,
            correspondences: manifest_field!(cx,"manifest.correspondences",|cx|writer_copy_vec(&self.correspondences, cx, |correspondence, cx| {
                Ok(OwnedImplementationCorrespondenceV2 {
                    version: correspondence.version,
                    source: manifest_field!(cx,"manifest.correspondence.source",|cx|correspondence.source.try_copy_with(cx))?,
                    target: manifest_field!(cx,"manifest.correspondence.target",|cx|correspondence.target.try_copy_with(cx))?,
                    sources: manifest_field!(cx,"manifest.correspondence.sources",|cx|writer_copy_source_request(&correspondence.sources, cx))?,
                })
            }))?,
        })
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnedInitializationV2 {
    pub version: u32,
    pub operation: Id,
    pub layer: Digest,
    pub before_data: Digest,
    pub after_data: Digest,
    pub before_schema: Digest,
    pub after_schema: Digest,
    pub additions: Vec<MetadataAddition>,
    pub auxiliary: Vec<EntityDefinition>,
    pub business_projection: Digest,
    pub original_events: Digest,
    pub original_records: usize,
    pub original_event_count: usize,
    pub capture_day: i32,
    pub capture_program: Digest,
    pub prior_snapshot: Digest,
    pub adoption_revision: u64,
}
impl OwnedInitializationV2 {
    pub fn identity(&self) -> Result<Digest> {
        identity("owned-scope-initialization/2", self)
    }

    // Copy the closed owners directly into the persisted initialization.
    // MetadataAddition.values retains its original map and value ownership.
    pub(super) fn clone_for_owned_writer(&self, cx: &mut crate::product_alloc::AllocationContext) -> Result<Self> {
        Ok(Self {
            version: self.version,
            operation: writer_copy_string(&self.operation, cx)?,
            layer: self.layer.try_copy_with(cx)?,
            before_data: self.before_data.try_copy_with(cx)?,
            after_data: self.after_data.try_copy_with(cx)?,
            before_schema: self.before_schema.try_copy_with(cx)?,
            after_schema: self.after_schema.try_copy_with(cx)?,
            additions: writer_copy_vec(&self.additions, cx, |addition, cx| Ok(MetadataAddition {
                record: writer_copy_record_ref(&addition.record, cx)?,
                values: addition.values.clone(),
            }))?,
            auxiliary: writer_copy_vec(&self.auxiliary, cx, |entity, cx| Ok(EntityDefinition {
                id: writer_copy_string(&entity.id, cx)?,
                label: writer_copy_string(&entity.label, cx)?,
                fields: writer_copy_vec(&entity.fields, cx, |field, cx| Ok(FieldDefinition {
                    id: writer_copy_string(&field.id, cx)?,
                    label: writer_copy_string(&field.label, cx)?,
                    value_type: crate::product_contract::try_clone_type_with(&field.value_type, cx)?,
                }))?,
                unique: writer_copy_vec(&entity.unique, cx, |tuple, cx| {
                    writer_copy_vec(tuple, cx, |id, cx| writer_copy_string(id, cx))
                })?,
                constraints: writer_copy_vec(&entity.constraints, cx, writer_copy_expr)?,
            }))?,
            business_projection: self.business_projection.try_copy_with(cx)?,
            original_events: self.original_events.try_copy_with(cx)?,
            original_records: self.original_records,
            original_event_count: self.original_event_count,
            capture_day: self.capture_day,
            capture_program: self.capture_program.try_copy_with(cx)?,
            prior_snapshot: self.prior_snapshot.try_copy_with(cx)?,
            adoption_revision: self.adoption_revision,
        })
    }
}
// Private runtime owner only. The closed fields deliberately mirror the wire
// declaration; canonical serialization and identity must remain exactly equal.
// Never grant authority by constructing this retained representation.
#[derive(Serialize)]
struct RetainedMetadataAddition {
    record: RecordRef,
    values: crate::product_contract::FallibleValues,
}
#[derive(Serialize)]
pub(super) struct RetainedInitialization {
    version: u32,
    operation: Id,
    pub(super) layer: Digest,
    before_data: Digest,
    pub(super) after_data: Digest,
    before_schema: Digest,
    after_schema: Digest,
    additions: Vec<RetainedMetadataAddition>,
    auxiliary: Vec<EntityDefinition>,
    business_projection: Digest,
    original_events: Digest,
    original_records: usize,
    original_event_count: usize,
    capture_day: i32,
    capture_program: Digest,
    prior_snapshot: Digest,
    adoption_revision: u64,
}
// The observer only records real field growth ranges on an explicitly
// selected live cursor. It never injects, allocates a surrogate or nests
// the old per-request writer observer.
macro_rules! initialization_field {
    ($cx:ident,$field:expr,$work:expr)=>{{
        #[cfg(test)]
        let result=crate::product_alloc::observe_arena_field_for_test($cx,$field,$work);
        #[cfg(not(test))]
        let result=($work)($cx);
        result
    }}
}
fn retained_values<'a>(
    values:impl ExactSizeIterator<Item=(&'a Id,&'a DataValue)>,cx:&mut crate::product_alloc::AllocationContext,
)->Result<crate::product_contract::FallibleValues>{
    let mut output=crate::product_contract::FallibleValues::new();
    // Both source iterators provide exact length and lexical order. Reserve
    // once before copying keys/values, so sorted insertion cannot repeatedly
    // reallocate the growing owner or shift preceding entries.
    initialization_field!(cx,"addition.map-backing",|cx|output.try_reserve(values.len(),cx))?;
    for (id,value) in values{
        let id=initialization_field!(cx,"addition.value-key",|cx|writer_copy_string(id,cx))?;
        #[cfg(test)]
        let label=match value{
            DataValue::Text{..}=>"addition.value-text",
            DataValue::Reference{..}=>"addition.value-reference",
            DataValue::List{..}=>"addition.value-list",
            _=>"addition.value-scalar",
        };
        let value=initialization_field!(cx,label,|cx|crate::product_contract::try_clone_data_value_with(value,cx))?;
        initialization_field!(cx,"addition.map-backing",|cx|output.try_insert(id,value,cx))?;
    }
    Ok(output)
}
fn retained_auxiliary(entity:&EntityDefinition,cx:&mut crate::product_alloc::AllocationContext)->Result<EntityDefinition>{
    Ok(EntityDefinition {
        id: initialization_field!(cx,"auxiliary.id",|cx|writer_copy_string(&entity.id,cx))?,
        label: initialization_field!(cx,"auxiliary.label",|cx|writer_copy_string(&entity.label,cx))?,
        fields: initialization_field!(cx,"auxiliary.fields",|cx|writer_copy_vec(&entity.fields,cx,|field,cx|Ok(FieldDefinition{
            id:initialization_field!(cx,"auxiliary.field.id",|cx|writer_copy_string(&field.id,cx))?,
            label:initialization_field!(cx,"auxiliary.field.label",|cx|writer_copy_string(&field.label,cx))?,
            value_type:initialization_field!(cx,"auxiliary.field.type",|cx|crate::product_contract::try_clone_type_with(&field.value_type,cx))?,
        })))?,
        unique:initialization_field!(cx,"auxiliary.unique",|cx|writer_copy_vec(&entity.unique,cx,|tuple,cx|
            writer_copy_vec(tuple,cx,|id,cx|writer_copy_string(id,cx))))?,
        constraints:initialization_field!(cx,"auxiliary.constraints",|cx|writer_copy_vec(&entity.constraints,cx,writer_copy_expr))?,
    })
}
impl RetainedInitialization {
    #[cfg(test)]
    pub(super) fn layout_for_test()->(usize,usize,usize,usize){
        (std::mem::size_of::<Self>(),std::mem::size_of::<OwnedInitializationV2>(),
         std::mem::size_of::<RetainedMetadataAddition>(),std::mem::size_of::<MetadataAddition>())
    }
    pub(super) fn identity(&self)->Result<Digest>{
        identity("owned-scope-initialization/2",self)
    }
    pub(super) fn from_wire(wire:&OwnedInitializationV2,cx:&mut crate::product_alloc::AllocationContext)->Result<Self>{
        Ok(Self{
            version:wire.version,
            operation:initialization_field!(cx,"operation",|cx|writer_copy_string(&wire.operation,cx))?,
            layer:initialization_field!(cx,"layer",|cx|wire.layer.try_copy_with(cx))?,
            before_data:initialization_field!(cx,"before_data",|cx|wire.before_data.try_copy_with(cx))?,
            after_data:initialization_field!(cx,"after_data",|cx|wire.after_data.try_copy_with(cx))?,
            before_schema:initialization_field!(cx,"before_schema",|cx|wire.before_schema.try_copy_with(cx))?,
            after_schema:initialization_field!(cx,"after_schema",|cx|wire.after_schema.try_copy_with(cx))?,
            additions:initialization_field!(cx,"additions",|cx|writer_copy_vec(&wire.additions,cx,|addition,cx|Ok(RetainedMetadataAddition{
                record:initialization_field!(cx,"addition.record",|cx|writer_copy_record_ref(&addition.record,cx))?,
                values:retained_values(addition.values.iter(),cx)?,
            })))?,
            auxiliary:initialization_field!(cx,"auxiliary",|cx|writer_copy_vec(&wire.auxiliary,cx,retained_auxiliary))?,
            business_projection:initialization_field!(cx,"business_projection",|cx|wire.business_projection.try_copy_with(cx))?,
            original_events:initialization_field!(cx,"original_events",|cx|wire.original_events.try_copy_with(cx))?,
            original_records:wire.original_records,
            original_event_count:wire.original_event_count,
            capture_day:wire.capture_day,
            capture_program:initialization_field!(cx,"capture_program",|cx|wire.capture_program.try_copy_with(cx))?,
            prior_snapshot:initialization_field!(cx,"prior_snapshot",|cx|wire.prior_snapshot.try_copy_with(cx))?,
            adoption_revision:wire.adoption_revision,
        })
    }
    pub(super) fn try_clone_with(&self,cx:&mut crate::product_alloc::AllocationContext)->Result<Self>{
        Ok(Self{
            version:self.version,
            operation:initialization_field!(cx,"operation",|cx|writer_copy_string(&self.operation,cx))?,
            layer:initialization_field!(cx,"layer",|cx|self.layer.try_copy_with(cx))?,
            before_data:initialization_field!(cx,"before_data",|cx|self.before_data.try_copy_with(cx))?,
            after_data:initialization_field!(cx,"after_data",|cx|self.after_data.try_copy_with(cx))?,
            before_schema:initialization_field!(cx,"before_schema",|cx|self.before_schema.try_copy_with(cx))?,
            after_schema:initialization_field!(cx,"after_schema",|cx|self.after_schema.try_copy_with(cx))?,
            additions:initialization_field!(cx,"additions",|cx|writer_copy_vec(&self.additions,cx,|addition,cx|Ok(RetainedMetadataAddition{
                record:initialization_field!(cx,"addition.record",|cx|writer_copy_record_ref(&addition.record,cx))?,
                values:retained_values(addition.values.iter(),cx)?,
            })))?,
            auxiliary:initialization_field!(cx,"auxiliary",|cx|writer_copy_vec(&self.auxiliary,cx,retained_auxiliary))?,
            business_projection:initialization_field!(cx,"business_projection",|cx|self.business_projection.try_copy_with(cx))?,
            original_events:initialization_field!(cx,"original_events",|cx|self.original_events.try_copy_with(cx))?,
            original_records:self.original_records,
            original_event_count:self.original_event_count,
            capture_day:self.capture_day,
            capture_program:initialization_field!(cx,"capture_program",|cx|self.capture_program.try_copy_with(cx))?,
            prior_snapshot:initialization_field!(cx,"prior_snapshot",|cx|self.prior_snapshot.try_copy_with(cx))?,
            adoption_revision:self.adoption_revision,
        })
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnedAdoptionV2 {
    pub version: u32,
    pub decisions: Vec<Id>,
    pub plan: Digest,
    pub composition: Digest,
    pub initialization: Option<Digest>,
    pub initialized_compatibility: CompatibilityReport,
    pub revision: u64,
}
// Closed writer-only copies. The vector backing and every copied variable
// string below belong to the actual returned persisted receipt, not scratch.
fn writer_copy_string(value: &str, cx: &mut crate::product_alloc::AllocationContext) -> Result<String> {
    Ok(crate::product_alloc::try_copy_str(value, cx, crate::product_alloc::AllocationSite::String)?)
}

fn writer_copy_vec<T, U>(
    values: &[T], cx: &mut crate::product_alloc::AllocationContext,
    mut copy: impl FnMut(&T, &mut crate::product_alloc::AllocationContext) -> Result<U>,
) -> Result<Vec<U>> {
    let mut result = Vec::new();
    crate::product_alloc::try_reserve(&mut result, values.len(), cx, crate::product_alloc::AllocationSite::Vector)?;
    for value in values { result.push(copy(value, cx)?); }
    Ok(result)
}

fn writer_copy_source_request(
    request: &OwnedSourceRequest, cx: &mut crate::product_alloc::AllocationContext,
) -> Result<OwnedSourceRequest> {
    Ok(OwnedSourceRequest {
        before: manifest_field!(cx,"manifest.request.before",|cx|request.before.try_copy_with(cx))?,
        after: manifest_field!(cx,"manifest.request.after",|cx|request.after.try_copy_with(cx))?,
        root_entity: manifest_field!(cx,"manifest.request.root_entity",|cx|writer_copy_string(&request.root_entity, cx))?,
        edits: manifest_field!(cx,"manifest.request.edits",|cx|writer_copy_vec(&request.edits, cx, writer_copy_edit))?,
    })
}

fn writer_copy_edit(edit: &OwnedSpanEdit, cx: &mut crate::product_alloc::AllocationContext) -> Result<OwnedSpanEdit> {
    Ok(OwnedSpanEdit {
        id: manifest_field!(cx,"manifest.edit.id",|cx|writer_copy_string(&edit.id, cx))?,
        before: manifest_field!(cx,"manifest.edit.before",|cx|writer_copy_endpoint(&edit.before,cx))?,
        after: manifest_field!(cx,"manifest.edit.after",|cx|writer_copy_endpoint(&edit.after,cx))?,
    })
}

fn writer_copy_record_ref(record: &RecordRef, cx: &mut crate::product_alloc::AllocationContext) -> Result<RecordRef> {
    Ok(RecordRef {
        entity: writer_copy_string(&record.entity, cx)?,
        record: writer_copy_string(&record.record, cx)?,
    })
}

fn writer_copy_preview_request(request: &OwnedPreviewRequest, cx: &mut crate::product_alloc::AllocationContext) -> Result<OwnedPreviewRequest> {
    Ok(OwnedPreviewRequest {
        inventory: CommonFactInventoryRequest {
            snapshot: request.inventory.snapshot.try_copy_with(cx)?,
            sources: writer_copy_source_request(&request.inventory.sources, cx)?,
            lifecycle: CommonFactLifecycleSuggestion {
                entity: writer_copy_string(&request.inventory.lifecycle.entity, cx)?,
                before: writer_copy_expr(&request.inventory.lifecycle.before, cx)?,
                after: writer_copy_expr(&request.inventory.lifecycle.after, cx)?,
                meaning: writer_copy_string(&request.inventory.lifecycle.meaning, cx)?,
            },
        },
        auxiliary: writer_copy_vec(&request.auxiliary, cx, |auxiliary, cx| {
            Ok(OwnedAuxiliary {
                entity: writer_copy_string(&auxiliary.entity, cx)?,
                owner_field: writer_copy_string(&auxiliary.owner_field, cx)?,
            })
        })?,
        population: match &request.population {
            ScopePopulation::All => ScopePopulation::All,
            ScopePopulation::FutureWork => ScopePopulation::FutureWork,
            ScopePopulation::SelectedUnfinished { records } => ScopePopulation::SelectedUnfinished {
                records: writer_copy_vec(records, cx, writer_copy_record_ref)?,
            },
        },
        excluded_records: writer_copy_vec(&request.excluded_records, cx, writer_copy_record_ref)?,
        operations: request.operations.clone(),
        availability: request.availability.clone(),
        purpose: writer_copy_string(&request.purpose, cx)?,
    })
}

// Direct copies of already validated/regenerated bounded layer expressions.
// Each Box and Vec is the actual destination owner, never a serialization or
// preflight allocation. The existing source validation remains authoritative.
fn writer_copy_expr_box(value: &Expr, cx: &mut crate::product_alloc::AllocationContext) -> Result<Box<Expr>> {
    Ok(crate::product_alloc::try_box(writer_copy_expr(value, cx)?, cx)?)
}

fn writer_copy_expr(value: &Expr, cx: &mut crate::product_alloc::AllocationContext) -> Result<Expr> {
    Ok(match value {
        Expr::Literal { value_type, value } => Expr::Literal {
            value_type: crate::product_contract::try_clone_type_with(value_type, cx)?,
            value: crate::product_contract::try_clone_data_value_with(value, cx)?,
        },
        Expr::Variable { name } => Expr::Variable { name: writer_copy_string(name, cx)? },
        Expr::Field { record, field } => Expr::Field {
            record: writer_copy_expr_box(record, cx)?,
            field: writer_copy_string(field, cx)?,
        },
        Expr::State { state } => Expr::State { state: writer_copy_string(state, cx)? },
        Expr::Today => Expr::Today,
        Expr::Query { entity, binding, predicate, sort, limit, include_archived } => Expr::Query {
            entity: writer_copy_string(entity, cx)?,
            binding: writer_copy_string(binding, cx)?,
            predicate: writer_copy_expr_box(predicate, cx)?,
            sort: writer_copy_vec(sort, cx, |key, cx| Ok(SortKey {
                value: writer_copy_expr(&key.value, cx)?,
                descending: key.descending,
            }))?,
            limit: *limit,
            include_archived: *include_archived,
        },
        Expr::Filter { items, binding, predicate } => Expr::Filter {
            items: writer_copy_expr_box(items, cx)?,
            binding: writer_copy_string(binding, cx)?,
            predicate: writer_copy_expr_box(predicate, cx)?,
        },
        Expr::Any { items, binding, predicate } => Expr::Any {
            items: writer_copy_expr_box(items, cx)?,
            binding: writer_copy_string(binding, cx)?,
            predicate: writer_copy_expr_box(predicate, cx)?,
        },
        Expr::All { items, binding, predicate } => Expr::All {
            items: writer_copy_expr_box(items, cx)?,
            binding: writer_copy_string(binding, cx)?,
            predicate: writer_copy_expr_box(predicate, cx)?,
        },
        Expr::Map { items, binding, value } => Expr::Map {
            items: writer_copy_expr_box(items, cx)?,
            binding: writer_copy_string(binding, cx)?,
            value: writer_copy_expr_box(value, cx)?,
        },
        Expr::Count { items } => Expr::Count {
            items: writer_copy_expr_box(items, cx)?,
        },
        Expr::Sum { items } => Expr::Sum {
            items: writer_copy_expr_box(items, cx)?,
        },
        Expr::Contains { items, value } => Expr::Contains {
            items: writer_copy_expr_box(items, cx)?,
            value: writer_copy_expr_box(value, cx)?,
        },
        Expr::Equal { left, right } => Expr::Equal {
            left: writer_copy_expr_box(left, cx)?,
            right: writer_copy_expr_box(right, cx)?,
        },
        Expr::Less { left, right } => Expr::Less {
            left: writer_copy_expr_box(left, cx)?,
            right: writer_copy_expr_box(right, cx)?,
        },
        Expr::Add { left, right } => Expr::Add {
            left: writer_copy_expr_box(left, cx)?,
            right: writer_copy_expr_box(right, cx)?,
        },
        Expr::Subtract { left, right } => Expr::Subtract {
            left: writer_copy_expr_box(left, cx)?,
            right: writer_copy_expr_box(right, cx)?,
        },
        Expr::Concat { left, right } => Expr::Concat {
            left: writer_copy_expr_box(left, cx)?,
            right: writer_copy_expr_box(right, cx)?,
        },
        Expr::TextContains { text, search } => Expr::TextContains {
            text: writer_copy_expr_box(text, cx)?,
            search: writer_copy_expr_box(search, cx)?,
        },
        Expr::Lower { value } => Expr::Lower {
            value: writer_copy_expr_box(value, cx)?,
        },
        Expr::Not { value } => Expr::Not {
            value: writer_copy_expr_box(value, cx)?,
        },
        Expr::If { condition, then_value, else_value } => Expr::If {
            condition: writer_copy_expr_box(condition, cx)?,
            then_value: writer_copy_expr_box(then_value, cx)?,
            else_value: writer_copy_expr_box(else_value, cx)?,
        },
        Expr::Coalesce { value, fallback } => Expr::Coalesce {
            value: writer_copy_expr_box(value, cx)?,
            fallback: writer_copy_expr_box(fallback, cx)?,
        },
        Expr::DateAdd { date, days } => Expr::DateAdd {
            date: writer_copy_expr_box(date, cx)?,
            days: writer_copy_expr_box(days, cx)?,
        },
        Expr::DateDifference { later, earlier } => Expr::DateDifference {
            later: writer_copy_expr_box(later, cx)?,
            earlier: writer_copy_expr_box(earlier, cx)?,
        },
        Expr::And { values } => Expr::And {
            values: writer_copy_vec(values, cx, writer_copy_expr)?,
        },
        Expr::Or { values } => Expr::Or {
            values: writer_copy_vec(values, cx, writer_copy_expr)?,
        },
    })
}

fn writer_copy_projection(recipe: &OwnedProjectionRecipe, cx: &mut crate::product_alloc::AllocationContext) -> Result<OwnedProjectionRecipe> {
    Ok(OwnedProjectionRecipe {
        location: writer_copy_string(&recipe.location, cx)?,
        destination: match &recipe.destination {
            OwnedProjectionDestination::ViewColumn { view, column } => OwnedProjectionDestination::ViewColumn {
                view: writer_copy_string(view, cx)?,
                column: writer_copy_string(column, cx)?,
            },
            OwnedProjectionDestination::RootCount { observable, include_archived } => OwnedProjectionDestination::RootCount {
                observable: writer_copy_string(observable, cx)?,
                include_archived: *include_archived,
            },
        },
        binding: writer_copy_string(&recipe.binding, cx)?,
        value_type: crate::product_contract::try_clone_type_with(&recipe.value_type, cx)?,
        host_value_type: crate::product_contract::try_clone_type_with(&recipe.host_value_type, cx)?,
        absent_value: recipe.absent_value.as_ref().map(|value| crate::product_contract::try_clone_data_value_with(value, cx)).transpose()?,
        baseline: recipe.baseline.as_ref().map(|expr| writer_copy_expr(expr, cx)).transpose()?,
        candidate: writer_copy_expr(&recipe.candidate, cx)?,
        capture_required: recipe.capture_required,
    })
}

// Real derived action/phase/span copies for the new durable layer. The
// environments/parameters remain their original BTreeMap owners.
fn writer_copy_action(action: &CommonFactAction, cx: &mut crate::product_alloc::AllocationContext) -> Result<CommonFactAction> {
    Ok(CommonFactAction {
        action: writer_copy_string(&action.action, cx)?,
        parameters: action.parameters.clone(),
        guards: writer_copy_vec(&action.guards, cx, writer_copy_expr)?,
        ensures: writer_copy_vec(&action.ensures, cx, writer_copy_expr)?,
        before_identity: action.before_identity.try_copy_with(cx)?,
        after_identity: action.after_identity.try_copy_with(cx)?,
        phases: writer_copy_vec(&action.phases, cx, |phase, cx| {
            Ok(CommonFactPhase {
                kind: phase.kind,
                edit: phase.edit.as_ref().map(|id| writer_copy_string(id, cx)).transpose()?,
                before: writer_copy_span(&phase.before, cx)?,
                after: writer_copy_span(&phase.after, cx)?,
            })
        })?,
    })
}

fn writer_copy_span(span: &CommonFactSpan, cx: &mut crate::product_alloc::AllocationContext) -> Result<CommonFactSpan> {
    Ok(CommonFactSpan {
        path: writer_copy_vec(&span.path, cx, |index, _| Ok(*index))?,
        len: span.len,
        digest: span.digest.try_copy_with(cx)?,
        environment: span.environment.clone(),
        controls: writer_copy_vec(&span.controls, cx, writer_copy_expr)?,
        previous: span.previous.as_ref().map(|id| id.try_copy_with(cx)).transpose()?,
        next: span.next.as_ref().map(|id| id.try_copy_with(cx)).transpose()?,
    })
}

fn writer_copy_structure(structure: &OwnedStructuralReport, cx: &mut crate::product_alloc::AllocationContext) -> Result<OwnedStructuralReport> {
    Ok(OwnedStructuralReport {
        before: structure.before.try_copy_with(cx)?,
        after: structure.after.try_copy_with(cx)?,
        root_entity: writer_copy_string(&structure.root_entity, cx)?,
        edits: writer_copy_vec(&structure.edits, cx, writer_copy_edit)?,
        common_statements: writer_copy_vec(&structure.common_statements, cx, |statement, cx| {
            Ok(OwnedCommonStatement {
                action: writer_copy_string(&statement.action, cx)?,
                before: writer_copy_vec(&statement.before, cx, |index, _| Ok(*index))?,
                after: writer_copy_vec(&statement.after, cx, |index, _| Ok(*index))?,
                kind: statement.kind,
            })
        })?,
        writers: writer_copy_vec(&structure.writers, cx, |writer, cx| {
            Ok(OwnedWriter {
                side: writer.side,
                source: writer.source.try_copy_with(cx)?,
                action: writer_copy_string(&writer.action, cx)?,
                path: writer_copy_vec(&writer.path, cx, |index, _| Ok(*index))?,
                kind: writer.kind,
                entity: writer_copy_string(&writer.entity, cx)?,
                field: writer.field.as_ref().map(|id| writer_copy_string(id, cx)).transpose()?,
                value_type: writer.value_type.as_ref().map(|typ| crate::product_contract::try_clone_type_with(typ, cx)).transpose()?,
            })
        })?,
        changes: writer_copy_vec(&structure.changes, cx, |change, cx| {
            Ok(OwnedStructuralChange {
                kind: change.kind,
                container: change.container.as_ref().map(|id| writer_copy_string(id, cx)).transpose()?,
                id: writer_copy_string(&change.id, cx)?,
                before: change.before.as_ref().map(|id| id.try_copy_with(cx)).transpose()?,
                after: change.after.try_copy_with(cx)?,
                before_type: change.before_type.as_ref().map(|typ| crate::product_contract::try_clone_type_with(typ, cx)).transpose()?,
                after_type: change.after_type.as_ref().map(|typ| crate::product_contract::try_clone_type_with(typ, cx)).transpose()?,
            })
        })?,
    })
}

fn writer_copy_endpoint(
    endpoint: &OwnedSpanEndpoint, cx: &mut crate::product_alloc::AllocationContext,
) -> Result<OwnedSpanEndpoint> {
    Ok(OwnedSpanEndpoint {
        source: manifest_field!(cx,"manifest.endpoint.source",|cx|endpoint.source.try_copy_with(cx))?,
        action: manifest_field!(cx,"manifest.endpoint.action",|cx|writer_copy_string(&endpoint.action,cx))?,
        list_path: manifest_field!(cx,"manifest.endpoint.list_path",|cx|writer_copy_vec(&endpoint.list_path,cx,|index,_|Ok(*index)))?,
        start: endpoint.start,
        len: endpoint.len,
        kinds: manifest_field!(cx,"manifest.endpoint.kinds",|cx|writer_copy_vec(&endpoint.kinds,cx,|kind,_|Ok(*kind)))?,
        digest: manifest_field!(cx,"manifest.endpoint.digest",|cx|endpoint.digest.try_copy_with(cx))?,
        previous: manifest_field!(cx,"manifest.endpoint.previous",|cx|endpoint.previous.as_ref().map(|id|id.try_copy_with(cx)).transpose())?,
        next: manifest_field!(cx,"manifest.endpoint.next",|cx|endpoint.next.as_ref().map(|id|id.try_copy_with(cx)).transpose())?,
        root: endpoint.root.as_ref().map(|root| -> Result<OwnedRootBinding> {
            Ok(OwnedRootBinding {
                name: manifest_field!(cx,"manifest.endpoint.root.name",|cx|writer_copy_string(&root.name,cx))?,
                value_type: manifest_field!(cx,"manifest.endpoint.root.type",|cx|crate::product_contract::try_clone_type_with(&root.value_type,cx))?,
            })
        }).transpose()?,
    })
}

pub(super) fn clone_compatibility_for_owned_writer(
    report: &CompatibilityReport, cx: &mut crate::product_alloc::AllocationContext,
) -> Result<CompatibilityReport> {
    Ok(CompatibilityReport {
        state: report.state,
        current_data: report.current_data.try_copy_with(cx)?,
        target_program: report.target_program.try_copy_with(cx)?,
        retained_records: writer_copy_vec(&report.retained_records, cx, |record, cx| {
            Ok(RecordRef {
                entity: writer_copy_string(&record.entity, cx)?,
                record: writer_copy_string(&record.record, cx)?,
            })
        })?,
        retained_events: writer_copy_vec(&report.retained_events, cx, |id, cx| writer_copy_string(id, cx))?,
        retained_fields: writer_copy_vec(&report.retained_fields, cx, |field, cx| {
            Ok(SemanticKey {
                kind: field.kind,
                entity: field.entity.as_ref().map(|id| writer_copy_string(id, cx)).transpose()?,
                id: writer_copy_string(&field.id, cx)?,
            })
        })?,
        issues: writer_copy_vec(&report.issues, cx, |issue, cx| writer_copy_string(issue, cx))?,
    })
}

impl OwnedAdoptionV2 {
    fn clone_for_owned_writer(&self, cx: &mut crate::product_alloc::AllocationContext) -> Result<Self> {
        Ok(Self {
            version: self.version,
            decisions: writer_copy_vec(&self.decisions, cx, |id, cx| writer_copy_string(id, cx))?,
            plan: self.plan.try_copy_with(cx)?,
            composition: self.composition.try_copy_with(cx)?,
            initialization: self.initialization.as_ref().map(|id| id.try_copy_with(cx)).transpose()?,
            initialized_compatibility: clone_compatibility_for_owned_writer(&self.initialized_compatibility, cx)?,
            revision: self.revision,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnedRehearsalV2 {
    pub version: u32,
    pub manifest: OwnedCompositionV2,
    pub seed: Digest,
    pub layer: Option<OwnedLayerV2>,
    pub initialization: Option<OwnedInitializationV2>,
    pub compatibility: CompatibilityReport,
    pub recorded_by: Id,
    pub recorded_revision: u64,
    pub witnesses: BTreeMap<Id, Digest>,
}
impl OwnedRehearsalV2 {
    pub fn identity(&self) -> Result<Digest> {
        identity("owned-scope-rehearsal/2", self)
    }

    // Actual retained receipt owners use the writer allocation context.
    // The witness map's BTreeMap node allocation remains the legacy owner.
    fn clone_for_owned_writer(&self, cx: &mut crate::product_alloc::AllocationContext) -> Result<Self> {
        Ok(Self {
            version: self.version,
            manifest: self.manifest.clone_for_owned_writer(cx)?,
            seed: self.seed.try_copy_with(cx)?,
            layer: self.layer.as_ref().map(|layer| layer.clone_for_owned_writer(cx)).transpose()?,
            initialization: self.initialization.as_ref().map(|init| init.clone_for_owned_writer(cx)).transpose()?,
            compatibility: clone_compatibility_for_owned_writer(&self.compatibility, cx)?,
            recorded_by: writer_copy_string(&self.recorded_by, cx)?,
            recorded_revision: self.recorded_revision,
            witnesses: self.witnesses.iter().map(|(id, digest)| {
                Ok((writer_copy_string(id, cx)?, digest.try_copy_with(cx)?))
            }).collect::<Result<BTreeMap<_, _>>>()?,
        })
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnedCorrespondenceV2 {
    pub version: u32,
    pub source: CapturedProgram,
    pub original: DataSnapshot,
    pub target: Digest,
    pub day: i32,
    pub projected: Digest,
    pub operation_seed: Digest,
    pub scenario: Option<ScopeScenarioCorrespondence>,
    pub layer: Digest,
    pub composition: Digest,
    pub initialization: Digest,
    pub basis: Digest,
    pub session: SessionState,
    pub decisions: Digest,
    pub random_seed: u64,
}
impl OwnedCorrespondenceV2 {
    pub fn identity(&self) -> Result<Digest> {
        identity("owned-scope-correspondence/2", self)
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnedCorrespondenceReceiptV2 {
    pub proof: OwnedCorrespondenceV2,
    pub operation: Id,
    pub revision: u64,
}
impl OwnedCorrespondenceReceiptV2 {
    pub fn identity(&self) -> Result<Digest> {
        identity("owned-correspondence-receipt/2", self)
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnedScopeStateV2 {
    pub version: u32,
    pub layers: BTreeMap<Digest, OwnedLayerV2>,
    pub compositions: BTreeMap<Digest, OwnedCompositionV2>,
    pub initializations: Vec<OwnedInitializationV2>,
    pub adoptions: Vec<OwnedAdoptionV2>,
    pub rehearsals: BTreeMap<Digest, OwnedRehearsalV2>,
    pub correspondences: BTreeMap<Digest, OwnedCorrespondenceReceiptV2>,
}
impl OwnedScopeStateV2 {
    pub(super) fn clone_for_owned_writer(&self, cx: &mut crate::product_alloc::AllocationContext) -> Result<Self> {
        Ok(Self {
            version: self.version,
            layers: self.layers.clone(),
            compositions: self.compositions.clone(),
            initializations: writer_copy_vec(&self.initializations, cx, OwnedInitializationV2::clone_for_owned_writer)?,
            adoptions: writer_copy_vec(&self.adoptions, cx, OwnedAdoptionV2::clone_for_owned_writer)?,
            // Keys and receipts are copied fallibly in canonical order; the
            // BTreeMap nodes themselves still allocate through the legacy map.
            rehearsals: self.rehearsals.iter().map(|(key, receipt)| {
                Ok((key.try_copy_with(cx)?, receipt.clone_for_owned_writer(cx)?))
            }).collect::<Result<BTreeMap<_, _>>>()?,
            correspondences: self.correspondences.clone(),
        })
    }
}
impl Default for OwnedScopeStateV2 {
    fn default() -> Self {
        Self {
            version: OWNED_SCOPE_VERSION,
            layers: BTreeMap::new(),
            compositions: BTreeMap::new(),
            initializations: vec![],
            adoptions: vec![],
            rehearsals: BTreeMap::new(),
            correspondences: BTreeMap::new(),
        }
    }
}
/// One exact family-wide recording recipe. This binds all retained proofs,
/// including correspondence and witness inventories; it is not scalar adoption.
pub(super) fn recording_request(
    proof: &OwnedRehearsalV2,
    correspondences: &[OwnedCorrespondenceV2],
) -> Result<Digest> {
    identity("owned-rehearsal-recording/2", &(proof, correspondences))
}
pub(super) fn adoption_request(
    plan: &AdoptionPlan,
    graph: &DecisionGraph,
    composition: &OwnedCompositionV2,
    initialization: &OwnedInitializationV2,
) -> Result<Digest> {
    identity(
        "owned-adoption-recording/2",
        &(plan, graph, composition, initialization),
    )
}

/// Output is the result of the authenticated transition recipe, not an
/// initializer or first-entry adoption request.
pub(super) fn transition_request(plan: &AdoptionPlan, graph: &DecisionGraph, manifest: &OwnedCompositionV2) -> Result<Digest> {
    identity("owned-transition-recording/2", &(plan, graph, manifest))
}

#[cfg(test)]
mod writer_expr_copy_tests {
    use super::*;
    use crate::product_alloc::{observe_writer_growths_for_test, AllocationContext, AllocationFailure,
        AllocationFailureKind, AllocationSite};
    use std::num::NonZeroUsize;

    // Direct helper coverage only. These heterogeneous syntax values are not
    // claimed to form a valid producer request or an admitted expression.
    #[test]
    fn writer_expr_copy_all_variants_and_each_reached_growth() {
        fn child() -> Box<Expr> { Box::new(Expr::Variable { name: "child".into() }) }
        let tree = Expr::And { values: vec![
            Expr::Literal {
                value_type: Type::List { item: Box::new(Type::Optional { item: Box::new(Type::Reference { entity: "entity".into() }) }) },
                value: DataValue::List {
                    item_type: Type::Optional { item: Box::new(Type::Reference { entity: "entity".into() }) },
                    items: vec![DataValue::Reference { entity: "entity".into(), record: "record".into() }, DataValue::Null],
                },
            },
            Expr::Literal { value_type: Type::Text, value: DataValue::Text { value: "text".into() } },
            Expr::Literal { value_type: Type::Boolean, value: DataValue::Boolean { value: true } },
            Expr::Literal { value_type: Type::Integer, value: DataValue::Integer { value: 7 } },
            Expr::Literal { value_type: Type::Date, value: DataValue::Date { days: -3 } },
            Expr::Variable { name: "v".into() },
            Expr::Field { record: child(), field: "field".into() },
            Expr::State { state: "state".into() },
            Expr::Today,
            Expr::Query { entity: "entity".into(), binding: "binding".into(), predicate: child(),
                sort: vec![SortKey { value: Expr::Not { value: child() }, descending: true },
                    SortKey { value: Expr::Today, descending: false }], limit: 4, include_archived: true },
            Expr::Filter { items: child(), binding: "b".into(), predicate: child() },
            Expr::Map { items: child(), binding: "b".into(), value: child() },
            Expr::Count { items: child() },
            Expr::Any { items: child(), binding: "b".into(), predicate: child() },
            Expr::All { items: child(), binding: "b".into(), predicate: child() },
            Expr::Sum { items: child() },
            Expr::Contains { items: child(), value: child() },
            Expr::Equal { left: child(), right: child() },
            Expr::Less { left: child(), right: child() },
            Expr::Add { left: child(), right: child() },
            Expr::Subtract { left: child(), right: child() },
            Expr::Concat { left: child(), right: child() },
            Expr::TextContains { text: child(), search: child() },
            Expr::Lower { value: child() },
            Expr::Or { values: vec![Expr::Today, Expr::Not { value: child() }] },
            Expr::Not { value: child() },
            Expr::If { condition: child(), then_value: child(), else_value: child() },
            Expr::Coalesce { value: child(), fallback: child() },
            Expr::DateAdd { date: child(), days: child() },
            Expr::DateDifference { later: child(), earlier: child() },
        ] };
        let before = tree.clone();
        let mut fresh = AllocationContext::new();
        let (copied, trace) = observe_writer_growths_for_test(&mut fresh, |cx| writer_copy_expr(&tree, cx));
        assert_eq!(copied.unwrap(), before);
        assert_eq!(tree, before);
        assert_eq!(fresh.growth_requests(), trace.len());
        assert!(trace.iter().any(|(site, _)| *site == AllocationSite::Box));
        assert!(trace.iter().any(|(site, _)| *site == AllocationSite::Vector));
        assert!(trace.iter().any(|(site, _)| *site == AllocationSite::String));
        for (index, &(site, bytes)) in trace.iter().enumerate() {
            let ordinal = index + 1;
            let expected = AllocationFailure { kind: AllocationFailureKind::Injected, site, requested_bytes: Some(bytes) };
            let mut refusal = AllocationContext::fail_nth_growth(NonZeroUsize::new(ordinal).unwrap(), false);
            assert!(matches!(writer_copy_expr(&tree, &mut refusal),
                Err(StoreError::PointerCodec(crate::product_store::PointerCodecFailure::Allocation(actual))) if actual == expected));
            assert_eq!(refusal.first_failure(), Some(expected));
            assert_eq!(refusal.growth_requests(), ordinal);
            assert_eq!(tree, before);
            assert_eq!(writer_copy_expr(&tree, &mut refusal).unwrap(), before);
            assert_eq!(refusal.growth_requests(), ordinal + trace.len());
            assert_eq!(tree, before);
        }
        eprintln!("WRITER_EXPR_HELPER all_variants=true growths={} each_refusal_retry=true", trace.len());
    }
}
