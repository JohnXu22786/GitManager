//! Separate generated-project format with immutable snapshots and one atomic
//! activation pointer. Legacy order projects are never read or rewritten here.
mod files;
#[cfg(test)]
pub(crate) use files::file_sync_testing;
#[cfg(test)]
#[path = "../../tests/fixtures/product_runtime/mod.rs"]
pub(crate) mod runtime_test_fixture;
mod json;
mod pointer;
use pointer::Pointer;
mod pointer_codec;
#[allow(dead_code)]
pub(crate) mod fallible_project_snapshot_decode;
use crate::product_alloc::{try_copy_str, AllocationContext, AllocationFailure, AllocationSite};
use pointer_codec::PointerDecodeError;
mod recovery_destination;
pub(crate) use recovery_destination::RecoveryDestination;
pub mod scope;
mod upgrade;
use crate::product_contract::*;
use crate::product_runtime::{merged_data, LocalRuntime, DRIVER_VERSION};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Component, Path};
use std::sync::{Arc, Mutex, MutexGuard};
pub(crate) use upgrade::VerifiedContainerUpgrade;
pub use upgrade::{UpgradeProgress, UpgradeSummary};

const MAGIC: &str = "gitmanager.generated-project";
pub const GENERATED_PROJECT_FORMAT: u32 = 3;
const FORMAT: u32 = GENERATED_PROJECT_FORMAT;
const MAX_STORE_BYTES: usize = 16 * 1024 * 1024;
/// Local envelopes retain multiple full captures and execution receipts. Each
/// individual source/provider document still has its separate 1 MiB cap.
pub(crate) const MAX_INTENTION_OBJECT_BYTES: usize = MAX_STORE_BYTES;
type Result<T> = std::result::Result<T, StoreError>;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerCodecFailure {
    Allocation(AllocationFailure),
    Malformed,
    EncodingInvariant,
}
#[derive(Debug)]
pub enum StoreError {
    Io(io::Error),
    Invalid(String),
    UnsupportedFormat(u32),
    UpgradeRequired,
    RestartRequired,
    ActivationUnconfirmed(String),
    Conflict(String),
    Incompatible(CompatibilityReport),
    Runtime(AdapterError),
    Corrupt(String),
    PointerCodec(PointerCodecFailure),
    #[cfg(test)]
    Interrupted(FaultPoint),
}
impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for StoreError {}
impl From<io::Error> for StoreError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}
impl From<ContractError> for StoreError {
    fn from(e: ContractError) -> Self {
        Self::Invalid(e.to_string())
    }
}
impl From<AdapterError> for StoreError {
    fn from(e: AdapterError) -> Self {
        Self::Runtime(e)
    }
}
impl From<serde_json::Error> for StoreError {
    fn from(e: serde_json::Error) -> Self {
        Self::Corrupt(e.to_string())
    }
}
impl From<AllocationFailure> for StoreError {
    fn from(failure: AllocationFailure) -> Self {
        Self::PointerCodec(PointerCodecFailure::Allocation(failure))
    }
}
impl From<PointerDecodeError> for StoreError {
    fn from(error: PointerDecodeError) -> Self {
        match error {
            PointerDecodeError::Json(error) => match error.cause {
                crate::product_json::Cause::Allocation(failure) => failure.into(),
                _ => Self::PointerCodec(PointerCodecFailure::Malformed),
            },
            PointerDecodeError::Schema(_) | PointerDecodeError::InvalidDigest => {
                Self::PointerCodec(PointerCodecFailure::Malformed)
            }
        }
    }
}
impl From<crate::product_json::canonical::EncodeError> for StoreError {
    fn from(error: crate::product_json::canonical::EncodeError) -> Self {
        match error {
            crate::product_json::canonical::EncodeError::Allocation(failure) => failure.into(),
            _ => Self::PointerCodec(PointerCodecFailure::EncodingInvariant),
        }
    }
}
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultPoint {
    AfterObject,
    BeforePointer,
    AfterPointer,
    AfterUpgradeObject,
    AfterUpgradeJournal,
    CancelPrimaryBeforePointer,
    CancelSecondaryBeforePointer,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OperationReceipt {
    pub operation: Id,
    pub request: Digest,
    pub revision: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trace_digest: Option<Digest>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdoptionReceipt {
    pub plan: AdoptionPlan,
    pub previous: Digest,
    pub active: Digest,
    pub revision: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectSnapshot {
    pub magic: String,
    pub version: u32,
    pub revision: u64,
    pub programs: Vec<CapturedProgram>,
    pub active_revision: Digest,
    pub data: DataSnapshot,
    pub session: SessionState,
    pub clock_day: i32,
    pub decisions: DecisionGraph,
    pub adoptions: Vec<AdoptionReceipt>,
    pub operations: BTreeMap<Id, OperationReceipt>,
    pub artifacts: Vec<LocalArtifact>,
    pub scope: scope::ScopeEnvelope,
}
fn revision(program: &CapturedProgram) -> std::result::Result<Digest, ContractError> {
    canonical_digest(IdentityDomain::Source, program)
}
impl ProjectSnapshot {
    pub fn program(&self) -> Result<&CapturedProgram> {
        self.programs
            .iter()
            .find(|p| revision(p).ok().as_ref() == Some(&self.active_revision))
            .ok_or_else(|| StoreError::Corrupt("active program revision missing".into()))
    }
    pub fn validate(&self) -> Result<()> {
        self.validate_container()?;
        scope::verify_snapshot(self)
    }
    pub(crate) fn validate_with_archive(
        &self,
    ) -> Result<Option<scope::ValidatedOwnedArchive<'_>>> {
        self.validate_container()?;
        scope::verify_snapshot_with_archive(self)
    }
    // Historical owned bases must satisfy every ordinary container invariant
    // without recursively re-entering reconstruction of the same proof family.
    pub(crate) fn validate_container(&self) -> Result<()> {
        if self.magic != MAGIC {
            return Err(StoreError::Corrupt("not a generated-tool project".into()));
        }
        if matches!(self.version, 1 | 2) {
            return Err(StoreError::UpgradeRequired);
        }
        if self.version != FORMAT {
            return Err(StoreError::UnsupportedFormat(self.version));
        }
        if self.programs.is_empty()
            || self.programs.len() > MAX_ITEMS
            || self.adoptions.len() > MAX_ITEMS
            || self.operations.len() > MAX_COLLECTION
            || self.artifacts.len() > MAX_ITEMS
        {
            return Err(StoreError::Invalid(
                "project history size limit reached".into(),
            ));
        }
        self.data.validate()?;
        self.decisions.validate()?;
        validate_day(self.clock_day)?;
        let mut revisions = std::collections::BTreeSet::new();
        let mut digests = std::collections::BTreeSet::new();
        for program in &self.programs {
            program.validate()?;
            if program.binding.project_id != self.data.project_id
                || !revisions.insert(revision(program)?)
            {
                return Err(StoreError::Corrupt(
                    "duplicate or foreign program revision".into(),
                ));
            }
            digests.insert(program.artifact.program_digest.clone());
        }
        for record in &self.data.records {
            if !digests.contains(&record.created_program) {
                return Err(StoreError::Corrupt(
                    "record producer revision missing".into(),
                ));
            }
        }
        for event in &self.data.events {
            if !digests.contains(&event.program) {
                return Err(StoreError::Corrupt(
                    "event producer revision missing".into(),
                ));
            }
        }
        self.session.validate(&self.program()?.program)?;
        for (id, receipt) in &self.operations {
            if !valid_id(id)
                || id != &receipt.operation
                || receipt.revision == 0
                || receipt.revision > self.revision
            {
                return Err(StoreError::Corrupt("invalid operation receipt".into()));
            }
        }
        let mut last = 0;
        for adoption in &self.adoptions {
            adoption.plan.validate()?;
            if adoption.revision <= last
                || adoption.revision > self.revision
                || !revisions.contains(&adoption.previous)
                || !revisions.contains(&adoption.active)
            {
                return Err(StoreError::Corrupt("invalid adoption history".into()));
            }
            last = adoption.revision;
        }
        for artifact in &self.artifacts {
            artifact.validate()?;
        }
        let emitted: Vec<_> = self
            .data
            .events
            .iter()
            .flat_map(|e| e.outputs.iter())
            .collect();
        if emitted != self.artifacts.iter().map(|a| &a.digest).collect::<Vec<_>>() {
            return Err(StoreError::Corrupt(
                "artifact inventory differs from committed output history".into(),
            ));
        }

        if self.artifacts.iter().map(|a| a.bytes.len()).sum::<usize>() > MAX_OUTPUT_BYTES {
            return Err(StoreError::Invalid("retained output byte limit".into()));
        }
        Ok(())
    }
}
/// Prepared locally against exact current identities. This is a rehearsal, not
/// authorization: the host must obtain the user's choice before calling adopt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreparedAdoption {
    plan: AdoptionPlan,
    expected_revision: u64,
    target: Digest,
}
impl PreparedAdoption {
    pub fn plan(&self) -> &AdoptionPlan {
        &self.plan
    }
}
#[derive(Clone)]
pub struct ProductStore {
    parent: Arc<files::Directory>,
    root: Arc<files::Directory>,
    name: std::ffi::OsString,
    upgrade_requires_reopen: Arc<std::sync::atomic::AtomicBool>,
    validation_cache: Arc<Mutex<ValidationCache>>,
}
#[derive(PartialEq, Eq)]
struct ValidationIdentity {
    runtime: RuntimeCapabilities,
    driver: &'static str,
    container: u32,
    family: &'static str,
    compiler: u32,
    verifier: u32,
    owned_lowerings: [u32;2],
    limits: RuntimeLimits,
}
struct ValidatedSnapshot {
    pointer: Pointer,
    bytes: Vec<u8>,
    identity: ValidationIdentity,
    owned_registry: Option<scope::ValidatedOwnedRegistry>,
}
/// A borrowed, already authenticated CURRENT; only the locked writer mints it.
pub(crate) struct LockedCurrent<'a> {
    store: &'a ProductStore,
    _lock: &'a files::WriteLock,
    snapshot: &'a ProjectSnapshot,
    pointer: Pointer,
    generation: u64,
    identity: ValidationIdentity,
}

