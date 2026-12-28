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
    // closed fields. Basis, lifecycle proof and open projection/phase/value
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
                projections: self.inventory.projections.clone(),
                phases: self.inventory.phases.clone(),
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
            business: self.business.try_copy_with(cx)?,
            layers: writer_copy_vec(&self.layers, cx, |id, cx| Ok(id.try_copy_with(cx)?))?,
            active: self.active.clone(),
            previous: self.previous.as_ref().map(|id| id.try_copy_with(cx)).transpose()?,
            operation: writer_copy_string(&self.operation, cx)?,
            runtime: writer_copy_string(&self.runtime, cx)?,
            driver: writer_copy_string(&self.driver, cx)?,
            output: self.output.try_copy_with(cx)?,
            correspondences: writer_copy_vec(&self.correspondences, cx, |correspondence, cx| {
                Ok(OwnedImplementationCorrespondenceV2 {
                    version: correspondence.version,
                    source: correspondence.source.try_copy_with(cx)?,
                    target: correspondence.target.try_copy_with(cx)?,
                    sources: writer_copy_source_request(&correspondence.sources, cx)?,
                })
            })?,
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
        before: request.before.try_copy_with(cx)?,
        after: request.after.try_copy_with(cx)?,
        root_entity: writer_copy_string(&request.root_entity, cx)?,
        edits: writer_copy_vec(&request.edits, cx, writer_copy_edit)?,
    })
}

fn writer_copy_edit(edit: &OwnedSpanEdit, cx: &mut crate::product_alloc::AllocationContext) -> Result<OwnedSpanEdit> {
    Ok(OwnedSpanEdit {
        id: writer_copy_string(&edit.id, cx)?,
        before: writer_copy_endpoint(&edit.before, cx)?,
        after: writer_copy_endpoint(&edit.after, cx)?,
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
            // Lifecycle suggestions still own arbitrary Expr trees.
            lifecycle: request.inventory.lifecycle.clone(),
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
        source: endpoint.source.try_copy_with(cx)?,
        action: writer_copy_string(&endpoint.action, cx)?,
        list_path: writer_copy_vec(&endpoint.list_path, cx, |index, _| Ok(*index))?,
        start: endpoint.start,
        len: endpoint.len,
        kinds: writer_copy_vec(&endpoint.kinds, cx, |kind, _| Ok(*kind))?,
        digest: endpoint.digest.try_copy_with(cx)?,
        previous: endpoint.previous.as_ref().map(|id| id.try_copy_with(cx)).transpose()?,
        next: endpoint.next.as_ref().map(|id| id.try_copy_with(cx)).transpose()?,
        root: endpoint.root.as_ref().map(|root| -> Result<OwnedRootBinding> {
            Ok(OwnedRootBinding {
                name: writer_copy_string(&root.name, cx)?,
                value_type: crate::product_contract::try_clone_type_with(&root.value_type, cx)?,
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
            initializations: self.initializations.clone(),
            adoptions: writer_copy_vec(&self.adoptions, cx, OwnedAdoptionV2::clone_for_owned_writer)?,
            rehearsals: self.rehearsals.clone(),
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