#[cfg(test)]
thread_local! {
    static LOCKED_CURRENT_TEST_MATCHES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
#[derive(Clone, Copy, PartialEq, Eq)]
struct SnapshotOwnerMoveTest {
    magic: *const u8,
    programs: *const CapturedProgram,
}
#[cfg(test)]
thread_local! {
    // None is unarmed; Some(None) awaits one actual validated owner.
    static SNAPSHOT_OWNER_MOVE_TEST: std::cell::Cell<Option<Option<SnapshotOwnerMoveTest>>> =
        const { std::cell::Cell::new(None) };
}
#[cfg(test)]
impl SnapshotOwnerMoveTest {
    fn of(snapshot: &ProjectSnapshot) -> Self {
        assert!(!snapshot.magic.is_empty() && !snapshot.programs.is_empty());
        Self { magic: snapshot.magic.as_ptr(), programs: snapshot.programs.as_ptr() }
    }
    fn record(snapshot: &ProjectSnapshot) {
        SNAPSHOT_OWNER_MOVE_TEST.with(|state| {
            if let Some(previous) = state.get() {
                assert!(previous.is_none(), "unexpected second validated owner");
                state.set(Some(Some(Self::of(snapshot))));
            }
        });
    }
}

impl LockedCurrent<'_> {
    /// Still read and check CURRENT and its object. Only an exact-byte repeat
    /// can avoid parsing and canonicalizing the same authenticated snapshot.
    pub(crate) fn matches(
        &self, store: &ProductStore, expected: &ProjectSnapshot,
    ) -> Result<bool> {
        if !Arc::ptr_eq(&self.store.root, &store.root)
            || !Arc::ptr_eq(&self.store.validation_cache, &store.validation_cache)
            || !Arc::ptr_eq(&self.store.upgrade_requires_reopen, &store.upgrade_requires_reopen)
        {
            return Ok(store.load()? == *expected);
        }
        let result = (|| {
            let mut allocations = AllocationContext::new();
            let (pointer, bytes) = store.read_current_input(&mut allocations)?;
            let exact = {
                let cache = store.validation_cache_guard();
                cache.generation == Some(self.generation) && cache.verified.as_ref().is_some_and(|live| {
                    live.pointer == pointer && pointer == self.pointer && live.bytes == bytes
                        && live.identity == self.identity
                        && ProductStore::validation_identity(self.snapshot) == self.identity
                })
            };
            if exact {
                store.pinned()?;
                store.require_upgrade_complete(self.snapshot)?;
                #[cfg(test)]
                LOCKED_CURRENT_TEST_MATCHES.with(|matches| matches.set(matches.get() + 1));
                return Ok(self.snapshot == expected);
            }
            store.finish_current_input(
                pointer, bytes, false, &mut allocations, &mut AllocationContext::new(), &mut AllocationContext::new(),
                &mut AllocationContext::new(), &mut AllocationContext::new(), &mut AllocationContext::new(), &mut AllocationContext::new(), &mut AllocationContext::new(), &mut AllocationContext::new(), None,
                |snapshot, _| {
                    store.require_upgrade_complete(snapshot)?;
                    Ok(snapshot == expected)
                },
                |_, value| value,
            )
        })();
        if result.is_err() {
            store.clear_validation_cache();
        }
        result
    }
}

struct ValidationCache {
    generation: Option<u64>,
    verified: Option<ValidatedSnapshot>,
    #[cfg(test)]
    hits: usize,
    #[cfg(test)]
    validations: usize,
}
impl Default for ValidationCache {
    fn default() -> Self {
        Self {
            generation: Some(0), verified: None,
            #[cfg(test)] hits: 0,
            #[cfg(test)] validations: 0,
        }
    }
}
impl ValidationCache {
    fn install(&mut self, checked: ValidatedSnapshot) {
        // On exhaustion, ordinary validation still works; no locked token
        // can be issued or subsequently use the fast path.
        self.generation = self.generation.and_then(|n| n.checked_add(1));
        self.verified = Some(checked);
    }
}
impl ProductStore {
    fn validation_cache_guard(&self) -> MutexGuard<'_, ValidationCache> {
        match self.validation_cache.lock() {
            Ok(cache) => cache,
            Err(poisoned) => {
                // A poisoned cache never grants reuse. Keep verifying cold on
                // this handle; opening the store again creates a clean cache.
                let mut cache = poisoned.into_inner();
                cache.verified = None;
                cache
            }
        }
    }
    fn clear_validation_cache(&self) {
        self.validation_cache_guard().verified = None;
    }
    fn cached_owned_registry(
        &self,
        snapshot: &ProjectSnapshot,
    ) -> Option<scope::ValidatedOwnedRegistry> {
        let identity = Self::validation_identity(snapshot);
        let cache = self.validation_cache_guard();
        let validated = cache.verified.as_ref()?;
        (validated.identity == identity
            && validated.pointer.revision == snapshot.revision
            && validated.pointer.project_id == snapshot.data.project_id)
            .then(|| validated.owned_registry.clone())
            .flatten()
    }
    fn load_locked_current(
        &self, _lock: &files::WriteLock,
    ) -> Result<(ProjectSnapshot, Option<(Pointer, u64)>)> {
        let result = (|| {
            let mut allocations = AllocationContext::new();
            let (pointer, bytes) = self.read_current_input(&mut allocations)?;
            let mut proof = None;
            let snapshot = self.finish_current_input(
                pointer, bytes, false, &mut allocations, &mut AllocationContext::new(), &mut AllocationContext::new(),
                &mut AllocationContext::new(), &mut AllocationContext::new(), &mut AllocationContext::new(), &mut AllocationContext::new(), &mut AllocationContext::new(), &mut AllocationContext::new(), Some(&mut proof), |_, _| Ok::<_, StoreError>(()),
                |snapshot, ()| snapshot,
            )?;
            self.require_upgrade_complete(&snapshot)?;
            Ok((snapshot, proof))
        })();
        if result.is_err() { self.clear_validation_cache(); }
        result
    }

    fn locked_current<'a>(
        &'a self, lock: &'a files::WriteLock, snapshot: &'a ProjectSnapshot,
        proof: Option<(Pointer, u64)>,
    ) -> Option<LockedCurrent<'a>> {
        let (pointer, generation) = proof?;
        Some(LockedCurrent {
            store: self, _lock: lock, snapshot, pointer, generation,
            identity: Self::validation_identity(snapshot),
        })
    }
    #[cfg(test)]
    pub(crate) fn locked_current_matches_for_test() -> usize {
        LOCKED_CURRENT_TEST_MATCHES.with(std::cell::Cell::get)
    }
    #[cfg(test)]
    pub(crate) fn with_locked_current_for_test<T>(
        &self, inspect: impl FnOnce(&LockedCurrent<'_>, &ProjectSnapshot) -> T,
    ) -> T {
        let lock = self.root.lock().unwrap();
        let (current, proof) = self.load_locked_current(&lock).unwrap();
        let checked = self.locked_current(&lock, &current, proof).unwrap();
        inspect(&checked, &current)
    }
    fn validation_identity(snapshot: &ProjectSnapshot) -> ValidationIdentity {
        let runtime = LocalRuntime::default();
        ValidationIdentity {
            runtime: runtime.capabilities(),
            driver: DRIVER_VERSION,
            container: FORMAT,
            family: match &snapshot.scope {
                scope::ScopeEnvelope::ScalarV1(_) => "scalar_v1",
                scope::ScopeEnvelope::OwnedV2(_) => "owned_v2",
            },
            compiler: match &snapshot.scope {
                scope::ScopeEnvelope::ScalarV1(_) => scope::COMPILER_VERSION,
                scope::ScopeEnvelope::OwnedV2(_) => scope::OWNED_LOWERING_VERSION,
            },
            verifier: scope::SCOPE_VERIFIER_REVISION,
            owned_lowerings: scope::SUPPORTED_OWNED_LOWERINGS,
            limits: RuntimeLimits::default(),
        }
    }
    #[cfg(test)]
    pub(crate) fn validation_cache_stats(&self) -> (usize, usize) {
        let cache = self.validation_cache_guard();
        (cache.hits, cache.validations)
    }
    #[cfg(test)]
    pub(crate) fn poison_validation_cache_for_test(&self) {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _cache = self.validation_cache.lock().unwrap();
            panic!("synthetic validation-cache poison");
        }));
    }
    fn location(path: &Path) -> Result<(files::Directory, std::ffi::OsString)> {
        if !path.is_absolute()
            || path
                .components()
                .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
        {
            return Err(StoreError::Invalid(
                "choose an absolute project location without traversal".into(),
            ));
        }
        let name = path
            .file_name()
            .ok_or_else(|| StoreError::Invalid("project needs a directory name".into()))?
            .to_os_string();
        // Resolve the user-selected parent once, then pin it. The actual project
        // entry is opened without following symlinks.
        let parent = fs::canonicalize(
            path.parent()
                .ok_or_else(|| StoreError::Invalid("project needs a parent".into()))?,
        )?;
        Ok((files::Directory::open(&parent)?, name))
    }
    pub fn create(
        path: impl AsRef<Path>,
        program: &CapturedProgram,
        clock_day: i32,
    ) -> Result<Self> {
        program.validate()?;
        validate_day(clock_day)?;
        let snapshot = ProjectSnapshot {
            magic: MAGIC.into(),
            version: FORMAT,
            revision: 0,
            programs: vec![program.clone()],
            active_revision: revision(program)?,
            data: DataSnapshot::empty(&program.binding.project_id, &program.program)?,
            session: SessionState::initial(&program.program)?,
            clock_day,
            decisions: DecisionGraph {
                version: CONTRACT_VERSION,
                revision: 0,
                decisions: vec![],
            },
            adoptions: vec![],
            operations: BTreeMap::new(),
            artifacts: vec![],
            scope: scope::ScopeEnvelope::ScalarV1(scope::ScopeState::default()),
        };
        // Ordinary creation and recovery share the same fresh-only activation.
        Self::create_recovered(path, &snapshot)
    }
    /// Recover a complete snapshot into a new directory. This never replaces
    /// current work and is not a behavior rollback on current business data.
    /// Snapshots with intention references need `create_recovered_with` so the
    /// trusted host can verify and restore their immutable packages first.
    pub fn create_recovered(path: impl AsRef<Path>, snapshot: &ProjectSnapshot) -> Result<Self> {
        if !snapshot.decisions.decisions.is_empty()
            || snapshot
                .adoptions
                .iter()
                .any(|a| !a.plan.evidence.is_empty())
        {
            return Err(StoreError::Invalid(
                "this recovery needs its verified intention packages; use the complete backup"
                    .into(),
            ));
        }
        Self::create_recovered_with(path, snapshot, |_| Ok(()))
    }

    /// Trusted host-only recovery boundary. Validate the complete intention
    /// bundle before calling, then restore and verify it in `before_activate`.
    /// The callback receives a fresh, pinned store without a CURRENT pointer;
    /// it must not grant authority to imported check flags. Callback failure
    /// leaves an unactivated folder, never overwrites a destination and never
    /// deletes the original project or any backup.
    pub fn create_recovered_with<F>(
        path: impl AsRef<Path>,
        snapshot: &ProjectSnapshot,
        before_activate: F,
    ) -> Result<Self>
    where
        F: FnOnce(&ProductStore) -> Result<()>,
    {
        Self::create_recovered_at(path.as_ref(), None, snapshot, None, before_activate)
    }
    pub(crate) fn create_recovered_with_validated<F>(
        path: impl AsRef<Path>,
        snapshot: &ProjectSnapshot,
        archive: Option<&scope::ValidatedOwnedArchive<'_>>,
        before_activate: F,
    ) -> Result<Self>
    where
        F: FnOnce(&ProductStore) -> Result<()>,
    {
        Self::create_recovered_at(path.as_ref(), None, snapshot, archive, before_activate)
    }
    pub(crate) fn create_recovered_selected_validated<F>(
        destination: &RecoveryDestination,
        snapshot: &ProjectSnapshot,
        archive: Option<&scope::ValidatedOwnedArchive<'_>>,
        before_activate: F,
    ) -> Result<Self>
    where
        F: FnOnce(&ProductStore) -> Result<()>,
    {
        Self::create_recovered_at(
            destination.path(),
            Some(destination),
            snapshot,
            archive,
            before_activate,
        )
    }
    fn create_recovered_at<F>(
        path: &Path,
        selected: Option<&RecoveryDestination>,
        snapshot: &ProjectSnapshot,
        archive: Option<&scope::ValidatedOwnedArchive<'_>>,
        before_activate: F,
    ) -> Result<Self>
    where
        F: FnOnce(&ProductStore) -> Result<()>,
    {
        let owned_registry = match archive {
            Some(archive) if archive.belongs_to(snapshot) => {
                snapshot.validate_container()?;
                Some(archive.registry())
            }
            Some(_) => {
                return Err(StoreError::Invalid(
                    "validated owned archive belongs to another snapshot".into(),
                ));
            }
            None => {
                snapshot.validate()?;
                None
            }
        };
        if canonical_bytes(snapshot)?.len() > MAX_STORE_BYTES {
            return Err(StoreError::Invalid(
                "recovery snapshot exceeds the byte limit".into(),
            ));
        }
        LocalRuntime::default().resume(
            snapshot.program()?,
            &snapshot.data,
            &snapshot.session,
            snapshot.clock_day,
            0,
            RuntimeLimits::default(),
            &snapshot.artifacts,
        )?;
        let (parent, name) = match selected {
            Some(selected) => selected.checked_parts()?,
            None => {
                let (parent, name) = Self::location(path)?;
                (Arc::new(parent), name)
            }
        };
        let root = parent.create_child(&name)?;
        let store = Self {
            parent,
            root: Arc::new(root),
            name,
            upgrade_requires_reopen: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            validation_cache: Arc::new(Mutex::new(ValidationCache::default())),
        };
        let _lock = store.root.lock()?;
        store.require_unactivated()?;
        before_activate(&store)?;
        store.pinned()?;
        if let Some(registry) = owned_registry {
            store.save_after_validated_snapshot(snapshot, registry, #[cfg(test)] None)?;
        } else {
            store.save(snapshot, false, #[cfg(test)] None)?;
        }
        Ok(store)
    }

    fn require_unactivated(&self) -> Result<()> {
        match self.root.read("CURRENT", MAX_STORE_BYTES) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
            Ok(_) => Err(StoreError::Conflict(
                "destination already contains a project; choose a new location".into(),
            )),
        }
    }

    /// Store bounded canonical JSON in the fixed immutable extension namespace.
    /// This is content storage only: the intention layer validates the object
    /// type, references and provenance; CURRENT remains activation authority.
    pub fn stage_extension(&self, bytes: &[u8]) -> Result<Digest> {
        if self
            .upgrade_requires_reopen
            .load(std::sync::atomic::Ordering::Acquire)
        {
            return Err(StoreError::RestartRequired.into());
        }
        self.pinned()?;
        match self.root.read("CURRENT", 16 * 1024) {
            Ok(_) => {
                self.load()?;
            }
            // Fresh recovery may stage until its activation inputs are sealed.
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                self.require_unsealed_upgrade()?;
            }
            Err(e) => return Err(e.into()),
        }
        let digest = Self::extension_digest(bytes)?;
        let name = format!("extension-{}.json", digest.as_str());
        match self.root.publish(&name, bytes, false) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                if self.root.read_and_sync(&name, MAX_INTENTION_OBJECT_BYTES)? != bytes {
                    return Err(StoreError::Corrupt(
                        "immutable intention object collision".into(),
                    ));
                }
                // A previous or concurrent publisher may have renamed the
                // object without completing its directory sync yet.
                self.root.sync()?;
            }
            Err(e) => return Err(e.into()),
        }
        self.pinned()?;
        Ok(digest)
    }

    /// Read exactly the requested bounded, canonical, content-addressed object.
    pub fn read_extension(&self, digest: &Digest) -> Result<Vec<u8>> {
        self.pinned()?;
        let bytes = self.root.read(
            &format!("extension-{}.json", digest.as_str()),
            MAX_INTENTION_OBJECT_BYTES,
        )?;
        if Self::extension_digest(&bytes)? != *digest {
            return Err(StoreError::Corrupt(
                "intention object checksum mismatch".into(),
            ));
        }
        self.pinned()?;
        Ok(bytes)
    }

    fn extension_digest(bytes: &[u8]) -> Result<Digest> {
        if bytes.len() > MAX_INTENTION_OBJECT_BYTES {
            return Err(StoreError::Invalid(
                "intention object exceeds the byte limit".into(),
            ));
        }
        let value: serde_json::Value = json::parse(bytes)?;
        if canonical_bytes(&value)? != bytes {
            return Err(StoreError::Corrupt(
                "intention object is not canonical JSON".into(),
            ));
        }
        // Canonical equality makes this exactly bytes_digest(Evidence, bytes),
        // matching the typed intention object's canonical identity.
        Ok(canonical_digest(IdentityDomain::Evidence, &value)?)
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let (parent, name) = Self::location(path.as_ref())?;
        let root = parent.child(&name)?;
        Ok(Self {
            parent: Arc::new(parent),
            root: Arc::new(root),
            name,
            upgrade_requires_reopen: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            validation_cache: Arc::new(Mutex::new(ValidationCache::default())),
        })
    }
    fn pinned(&self) -> Result<()> {
        if !self.root.same(&self.parent.child(&self.name)?)? {
            return Err(StoreError::Conflict(
                "project directory was replaced; reopen the chosen location".into(),
            ));
        }
        Ok(())
    }
    pub fn load(&self) -> Result<ProjectSnapshot> {
        let result = self.load_current().and_then(|snapshot| {
            self.require_upgrade_complete(&snapshot)?;
            Ok(snapshot)
        });
        if result.is_err() {
            self.clear_validation_cache();
        }
        result
    }
    #[cfg(test)]
    pub(crate) fn load_with_allocation_context(
        &self,
        allocations: &mut AllocationContext,
    ) -> Result<ProjectSnapshot> {
        self.load_with_decode_contexts(allocations, &mut AllocationContext::new())
    }
    #[cfg(test)]
    pub(crate) fn load_with_decode_contexts(&self, allocations: &mut AllocationContext,
        json_allocations: &mut AllocationContext) -> Result<ProjectSnapshot> {
        self.load_with_owner_allocation_contexts(allocations, json_allocations, &mut AllocationContext::new())
    }
    #[cfg(test)]
    pub(crate) fn load_with_owner_allocation_contexts(&self,
        allocations: &mut AllocationContext, json_allocations: &mut AllocationContext,
        owner_allocations: &mut AllocationContext) -> Result<ProjectSnapshot> {
        self.load_with_heterogeneous_allocation_contexts(allocations, json_allocations,
            owner_allocations, &mut AllocationContext::new())
    }

    #[cfg(test)]
    pub(crate) fn load_with_heterogeneous_allocation_contexts(&self,
        allocations: &mut AllocationContext, json_allocations: &mut AllocationContext,
        owner_allocations: &mut AllocationContext,
        heterogeneous_allocations: &mut AllocationContext) -> Result<ProjectSnapshot> {
        self.load_with_registry_allocation_contexts(allocations, json_allocations, owner_allocations,
            heterogeneous_allocations, &mut AllocationContext::new())
    }
    #[cfg(test)]
    pub(crate) fn load_with_registry_allocation_contexts(&self,
        allocations: &mut AllocationContext, json_allocations: &mut AllocationContext,
        owner_allocations: &mut AllocationContext, heterogeneous_allocations: &mut AllocationContext,
        registry_allocations: &mut AllocationContext) -> Result<ProjectSnapshot> {
        self.load_with_recipe_allocation_contexts(allocations,json_allocations,owner_allocations,heterogeneous_allocations,registry_allocations,&mut AllocationContext::new())
    }
    #[cfg(test)]
    pub(crate) fn load_with_recipe_allocation_contexts(&self,
        allocations:&mut AllocationContext,json_allocations:&mut AllocationContext,
        owner_allocations:&mut AllocationContext,heterogeneous_allocations:&mut AllocationContext,
        registry_allocations:&mut AllocationContext,recipe_allocations:&mut AllocationContext)->Result<ProjectSnapshot>{
        self.load_with_initialization_allocation_contexts(allocations,json_allocations,owner_allocations,heterogeneous_allocations,registry_allocations,recipe_allocations,&mut AllocationContext::new())
    }
    #[cfg(test)]
    pub(crate) fn load_with_initialization_allocation_contexts(&self,
        allocations:&mut AllocationContext,json_allocations:&mut AllocationContext,
        owner_allocations:&mut AllocationContext,heterogeneous_allocations:&mut AllocationContext,
        registry_allocations:&mut AllocationContext,recipe_allocations:&mut AllocationContext,initialization_allocations:&mut AllocationContext)->Result<ProjectSnapshot>{
        self.load_with_epoch_allocation_contexts(allocations,json_allocations,owner_allocations,heterogeneous_allocations,registry_allocations,recipe_allocations,initialization_allocations,&mut AllocationContext::new())
    }
    #[cfg(test)]
    pub(crate) fn load_with_epoch_allocation_contexts(&self,
        allocations:&mut AllocationContext,json_allocations:&mut AllocationContext,
        owner_allocations:&mut AllocationContext,heterogeneous_allocations:&mut AllocationContext,
        registry_allocations:&mut AllocationContext,recipe_allocations:&mut AllocationContext,initialization_allocations:&mut AllocationContext,epoch_allocations:&mut AllocationContext)->Result<ProjectSnapshot>{
        self.load_with_manifest_allocation_contexts(allocations,json_allocations,owner_allocations,heterogeneous_allocations,registry_allocations,recipe_allocations,initialization_allocations,epoch_allocations,&mut AllocationContext::new())
    }
    #[cfg(test)]
    pub(crate) fn load_with_manifest_allocation_contexts(&self,
        allocations:&mut AllocationContext,json_allocations:&mut AllocationContext,
        owner_allocations:&mut AllocationContext,heterogeneous_allocations:&mut AllocationContext,
        registry_allocations:&mut AllocationContext,recipe_allocations:&mut AllocationContext,initialization_allocations:&mut AllocationContext,epoch_allocations:&mut AllocationContext,manifest_allocations:&mut AllocationContext)->Result<ProjectSnapshot>{
        let result = self
            .load_current_with_archive_allocations(false, allocations, json_allocations,
                owner_allocations, heterogeneous_allocations, registry_allocations, recipe_allocations, initialization_allocations, epoch_allocations, manifest_allocations, |_, _| Ok(()),
                |snapshot, ()| snapshot)
            .and_then(|snapshot| {
                self.require_upgrade_complete(&snapshot)?;
                Ok(snapshot)
            });
        if result.is_err() {
            self.clear_validation_cache();
        }
        result
    }
    #[cfg(test)]
    pub(crate) fn assert_returned_snapshot_owner_move_for_test(
        load: impl FnOnce() -> Result<ProjectSnapshot>,
    ) -> Result<ProjectSnapshot> {
        Self::observe_returned_snapshot_owner_move_for_test(load, |snapshot| snapshot)
    }

    #[cfg(test)]
    fn observe_returned_snapshot_owner_move_for_test<T, E>(
        load: impl FnOnce() -> std::result::Result<T, E>,
        snapshot_of: impl FnOnce(&T) -> &ProjectSnapshot,
    ) -> std::result::Result<T, E> {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) { SNAPSHOT_OWNER_MOVE_TEST.with(|state| state.set(None)); }
        }
        SNAPSHOT_OWNER_MOVE_TEST.with(|state| {
            assert!(state.get().is_none(), "nested owner observation");
            state.set(Some(None));
        });
        let _reset = Reset;
        let returned = load()?;
        let before = SNAPSHOT_OWNER_MOVE_TEST.with(|state| state.get().flatten()).unwrap();
        assert!(before == SnapshotOwnerMoveTest::of(snapshot_of(&returned)), "validated owner was not moved");
        Ok(returned)
    }

    #[cfg(test)]
    pub(crate) fn assert_returned_snapshot_pair_owner_move_for_test<E>(
        load: impl FnOnce() -> std::result::Result<(ProjectSnapshot, Option<scope::ValidatedOwnedSnapshot>), E>,
    ) -> std::result::Result<(ProjectSnapshot, Option<scope::ValidatedOwnedSnapshot>), E> {
        let pair = Self::observe_returned_snapshot_owner_move_for_test(load, |pair| &pair.0)?;
        if let Some(retained) = &pair.1 {
            let returned_owner = SnapshotOwnerMoveTest::of(&pair.0);
            let retained_owner = SnapshotOwnerMoveTest::of(retained.snapshot());
            assert!(returned_owner.magic != retained_owner.magic
                && returned_owner.programs != retained_owner.programs,
                "retained validated pair must own its independent snapshot");
            assert!(retained.belongs_to(&pair.0));
        }
        Ok(pair)
    }

    #[cfg(test)]
    pub(crate) fn assert_snapshot_load_ownership_routes_for_test(&self, expected: &ProjectSnapshot) {
        // The ordinary cold and warm paths actually return their parsed heap
        // owners, even when the authenticated registry is reused.
        let initial = self.validation_cache_stats();
        assert_eq!(Self::assert_returned_snapshot_owner_move_for_test(|| self.load()).unwrap(), *expected);
        let cold = self.validation_cache_stats();
        assert_eq!(cold, (initial.0, initial.1 + 1));
        assert_eq!(Self::assert_returned_snapshot_owner_move_for_test(|| self.load()).unwrap(), *expected);
        let warm = self.validation_cache_stats();
        assert_eq!(warm, (cold.0 + 1, cold.1));
        {
            let lock = self.root.lock().unwrap();
            let current = Self::assert_returned_snapshot_owner_move_for_test(|| {
                let (current, proof) = self.load_locked_current(&lock)?;
                let checked = self.locked_current(&lock, &current, proof).unwrap();
                assert!(checked.matches(self, expected)?);
                drop(checked);
                Ok(current)
            }).unwrap();
            assert_eq!(current, *expected);
        }
        self.with_verified_snapshot(|snapshot, archive| {
            assert_eq!(snapshot, expected);
            assert!(archive.unwrap().belongs_to(snapshot));
            Ok::<_, StoreError>(())
        }).unwrap();
        let refused = self.with_verified_snapshot(|snapshot, archive| {
            assert_eq!(snapshot, expected);
            assert!(archive.unwrap().belongs_to(snapshot));
            Err::<(), _>(StoreError::Conflict("owner move callback refusal control".into()))
        });
        assert!(matches!(refused, Err(StoreError::Conflict(ref message))
            if message == "owner move callback refusal control"));
        assert!(self.validation_cache_guard().verified.is_none());
        let before_retry = self.validation_cache_stats();
        assert_eq!(Self::assert_returned_snapshot_owner_move_for_test(|| self.load()).unwrap(), *expected);
        assert_eq!(self.validation_cache_stats(), (before_retry.0, before_retry.1 + 1));
        eprintln!("SNAPSHOT_OWNER_MOVE ordinary_cold=true ordinary_warm=true locked=true archive_borrow=true callback_refusal_retry=true");
    }

    fn load_current(&self) -> Result<ProjectSnapshot> {
        self.load_current_with_archive(false, |_, _| Ok(()), |snapshot, ()| snapshot)
    }
    pub(crate) fn load_with_retained_snapshot(
        &self,
    ) -> Result<(ProjectSnapshot, Option<scope::ValidatedOwnedSnapshot>)> {
        let result = self.load_current_with_archive(true, |snapshot, archive| {
            self.require_upgrade_complete(snapshot)?;
            // Keep minting the validated pair while its original borrowed
            // archive is live. Only the separate caller-owned DTO is moved.
            Ok(archive.map(|archive| archive.retain_snapshot()))
        }, |snapshot, retained| (snapshot, retained));
        if result.is_err() {
            self.clear_validation_cache();
        }
        result
    }
    pub(crate) fn with_verified_snapshot<T, E>(
        &self,
        consume: impl FnOnce(
            &ProjectSnapshot,
            Option<&scope::ValidatedOwnedArchive<'_>>,
        ) -> std::result::Result<T, E>,
    ) -> std::result::Result<T, E>
    where
        E: From<StoreError>,
    {
        let result = self.load_current_with_archive(true, |snapshot, archive| {
            self.require_upgrade_complete(snapshot)?;
            consume(snapshot, archive)
        }, |_, value| value);
        if result.is_err() {
            self.clear_validation_cache();
        }
        result
    }
    fn load_current_with_archive<T, U, E>(
        &self,
        include_archive: bool,
        consume: impl FnOnce(
            &ProjectSnapshot,
            Option<&scope::ValidatedOwnedArchive<'_>>,
        ) -> std::result::Result<T, E>,
        finish: impl FnOnce(ProjectSnapshot, T) -> U,
    ) -> std::result::Result<U, E>
    where
        E: From<StoreError>,
    {
        let mut allocations = AllocationContext::new();
        self.load_current_with_archive_allocations(include_archive, &mut allocations,
            &mut AllocationContext::new(), &mut AllocationContext::new(), &mut AllocationContext::new(), &mut AllocationContext::new(), &mut AllocationContext::new(), &mut AllocationContext::new(), &mut AllocationContext::new(), &mut AllocationContext::new(), consume, finish)
    }
    fn load_current_with_archive_allocations<T, U, E>(
        &self,
        include_archive: bool,
        allocations: &mut AllocationContext,
        json_allocations: &mut AllocationContext,
        owner_allocations: &mut AllocationContext,
        heterogeneous_allocations: &mut AllocationContext,
        registry_allocations: &mut AllocationContext,
        recipe_allocations: &mut AllocationContext,
        initialization_allocations: &mut AllocationContext,
        epoch_allocations: &mut AllocationContext,
        manifest_allocations: &mut AllocationContext,
        consume: impl FnOnce(
            &ProjectSnapshot,
            Option<&scope::ValidatedOwnedArchive<'_>>,
        ) -> std::result::Result<T, E>,
        finish: impl FnOnce(ProjectSnapshot, T) -> U,
    ) -> std::result::Result<U, E>
    where
        E: From<StoreError>,
    {
        let (pointer, bytes) = self.read_current_input(allocations)?;
        self.finish_current_input(pointer, bytes, include_archive, allocations, json_allocations,
            owner_allocations, heterogeneous_allocations, registry_allocations, recipe_allocations, initialization_allocations, epoch_allocations, manifest_allocations, None, consume, finish)
    }

    fn read_current_input(&self, allocations: &mut AllocationContext) -> Result<(Pointer, Vec<u8>)> {
        if self
            .upgrade_requires_reopen
            .load(std::sync::atomic::Ordering::Acquire)
        {
            return Err(StoreError::RestartRequired.into());
        }
        self.pinned()?;
        let pointer_bytes = self.root.read("CURRENT", 16 * 1024).map_err(StoreError::from)?;
        let pointer = pointer_codec::decode_pointer(&pointer_bytes, allocations)
            .map_err(StoreError::from)?;
        if pointer.magic != MAGIC {
            return Err(StoreError::Corrupt("not a generated-tool project".into()).into());
        }
        if matches!(pointer.version, 1 | 2) {
            return Err(StoreError::UpgradeRequired.into());
        }
        if pointer.version != FORMAT {
            return Err(StoreError::UnsupportedFormat(pointer.version).into());
        }
        let bytes = self.root.read_snapshot(
            &format!("object-{}.json", pointer.object.as_str()),
            MAX_STORE_BYTES,
            |bytes, len| crate::product_alloc::try_reserve(
                bytes, len, allocations, AllocationSite::Bytes,
            ).map_err(StoreError::from),
        )?;
        Ok((pointer, bytes))
    }

    fn finish_current_input<T, U, E>(
        &self, pointer: Pointer, bytes: Vec<u8>, include_archive: bool,
        allocations: &mut AllocationContext, json_allocations: &mut AllocationContext,
        owner_allocations: &mut AllocationContext,
        heterogeneous_allocations: &mut AllocationContext,
        registry_allocations: &mut AllocationContext,
        recipe_allocations: &mut AllocationContext,
        initialization_allocations: &mut AllocationContext,
        epoch_allocations: &mut AllocationContext,
        manifest_allocations: &mut AllocationContext,
        mut locked_proof: Option<&mut Option<(Pointer, u64)>>,
        consume: impl FnOnce(
            &ProjectSnapshot, Option<&scope::ValidatedOwnedArchive<'_>>,
        ) -> std::result::Result<T, E>,
        finish: impl FnOnce(ProjectSnapshot, T) -> U,
    ) -> std::result::Result<U, E> where E: From<StoreError> {
        let snapshot = json::parse_snapshot_with_allocations(&bytes, json_allocations)?;
        if canonical_digest(IdentityDomain::Data, &snapshot).map_err(StoreError::from)? != pointer.object {
            return Err(StoreError::Corrupt(
                "snapshot checksum mismatch; use a verified checkpoint".into(),
            ).into());
        }
        if snapshot.revision != pointer.revision || snapshot.data.project_id != pointer.project_id {
            return Err(StoreError::Corrupt(
                "pointer does not match snapshot".into(),
            ).into());
        }
        self.pinned()?;
        let runtime = LocalRuntime::default();
        let identity = Self::validation_identity(&snapshot);
        let (reused, cached_registry) = {
            let mut cache = self.validation_cache_guard();
            let reused = cache.verified.as_ref().is_some_and(|checked| {
                checked.pointer == pointer && checked.bytes == bytes && checked.identity == identity
            });
            let registry = if reused {
                cache.verified.as_ref().and_then(|checked| checked.owned_registry.clone())
            } else {
                None
            };
            if reused {
                if let Some(proof) = locked_proof.as_deref_mut() {
                    *proof = cache.generation.map(|generation| (pointer.clone(), generation));
                }
                #[cfg(test)]
                {
                    cache.hits += 1;
                }
            } else {
                cache.verified = None;
                #[cfg(test)]
                {
                    cache.validations += 1;
                }
            }
            (reused, registry)
        };
        let archive = if !reused {
            // Only these pure checks are reusable. The complete object was
            // freshly read, strictly parsed and hashed above on every load.
            // The owned registry is retained only with the exact immutable
            // pointer, bytes and verifier identity below. Referenced intention
            // objects are still independently read by archive admission.
            snapshot.validate_container()?;
            let archive = scope::verify_snapshot_with_registry_allocations(&snapshot, allocations,
                owner_allocations, heterogeneous_allocations, registry_allocations, recipe_allocations, initialization_allocations, epoch_allocations, manifest_allocations)?;
            let owned_registry = archive.as_ref().map(|archive| archive.registry());
            runtime.start(
                snapshot.program()?,
                &snapshot.data,
                &snapshot.session,
                snapshot.clock_day,
                0,
                identity.limits.clone(),
            ).map_err(StoreError::from)?;
            self.pinned()?;
            {
                let mut cache = self.validation_cache_guard();
                let proof_pointer = locked_proof.as_ref().map(|_| pointer.clone());
                cache.install(ValidatedSnapshot { pointer, bytes, identity, owned_registry });
                if let Some(proof) = locked_proof {
                    *proof = proof_pointer.zip(cache.generation);
                }
            }
            if include_archive { archive } else { None }
        } else if include_archive {
            // The cache token matches this freshly read pointer, bytes and
            // verifier identity. Its scoped registry is snapshot-digest-bound.
            if let Some(registry) = cached_registry {
                Some(scope::validated_archive(&snapshot, registry))
            } else {
                scope::verify_snapshot_with_archive(&snapshot)?
            }
        } else {
            None
        };
        // The archive is bound to this exact borrowed snapshot. Complete
        // the validated callback before releasing it and moving the sole DTO
        // owner; an error never reaches the nonfallible finishing closure.
        let value = consume(&snapshot, archive.as_ref())?;
        drop(archive);
        #[cfg(test)]
        SnapshotOwnerMoveTest::record(&snapshot);
        Ok(finish(snapshot, value))
    }
    fn save(
        &self,
        snapshot: &ProjectSnapshot,
        replace_current: bool,
        #[cfg(test)] fault: Option<FaultPoint>,
    ) -> Result<()> {
        self.save_with_checkpoint(snapshot, replace_current, || Ok(()), #[cfg(test)] fault)
    }
    // Only the transition writer supplies a live guard. The ordinary save
    // wrapper retains its exact validation/publication/error order.
    fn save_with_checkpoint(
        &self,
        snapshot: &ProjectSnapshot,
        replace_current: bool,
        checkpoint: impl FnOnce() -> Result<()>,
        #[cfg(test)] fault: Option<FaultPoint>,
    ) -> Result<()> {
        self.save_with_checkpoint_mode(snapshot, replace_current, checkpoint, false, None, #[cfg(test)] fault)
    }
    fn save_after_applied_transition(
        &self,
        snapshot: &ProjectSnapshot,
        owned_registry: Option<scope::ValidatedOwnedRegistry>,
        #[cfg(test)] fault: Option<FaultPoint>,
    ) -> Result<()> {
        self.save_with_checkpoint_mode(snapshot, true, || Ok(()), true, owned_registry, #[cfg(test)] fault)
    }
    fn save_after_applied_transition_with_checkpoint(
        &self,
        snapshot: &ProjectSnapshot,
        owned_registry: Option<scope::ValidatedOwnedRegistry>,
        checkpoint: impl FnOnce() -> Result<()>,
        #[cfg(test)] fault: Option<FaultPoint>,
    ) -> Result<()> {
        let applied_transition_verified = owned_registry.is_some();
        self.save_with_checkpoint_mode(
            snapshot,
            true,
            checkpoint,
            applied_transition_verified,
            owned_registry,
            #[cfg(test)]
            fault,
        )
    }
    fn save_after_validated_snapshot(
        &self,
        snapshot: &ProjectSnapshot,
        owned_registry: scope::ValidatedOwnedRegistry,
        #[cfg(test)] fault: Option<FaultPoint>,
    ) -> Result<()> {
        self.save_with_checkpoint_mode(
            snapshot,
            false,
            || Ok(()),
            true,
            Some(owned_registry),
            #[cfg(test)] fault,
        )
    }
    fn save_with_checkpoint_mode(
        &self,
        snapshot: &ProjectSnapshot,
        replace_current: bool,
        checkpoint: impl FnOnce() -> Result<()>,
        applied_transition_verified: bool,
        owned_registry: Option<scope::ValidatedOwnedRegistry>,
        #[cfg(test)] fault: Option<FaultPoint>,
    ) -> Result<()> {
        let mut allocations = AllocationContext::new();
        self.save_with_checkpoint_mode_allocations(
            snapshot,
            replace_current,
            checkpoint,
            applied_transition_verified,
            owned_registry,
            &mut allocations,
            #[cfg(test)]
            fault,
        )
    }
    #[cfg(test)]
    pub(crate) fn save_with_allocation_context(
        &self,
        snapshot: &ProjectSnapshot,
        allocations: &mut AllocationContext,
    ) -> Result<()> {
        self.save_with_checkpoint_mode_allocations(
            snapshot,
            true,
            || Ok(()),
            false,
            None,
            allocations,
            None,
        )
    }
    fn save_with_checkpoint_mode_allocations(
        &self,
        snapshot: &ProjectSnapshot,
        replace_current: bool,
        checkpoint: impl FnOnce() -> Result<()>,
        applied_transition_verified: bool,
        owned_registry: Option<scope::ValidatedOwnedRegistry>,
        allocations: &mut AllocationContext,
        #[cfg(test)] fault: Option<FaultPoint>,
    ) -> Result<()> {
        self.clear_validation_cache();
        self.pinned()?;
        if !replace_current {
            self.require_unactivated()?;
        }
        if applied_transition_verified {
            snapshot.validate_container()?;
        } else {
            snapshot.validate()?;
        }
        let bytes = canonical_bytes(snapshot)?;
        if bytes.len() > MAX_STORE_BYTES {
            return Err(StoreError::Invalid(
                "project snapshot byte limit reached; current work was preserved".into(),
            ));
        }
        let object = canonical_digest(IdentityDomain::Data, snapshot)?;
        let name = format!("object-{}.json", object.as_str());
        match self.root.publish(&name, &bytes, false) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                if self.root.read_and_sync(&name, MAX_STORE_BYTES)? != bytes {
                    return Err(StoreError::Corrupt("immutable snapshot collision".into()));
                }
            }
            Err(e) => return Err(e.into()),
        }
        #[cfg(test)]
        if fault == Some(FaultPoint::AfterObject) {
            return Err(StoreError::Interrupted(FaultPoint::AfterObject));
        }
        self.pinned()?;
        let pointer = Pointer {
            magic: try_copy_str(MAGIC, allocations, AllocationSite::String)?,
            version: FORMAT,
            project_id: try_copy_str(
                &snapshot.data.project_id,
                allocations,
                AllocationSite::String,
            )?,
            revision: snapshot.revision,
            object,
        };
        #[cfg(test)]
        if fault == Some(FaultPoint::BeforePointer) {
            return Err(StoreError::Interrupted(FaultPoint::BeforePointer));
        }
        // The preflight avoids staging into a known competing project; only
        // atomic no-clobber publication closes a subsequent activation race.
        let pointer_bytes = pointer_codec::encode_pointer(&pointer, allocations)
            .map_err(StoreError::from)?;
        self.root.publish_with_checkpoint(
            "CURRENT",
            &pointer_bytes,
            replace_current,
            checkpoint,
        )?;
        #[cfg(test)]
        if fault == Some(FaultPoint::AfterPointer) {
            return Err(StoreError::Interrupted(FaultPoint::AfterPointer));
        }
        if applied_transition_verified {
            self.validation_cache_guard().install(ValidatedSnapshot {
                pointer,
                bytes,
                identity: Self::validation_identity(snapshot),
                owned_registry,
            });
        }
        Ok(())
    }
    pub fn apply(
        &self,
        expected_revision: u64,
        operation: &str,
        input: &SemanticInput,
        limits: RuntimeLimits,
    ) -> Result<ProjectSnapshot> {
        self.apply_inner(
            expected_revision,
            operation,
            input,
            limits,
            &mut AllocationContext::new(),
            &mut AllocationContext::new(),
            &mut AllocationContext::new(),
            &mut AllocationContext::new(),
            &mut AllocationContext::new(),
            #[cfg(test)]
            None,
        )
    }
    #[cfg(test)]
    pub fn apply_with_fault(
        &self,
        expected_revision: u64,
        operation: &str,
        input: &SemanticInput,
        limits: RuntimeLimits,
        fault: FaultPoint,
    ) -> Result<ProjectSnapshot> {
        self.apply_inner(expected_revision, operation, input, limits, &mut AllocationContext::new(), &mut AllocationContext::new(), &mut AllocationContext::new(), &mut AllocationContext::new(),&mut AllocationContext::new(),Some(fault))
    }
    #[cfg(test)]
    pub(crate) fn apply_with_registry_allocations_for_test(
        &self, expected_revision:u64, operation:&str, input:&SemanticInput, limits:RuntimeLimits,
        registry_allocations:&mut AllocationContext,
    )->Result<ProjectSnapshot>{
        self.apply_inner(expected_revision,operation,input,limits,registry_allocations,&mut AllocationContext::new(),&mut AllocationContext::new(),&mut AllocationContext::new(),&mut AllocationContext::new(),None)
    }
    #[cfg(test)]
    pub(crate) fn apply_with_recipe_allocations_for_test(
        &self, expected_revision:u64, operation:&str, input:&SemanticInput, limits:RuntimeLimits,
        registry_allocations:&mut AllocationContext,recipe_allocations:&mut AllocationContext,
    )->Result<ProjectSnapshot>{
        self.apply_inner(expected_revision,operation,input,limits,registry_allocations,recipe_allocations,&mut AllocationContext::new(),&mut AllocationContext::new(),&mut AllocationContext::new(),None)
    }
    #[cfg(test)]
    pub(crate) fn apply_with_initialization_allocations_for_test(
        &self, expected_revision:u64, operation:&str, input:&SemanticInput, limits:RuntimeLimits,
        registry_allocations:&mut AllocationContext,recipe_allocations:&mut AllocationContext,initialization_allocations:&mut AllocationContext,
    )->Result<ProjectSnapshot>{
        self.apply_inner(expected_revision,operation,input,limits,registry_allocations,recipe_allocations,initialization_allocations,&mut AllocationContext::new(),&mut AllocationContext::new(),None)
    }
    #[cfg(test)]
    pub(crate) fn apply_with_epoch_allocations_for_test(
        &self, expected_revision:u64, operation:&str, input:&SemanticInput, limits:RuntimeLimits,
        registry_allocations:&mut AllocationContext,recipe_allocations:&mut AllocationContext,initialization_allocations:&mut AllocationContext,epoch_allocations:&mut AllocationContext,
    )->Result<ProjectSnapshot>{
        self.apply_inner(expected_revision,operation,input,limits,registry_allocations,recipe_allocations,initialization_allocations,epoch_allocations,&mut AllocationContext::new(),None)
    }
    #[cfg(test)]
    pub(crate) fn apply_with_manifest_allocations_for_test(
        &self, expected_revision:u64, operation:&str, input:&SemanticInput, limits:RuntimeLimits,
        registry_allocations:&mut AllocationContext,recipe_allocations:&mut AllocationContext,initialization_allocations:&mut AllocationContext,epoch_allocations:&mut AllocationContext,manifest_allocations:&mut AllocationContext,
    )->Result<ProjectSnapshot>{
        self.apply_inner(expected_revision,operation,input,limits,registry_allocations,recipe_allocations,initialization_allocations,epoch_allocations,manifest_allocations,None)
    }
    fn apply_inner(
        &self,
        expected_revision: u64,
        operation: &str,
        input: &SemanticInput,
        limits: RuntimeLimits,
        registry_allocations:&mut AllocationContext,
        recipe_allocations:&mut AllocationContext,
        initialization_allocations:&mut AllocationContext,
        epoch_allocations:&mut AllocationContext,
        manifest_allocations:&mut AllocationContext,
        #[cfg(test)] fault: Option<FaultPoint>,
    ) -> Result<ProjectSnapshot> {
        if !valid_id(operation) {
            return Err(StoreError::Invalid("invalid operation ID".into()));
        }
        validate_input_shape(input)?;
        limits.validate()?;
        let _lock = self.root.lock()?;
        let mut snapshot = self.load()?;
        let current_owned_registry = self.cached_owned_registry(&snapshot);
        let request = canonical_digest(IdentityDomain::Input, input)?;
        if let Some(receipt) = snapshot.operations.get(operation) {
            return if receipt.request == request {
                Ok(snapshot)
            } else {
                Err(StoreError::Conflict(
                    "operation ID was used for a different input".into(),
                ))
            };
        }
        if snapshot.revision != expected_revision {
            return Err(StoreError::Conflict(
                "project changed; reload before applying this input".into(),
            ));
        }
        let before = snapshot.clone();
        let runtime = LocalRuntime::default();
        let mut run = runtime.resume(
            snapshot.program()?,
            &snapshot.data,
            &snapshot.session,
            snapshot.clock_day,
            0,
            limits,
            &snapshot.artifacts,
        )?;
        let step = runtime.apply(&mut run, input, operation)?;
        snapshot.data = runtime.data(&run).clone();
        snapshot.session = runtime.session(&run).clone();
        snapshot.clock_day = run.clock_day();
        snapshot.artifacts = run.artifacts().to_vec();
        snapshot.revision = snapshot
            .revision
            .checked_add(1)
            .ok_or_else(|| StoreError::Invalid("project revision overflow".into()))?;
        snapshot.operations.insert(
            operation.into(),
            OperationReceipt {
                operation: operation.into(),
                request,
                revision: snapshot.revision,
                trace_digest: None,
            },
        );
        let stored_request = &snapshot.operations.get(operation)
            .ok_or_else(|| StoreError::Corrupt("applied operation receipt missing".into()))?
            .request;
        let owned_registry = scope::verify_transition_after_apply(
            &before,
            &snapshot,
            operation,
            &step,
            stored_request,
            current_owned_registry.as_ref(),
            registry_allocations,
            recipe_allocations,
            initialization_allocations,
            epoch_allocations,
            manifest_allocations,
        )?;
        self.save_after_applied_transition(
            &snapshot,
            owned_registry,
            #[cfg(test)]
            fault,
        )?;
        Ok(snapshot)
    }
    /// Convenience rehearsal for an explicit whole-program switch. Scoped
    /// changes need the controller's own plan and executable implementation.
    pub fn prepare_switch(&self, target: &CapturedProgram, id: &str) -> Result<PreparedAdoption> {
        let snapshot = self.load()?;
        scope::reject_unmanaged_target(&snapshot, target)?;
        let compatibility =
            LocalRuntime::default().compatibility_at(target, &snapshot.data, snapshot.clock_day)?;
        if compatibility.state != CompatibilityState::Compatible {
            return Err(StoreError::Incompatible(compatibility));
        }
        let plan = AdoptionPlan {
            version: CONTRACT_VERSION,
            id: id.into(),
            project_id: snapshot.data.project_id.clone(),
            expected_generation: snapshot.data.generation,
            expected_data: snapshot.data.identity()?,
            expected_decisions: snapshot.decisions.identity()?,
            expected_session: snapshot.session.identity()?,
            current_source: snapshot.program()?.binding.clone(),
            target: target.artifact.clone(),
            scope: DecisionScope {
                operations: target
                    .program
                    .actions
                    .iter()
                    .map(|a| a.id.clone())
                    .collect(),
                population: Population::All,
                conditions: Values::new(),
                excluded_records: vec![],
                unknowns: vec![],
            },
            compatibility,
            required_decisions: snapshot
                .decisions
                .decisions
                .iter()
                .filter(|d| d.status == DecisionStatus::Active)
                .map(|d| d.id.clone())
                .collect(),
            checks: vec![],
            evidence: vec![],
            retire_decisions: vec![],
        };
        self.prepare_adoption(plan, target)
    }
    pub fn prepare_adoption(
        &self,
        plan: AdoptionPlan,
        target: &CapturedProgram,
    ) -> Result<PreparedAdoption> {
        let current = self.load()?;
        scope::reject_unmanaged_target(&current, target)?;
        self.check_plan(&current, &plan, target)?;
        Ok(PreparedAdoption {
            plan,
            expected_revision: current.revision,
            target: revision(target)?,
        })
    }
    pub fn prepare_recovery(
        &self,
        recovery: &RecoveryPlan,
        target: &CapturedProgram,
    ) -> Result<PreparedAdoption> {
        recovery.validate()?;
        let current = self.load()?;
        if recovery.preserve_current_data != current.data.identity()?
            || recovery.preserve_current_events
                != canonical_digest(IdentityDomain::Data, &current.data.events)?
        {
            return Err(StoreError::Conflict(
                "recovery must preserve the current records and events".into(),
            ));
        }
        for id in &recovery.withdraw_decisions {
            if !current.decisions.decisions.iter().any(|d| &d.id == id) {
                return Err(StoreError::Invalid("unknown decision to withdraw".into()));
            }
        }
        self.prepare_adoption(recovery.adoption.clone(), target)
    }
    fn check_plan(
        &self,
        current: &ProjectSnapshot,
        plan: &AdoptionPlan,
        target: &CapturedProgram,
    ) -> Result<()> {
        plan.validate()?;
        target.validate()?;
        if plan.target != target.artifact
            || plan.current_source != current.program()?.binding
            || plan.expected_data != current.data.identity()?
            || plan.expected_generation != current.data.generation
            || plan.expected_decisions != current.decisions.identity()?
            || plan.expected_session != current.session.identity()?
            || plan.project_id != current.data.project_id
        {
            return Err(StoreError::Conflict(
                "adoption rehearsal is stale or targets different source/data".into(),
            ));
        }
        let report =
            LocalRuntime::default().compatibility_at(target, &current.data, current.clock_day)?;
        if report != plan.compatibility || report.state != CompatibilityState::Compatible {
            return Err(StoreError::Incompatible(report));
        }
        Ok(())
    }
    /// No active intentions may be silently skipped. The decision controller
    /// uses adopt_verified to independently rerun them while holding this save's
    /// exact current state. Imported check records alone never grant authority.
    pub fn adopt(
        &self,
        expected_revision: u64,
        prepared: &PreparedAdoption,
        target: &CapturedProgram,
        decisions: &DecisionGraph,
    ) -> Result<ProjectSnapshot> {
        self.adopt_verified(expected_revision,prepared,target,decisions,|current,target,next,plan| {
            if plan.scope.population!=Population::All || !plan.scope.conditions.is_empty() || !plan.scope.excluded_records.is_empty() || !plan.scope.unknowns.is_empty() || plan.scope.operations!=target.program.actions.iter().map(|a|a.id.clone()).collect() {return Err(StoreError::Invalid("scoped implementation needs independent controller verification".into()));}
            if current.decisions!=*next || current.decisions.decisions.iter().any(|d|d.status==DecisionStatus::Active) {return Err(StoreError::Invalid("active decisions require independent controller verification before adoption".into()));}Ok(())
        })
    }
    /// `verify` is trusted host code, not model output. It must execute active
    /// obligations and confirm scope/retirement against these exact arguments.
    pub fn adopt_verified<F>(
        &self,
        expected_revision: u64,
        prepared: &PreparedAdoption,
        target: &CapturedProgram,
        decisions: &DecisionGraph,
        verify: F,
    ) -> Result<ProjectSnapshot>
    where
        F: FnOnce(&ProjectSnapshot, &CapturedProgram, &DecisionGraph, &AdoptionPlan) -> Result<()>,
    {
        self.adopt_verified_inner(
            expected_revision,
            prepared,
            target,
            decisions,
            None,
            &BTreeMap::new(),
            verify,
        )
    }
    pub(crate) fn adopt_correspondence_verified<F>(
        &self,
        expected_revision: u64,
        prepared: &PreparedAdoption,
        target: &CapturedProgram,
        decisions: &DecisionGraph,
        correspondences: &BTreeMap<Digest, scope::ScopeCorrespondence>,
        verify: F,
    ) -> Result<ProjectSnapshot>
    where
        F: FnOnce(&ProjectSnapshot, &CapturedProgram, &DecisionGraph, &AdoptionPlan) -> Result<()>,
    {
        self.adopt_verified_inner(
            expected_revision,
            prepared,
            target,
            decisions,
            None,
            correspondences,
            verify,
        )
    }
    /// Retain replay authority for an experienced prospective implementation,
    /// while the ordinary decision commit keeps the exact current executable.
    pub fn adopt_rehearsal_verified<F>(
        &self,
        expected_revision: u64,
        prepared: &PreparedAdoption,
        target: &CapturedProgram,
        decisions: &DecisionGraph,
        rehearsal: &scope::PreparedScopedChange,
        recorded_decisions: &[Id],
        correspondences: &BTreeMap<Digest, scope::ScopeCorrespondence>,
        verify: F,
    ) -> Result<ProjectSnapshot>
    where
        F: FnOnce(&ProjectSnapshot, &CapturedProgram, &DecisionGraph, &AdoptionPlan) -> Result<()>,
    {
        self.adopt_rehearsals_verified(
            expected_revision,
            prepared,
            target,
            decisions,
            std::slice::from_ref(rehearsal),
            recorded_decisions,
            correspondences,
            verify,
        )
    }
    pub(crate) fn adopt_rehearsals_verified<F>(
        &self,
        expected_revision: u64,
        prepared: &PreparedAdoption,
        target: &CapturedProgram,
        decisions: &DecisionGraph,
        rehearsals: &[scope::PreparedScopedChange],
        recorded_decisions: &[Id],
        correspondences: &BTreeMap<Digest, scope::ScopeCorrespondence>,
        verify: F,
    ) -> Result<ProjectSnapshot>
    where
        F: FnOnce(&ProjectSnapshot, &CapturedProgram, &DecisionGraph, &AdoptionPlan) -> Result<()>,
    {
        self.adopt_verified_inner(
            expected_revision,
            prepared,
            target,
            decisions,
            Some((rehearsals, recorded_decisions)),
            correspondences,
            verify,
        )
    }
    fn adopt_verified_inner<F>(
        &self,
        expected_revision: u64,
        prepared: &PreparedAdoption,
        target: &CapturedProgram,
        decisions: &DecisionGraph,
        rehearsal: Option<(&[scope::PreparedScopedChange], &[Id])>,
        correspondences: &BTreeMap<Digest, scope::ScopeCorrespondence>,
        verify: F,
    ) -> Result<ProjectSnapshot>
    where
        F: FnOnce(&ProjectSnapshot, &CapturedProgram, &DecisionGraph, &AdoptionPlan) -> Result<()>,
    {
        let _lock = self.root.lock()?;
        let mut current = self.load()?;
        let request = if let Some((proof, ids)) = rehearsal {
            canonical_digest(
                IdentityDomain::Adoption,
                &(
                    "record-managed-rehearsal/1",
                    &prepared.plan,
                    target,
                    decisions,
                    scope::rehearsals_request(proof, ids)?,
                ),
            )?
        } else {
            canonical_digest(
                IdentityDomain::Adoption,
                &(&prepared.plan, target, decisions),
            )?
        };
        let request = if correspondences.is_empty() {
            request
        } else {
            canonical_digest(
                IdentityDomain::Adoption,
                &("scope-correspondence/1", &request, correspondences),
            )?
        };
        if let Some(receipt) = current.operations.get(&prepared.plan.id) {
            return if receipt.request == request {
                Ok(current)
            } else {
                Err(StoreError::Conflict(
                    "adoption ID belongs to another operation".into(),
                ))
            };
        }
        let state = current.scalar_scope()?;
        if rehearsal.is_some_and(|(proofs, _)| proofs.len() == 2)
            && correspondences
                .keys()
                .any(|id| state.correspondences.contains_key(id))
        {
            return Err(StoreError::Invalid(
                "paired recording must name only newly recorded correspondence proofs".into(),
            ));
        }
        if expected_revision != current.revision
            || prepared.expected_revision != current.revision
            || prepared.target != revision(target)?
        {
            return Err(StoreError::Conflict(
                "project changed after adoption rehearsal".into(),
            ));
        }
        if !current.scalar_scope()?.layers.is_empty()
            && revision(target)? != current.active_revision
        {
            return Err(StoreError::Invalid(
                "Managed history requires a verified scoped or managed-evolution preparation"
                    .into(),
            ));
        }
        scope::reject_unmanaged_target(&current, target)?;
        self.check_plan(&current, &prepared.plan, target)?;
        decisions.validate()?;
        verify(&current, target, decisions, &prepared.plan)?;
        if let Some((proof, ids)) = rehearsal {
            scope::retain_rehearsals(&mut current, proof, decisions, ids, &prepared.plan)?;
        }
        let previous = current.active_revision.clone();
        let target_revision = revision(target)?;
        if !current
            .programs
            .iter()
            .any(|p| revision(p).ok().as_ref() == Some(&target_revision))
        {
            current.programs.push(target.clone());
        }
        // Only schema/behavior changes. Current records and all historical event
        // values are retained byte-for-byte, including later optional fields.
        current.data = merged_data(target, &current.data)?;
        current.active_revision = target_revision.clone();
        // A decision-only save must not discard the work-in-progress session.
        // A genuinely different program still starts with its own valid state.
        if target_revision != previous {
            current.session = SessionState::initial(&target.program)?;
        }
        current.decisions = decisions.clone();
        current.revision = current
            .revision
            .checked_add(1)
            .ok_or_else(|| StoreError::Invalid("project revision overflow".into()))?;
        current.adoptions.push(AdoptionReceipt {
            plan: prepared.plan.clone(),
            previous,
            active: target_revision,
            revision: current.revision,
        });
        current.operations.insert(
            prepared.plan.id.clone(),
            OperationReceipt {
                operation: prepared.plan.id.clone(),
                request,
                revision: current.revision,
                trace_digest: None,
            },
        );
        let revision = current.revision;
        scope::retain_correspondences(&mut current, correspondences, &prepared.plan.id, revision)?;
        LocalRuntime::default().start(
            target,
            &current.data,
            &current.session,
            current.clock_day,
            0,
            RuntimeLimits::default(),
        )?;
        self.save(
            &current,
            true,
            #[cfg(test)]
            None,
        )?;
        Ok(current)
    }
}
