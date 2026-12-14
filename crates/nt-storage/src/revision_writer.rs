//! Single-writer generation commits for immutable revisions, three-axis states, and outbox CAS.

use std::collections::BTreeSet;
use std::time::{SystemTime, UNIX_EPOCH};

use nt_application::object_store::ImmutableObjectStore;
use nt_application::revision::{
    OutboxJobSnapshot, OutboxJobStatus, RevisionCommitError, RevisionCommitOutcome,
    StateTransitionOutcome, StateTransitionWriteRequest, UnitStateTransition,
};
use nt_domain::object::{ObjectHash, ObjectReference};
use nt_domain::revision::{
    ExecutionEvent, OutboxJobId, QualityEvent, QualityState, RevisionId, RevisionWriteRequest,
    ThreeAxisState, TranslationUnitId, ValidityEvent, ValidityState,
};
use nt_domain::volume_import::VolumeState;
use nt_domain::workspace::{
    GenerationCommitError, GenerationCommitResult, GenerationId, OperationId, SeriesId,
};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior};
use sha2::{Digest, Sha256};

use crate::generation::{map_commit_sqlite_error, verify_objects};
use crate::revision_codec::{
    decode_execution_columns, decode_fields, decode_invalidation_reasons, decode_quality_columns,
    encode_fields, encode_invalidation_reasons, encode_quality_columns,
};
use crate::revision_reader::read_outbox_job_row;

const REVISION_FINGERPRINT_DOMAIN: &[u8] = b"nt-p03-revision-v1";
const STATE_FINGERPRINT_DOMAIN: &[u8] = b"nt-p03-state-v1";

pub(crate) fn fingerprint_revision_request(
    series_id: &SeriesId,
    request: &RevisionWriteRequest,
    rendered_object: Option<ObjectReference>,
) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hash_field(&mut hasher, REVISION_FINGERPRINT_DOMAIN);
    hash_field(&mut hasher, series_id.as_str().as_bytes());
    hash_field(&mut hasher, request.operation_id.as_str().as_bytes());
    hash_field(
        &mut hasher,
        request.expected_parent_generation.as_str().as_bytes(),
    );
    hash_field(&mut hasher, request.result_generation.as_str().as_bytes());

    let scope = &request.unit_key.scope;
    hash_field(&mut hasher, scope.volume_id.as_str().as_bytes());
    hash_field(&mut hasher, &scope.epub_sha256);
    hash_field(&mut hasher, scope.parser_version.as_bytes());
    hash_field(&mut hasher, &scope.mapping_version);
    hash_field(&mut hasher, request.unit_key.kind.as_str().as_bytes());
    hasher.update((request.unit_key.unit_ranges.len() as u64).to_be_bytes());
    for range in &request.unit_key.unit_ranges {
        hash_field(&mut hasher, range.canonical_path.as_bytes());
        hash_field(&mut hasher, range.block_id.as_bytes());
        hasher.update(range.start.to_be_bytes());
        hasher.update(range.end.to_be_bytes());
    }

    hash_field(&mut hasher, request.unit_id.to_hex().as_bytes());
    hash_field(&mut hasher, request.revision_id.as_str().as_bytes());
    hash_opt_field(
        &mut hasher,
        request
            .parent_revision_id
            .as_ref()
            .map(|id| id.as_str().as_bytes()),
    );
    hash_field(&mut hasher, request.body_object.hash.as_bytes());
    hasher.update(request.body_object.byte_len.to_be_bytes());
    hash_field(&mut hasher, request.author.kind.as_str().as_bytes());
    hash_field(&mut hasher, request.author.label.as_bytes());
    hash_field(&mut hasher, request.reason.as_bytes());

    hasher.update((request.attached_objects.len() as u64).to_be_bytes());
    for object in &request.attached_objects {
        hash_field(&mut hasher, object.hash.as_bytes());
        hasher.update(object.byte_len.to_be_bytes());
    }

    match (&request.outbox, rendered_object) {
        (Some(outbox), Some(rendered_ref)) => {
            hasher.update([1]);
            hash_field(&mut hasher, outbox.job_id.as_str().as_bytes());
            hash_field(&mut hasher, outbox.projection_id.to_hex().as_bytes());
            hash_field(&mut hasher, outbox.chapter_anchor.as_bytes());
            hash_field(&mut hasher, outbox.target_relative_path.as_bytes());
            hash_field(&mut hasher, &outbox.readonly_preamble_sha256);
            hash_field(&mut hasher, &outbox.target_content_sha256);
            hash_opt_field(
                &mut hasher,
                outbox
                    .expected_previous_file_sha256
                    .as_ref()
                    .map(|hash| hash.as_slice()),
            );
            hash_field(&mut hasher, rendered_ref.hash.as_bytes());
            hasher.update(rendered_ref.byte_len.to_be_bytes());
            hasher.update((outbox.units.len() as u64).to_be_bytes());
            for unit in &outbox.units {
                hash_field(&mut hasher, unit.unit_id.to_hex().as_bytes());
                hash_field(&mut hasher, unit.base_revision_id.as_str().as_bytes());
                hash_field(&mut hasher, &unit.rendered_unit_sha256);
            }
        }
        _ => hasher.update([0]),
    }

    hasher.finalize().into()
}

pub(crate) fn fingerprint_state_transition(
    series_id: &SeriesId,
    request: &StateTransitionWriteRequest,
) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hash_field(&mut hasher, STATE_FINGERPRINT_DOMAIN);
    hash_field(&mut hasher, series_id.as_str().as_bytes());
    hash_field(&mut hasher, request.operation_id.as_str().as_bytes());
    hash_field(
        &mut hasher,
        request.expected_parent_generation.as_str().as_bytes(),
    );
    hash_field(&mut hasher, request.result_generation.as_str().as_bytes());
    hash_field(&mut hasher, request.volume_id.as_str().as_bytes());
    hash_field(&mut hasher, request.unit_id.to_hex().as_bytes());

    match &request.transition {
        UnitStateTransition::Quality(QualityEvent::Approve {
            expected_revision,
            evidence,
        }) => {
            hash_field(&mut hasher, b"quality-approve");
            hash_field(&mut hasher, expected_revision.as_str().as_bytes());
            hash_field(&mut hasher, evidence.review_id.as_bytes());
            hash_field(&mut hasher, evidence.target_revision.as_str().as_bytes());
            hash_field(&mut hasher, evidence.verifier_label.as_bytes());
            hasher.update((evidence.basis_refs.len() as u64).to_be_bytes());
            for basis in &evidence.basis_refs {
                hash_field(&mut hasher, basis.as_bytes());
            }
        }
        UnitStateTransition::Quality(QualityEvent::Reject {
            expected_revision,
            review_id,
            reason,
        }) => {
            hash_field(&mut hasher, b"quality-reject");
            hash_field(&mut hasher, expected_revision.as_str().as_bytes());
            hash_field(&mut hasher, review_id.as_bytes());
            hash_field(&mut hasher, reason.as_bytes());
        }
        UnitStateTransition::Validity(ValidityEvent::MarkNeedsRevalidation { reason }) => {
            hash_field(&mut hasher, b"validity-invalidate");
            hash_field(&mut hasher, reason.stable_tag().as_bytes());
        }
        UnitStateTransition::Validity(ValidityEvent::MarkValid {
            expected_revision,
            resolution_id,
        }) => {
            hash_field(&mut hasher, b"validity-valid");
            hash_field(&mut hasher, expected_revision.as_str().as_bytes());
            hash_field(&mut hasher, resolution_id.as_bytes());
        }
        UnitStateTransition::Execution(event) => {
            hash_field(&mut hasher, b"execution");
            match event {
                ExecutionEvent::Enqueue { task_id } => {
                    hash_field(&mut hasher, b"enqueue");
                    hash_field(&mut hasher, task_id.as_str().as_bytes());
                }
                ExecutionEvent::Start { task_id } => {
                    hash_field(&mut hasher, b"start");
                    hash_field(&mut hasher, task_id.as_str().as_bytes());
                }
                ExecutionEvent::Pause { task_id, reason } => {
                    hash_field(&mut hasher, b"pause");
                    hash_field(&mut hasher, task_id.as_str().as_bytes());
                    hash_field(&mut hasher, reason.as_bytes());
                }
                ExecutionEvent::Resume { task_id } => {
                    hash_field(&mut hasher, b"resume");
                    hash_field(&mut hasher, task_id.as_str().as_bytes());
                }
                ExecutionEvent::Fail { task_id, reason } => {
                    hash_field(&mut hasher, b"fail");
                    hash_field(&mut hasher, task_id.as_str().as_bytes());
                    hash_field(&mut hasher, reason.as_bytes());
                }
                ExecutionEvent::Complete { task_id } => {
                    hash_field(&mut hasher, b"complete");
                    hash_field(&mut hasher, task_id.as_str().as_bytes());
                }
                ExecutionEvent::Cancel { task_id } => {
                    hash_field(&mut hasher, b"cancel");
                    hash_field(&mut hasher, task_id.as_str().as_bytes());
                }
                ExecutionEvent::ResetIdle => {
                    hash_field(&mut hasher, b"reset-idle");
                }
            }
        }
    }

    hasher.finalize().into()
}

pub(crate) fn commit_revision_batch_request(
    connection: &mut Connection,
    store: &impl ImmutableObjectStore,
    series_id: &SeriesId,
    requests: Vec<RevisionWriteRequest>,
    fingerprint: [u8; 32],
    rendered_object: Option<ObjectReference>,
) -> Result<GenerationCommitResult, RevisionCommitError> {
    if requests.is_empty() {
        return Err(RevisionCommitError::StorageFailure);
    }
    let operation_id = requests[0].operation_id.clone();
    let expected_parent_generation = requests[0].expected_parent_generation.clone();
    let result_generation = requests[0].result_generation.clone();
    let mut seen_units = BTreeSet::new();
    for (idx, req) in requests.iter().enumerate() {
        if &req.unit_key.scope.series_id != series_id
            || req.operation_id != operation_id
            || req.expected_parent_generation != expected_parent_generation
            || req.result_generation != result_generation
        {
            return Err(RevisionCommitError::VolumeScopeMismatch);
        }
        if idx + 1 != requests.len() && req.outbox.is_some() {
            return Err(RevisionCommitError::StorageFailure);
        }
        if !seen_units.insert(req.unit_id) {
            return Err(RevisionCommitError::UnitNotFound);
        }
        req.validate()?;
    }

    if let Some(outcome) =
        lookup_batch_operation(connection, series_id, &operation_id, fingerprint)?
    {
        return Ok(outcome);
    }

    let mut refs_to_verify = Vec::with_capacity(requests.len() + 1);
    for req in &requests {
        refs_to_verify.push(req.body_object);
        refs_to_verify.extend(req.attached_objects.iter().copied());
    }
    if let Some(rendered) = rendered_object {
        refs_to_verify.push(rendered);
    }
    verify_objects(store, &refs_to_verify).map_err(RevisionCommitError::from)?;

    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;

    if let Some(outcome) =
        lookup_batch_operation(&transaction, series_id, &operation_id, fingerprint)?
    {
        drop(transaction);
        return Ok(outcome);
    }

    let current: String = transaction
        .query_row(
            "SELECT generation_id FROM current_generation WHERE singleton = 1 AND series_id = ?1",
            [series_id.as_str()],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?
        .ok_or(RevisionCommitError::Commit(
            GenerationCommitError::CorruptWorkspace,
        ))?;
    if current != expected_parent_generation.as_str() {
        return Err(RevisionCommitError::Commit(
            GenerationCommitError::StaleGeneration,
        ));
    }

    let _active_import_pins =
        crate::import::pin_active_for_generic(&transaction, store, series_id)?;

    for req in &requests {
        verify_imported_volume_scope(&transaction, series_id, req)?;
        verify_unit_and_parent_revision(&transaction, series_id, req)?;
    }

    let committed_at = now_utc_ms()?;
    insert_generation_and_objects(
        &transaction,
        series_id,
        &expected_parent_generation,
        &result_generation,
        &operation_id,
        fingerprint,
        &refs_to_verify,
        committed_at,
    )?;

    for (idx, req) in requests.iter().enumerate() {
        let ordinal = i64::try_from(idx).map_err(|_| RevisionCommitError::StorageFailure)?;
        ensure_translation_unit_rows(&transaction, series_id, req, committed_at)?;
        insert_revision_and_state_rows_with_ordinal(
            &transaction,
            series_id,
            req,
            committed_at,
            ordinal,
        )?;
        if idx + 1 == requests.len()
            && let (Some(outbox), Some(rendered_ref)) = (&req.outbox, rendered_object)
        {
            insert_projection_and_outbox(
                &transaction,
                series_id,
                req,
                outbox,
                rendered_ref,
                committed_at,
            )?;
        }
    }

    advance_current_generation(
        &transaction,
        series_id,
        &expected_parent_generation,
        &result_generation,
    )?;

    #[cfg(target_os = "linux")]
    _active_import_pins
        .require_sources_current(&transaction, &[])
        .map_err(|error| match error {
            nt_application::volume_import::ImportWriteError::Generation(err) => {
                RevisionCommitError::Commit(err)
            }
            _ => RevisionCommitError::Commit(GenerationCommitError::CorruptWorkspace),
        })?;

    match transaction.commit() {
        Ok(()) => Ok(GenerationCommitResult {
            generation_id: result_generation,
            replayed: false,
        }),
        Err(_) => lookup_batch_operation(connection, series_id, &operation_id, fingerprint)
            .map_err(|err| match err {
                RevisionCommitError::Commit(GenerationCommitError::OperationConflict)
                | RevisionCommitError::Commit(GenerationCommitError::CorruptWorkspace) => err,
                _ => RevisionCommitError::Commit(GenerationCommitError::CommitOutcomeUnknown),
            })?
            .ok_or(RevisionCommitError::Commit(
                GenerationCommitError::CommitOutcomeUnknown,
            )),
    }
}

fn lookup_batch_operation(
    connection: &Connection,
    series_id: &SeriesId,
    operation_id: &OperationId,
    expected_fingerprint: [u8; 32],
) -> Result<Option<GenerationCommitResult>, RevisionCommitError> {
    let op_row = connection
        .query_row(
            "SELECT request_fingerprint, result_generation_id \
             FROM generation_operations WHERE series_id = ?1 AND operation_id = ?2",
            (series_id.as_str(), operation_id.as_str()),
            |row| Ok((row.get::<_, Vec<u8>>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()
        .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;
    let Some((recorded_fingerprint, recorded_gen)) = op_row else {
        return Ok(None);
    };
    if recorded_fingerprint.as_slice() != expected_fingerprint {
        return Err(RevisionCommitError::Commit(
            GenerationCommitError::OperationConflict,
        ));
    }
    let generation_id = GenerationId::parse(recorded_gen)
        .map_err(|_| RevisionCommitError::Commit(GenerationCommitError::CorruptWorkspace))?;
    Ok(Some(GenerationCommitResult {
        generation_id,
        replayed: true,
    }))
}

pub(crate) fn commit_revision_request(
    connection: &mut Connection,
    store: &impl ImmutableObjectStore,
    series_id: &SeriesId,
    request: RevisionWriteRequest,
    fingerprint: [u8; 32],
    rendered_object: Option<ObjectReference>,
) -> Result<RevisionCommitOutcome, RevisionCommitError> {
    if &request.unit_key.scope.series_id != series_id {
        return Err(RevisionCommitError::VolumeScopeMismatch);
    }
    request.validate()?;

    if let Some(outcome) = lookup_revision_operation(
        connection,
        series_id,
        &request.operation_id,
        fingerprint,
        Some((&request, rendered_object)),
    )? {
        return Ok(outcome);
    }

    let mut refs_to_verify = Vec::with_capacity(2 + request.attached_objects.len());
    refs_to_verify.push(request.body_object);
    if let Some(rendered) = rendered_object {
        refs_to_verify.push(rendered);
    }
    refs_to_verify.extend(request.attached_objects.iter().copied());
    verify_objects(store, &refs_to_verify).map_err(RevisionCommitError::from)?;

    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;

    if let Some(outcome) = lookup_revision_operation(
        &transaction,
        series_id,
        &request.operation_id,
        fingerprint,
        Some((&request, rendered_object)),
    )? {
        drop(transaction);
        return Ok(outcome);
    }

    let current: String = transaction
        .query_row(
            "SELECT generation_id FROM current_generation WHERE singleton = 1 AND series_id = ?1",
            [series_id.as_str()],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?
        .ok_or(RevisionCommitError::Commit(
            GenerationCommitError::CorruptWorkspace,
        ))?;
    if current != request.expected_parent_generation.as_str() {
        return Err(RevisionCommitError::Commit(
            GenerationCommitError::StaleGeneration,
        ));
    }

    let _active_import_pins =
        crate::import::pin_active_for_generic(&transaction, store, series_id)?;

    verify_imported_volume_scope(&transaction, series_id, &request)?;
    verify_unit_and_parent_revision(&transaction, series_id, &request)?;

    let committed_at = now_utc_ms()?;
    insert_generation_and_objects(
        &transaction,
        series_id,
        &request.expected_parent_generation,
        &request.result_generation,
        &request.operation_id,
        fingerprint,
        &refs_to_verify,
        committed_at,
    )?;

    ensure_translation_unit_rows(&transaction, series_id, &request, committed_at)?;
    insert_revision_and_state_rows(&transaction, series_id, &request, committed_at)?;

    let outbox_snapshot =
        if let (Some(outbox), Some(rendered_ref)) = (&request.outbox, rendered_object) {
            Some(insert_projection_and_outbox(
                &transaction,
                series_id,
                &request,
                outbox,
                rendered_ref,
                committed_at,
            )?)
        } else {
            None
        };

    advance_current_generation(
        &transaction,
        series_id,
        &request.expected_parent_generation,
        &request.result_generation,
    )?;

    #[cfg(target_os = "linux")]
    _active_import_pins
        .require_sources_current(&transaction, &[])
        .map_err(|error| match error {
            nt_application::volume_import::ImportWriteError::Generation(err) => {
                RevisionCommitError::Commit(err)
            }
            _ => RevisionCommitError::Commit(GenerationCommitError::CorruptWorkspace),
        })?;

    match transaction.commit() {
        Ok(()) => Ok(RevisionCommitOutcome {
            generation: GenerationCommitResult {
                generation_id: request.result_generation,
                replayed: false,
            },
            revision_id: request.revision_id,
            unit_id: request.unit_id,
            outbox: outbox_snapshot,
        }),
        Err(_) => lookup_revision_operation(
            connection,
            series_id,
            &request.operation_id,
            fingerprint,
            Some((&request, rendered_object)),
        )
        .map_err(|err| match err {
            RevisionCommitError::Commit(GenerationCommitError::OperationConflict)
            | RevisionCommitError::Commit(GenerationCommitError::CorruptWorkspace) => err,
            _ => RevisionCommitError::Commit(GenerationCommitError::CommitOutcomeUnknown),
        })?
        .ok_or(RevisionCommitError::Commit(
            GenerationCommitError::CommitOutcomeUnknown,
        )),
    }
}

pub(crate) fn commit_state_transition_request(
    connection: &mut Connection,
    store: &impl ImmutableObjectStore,
    series_id: &SeriesId,
    request: StateTransitionWriteRequest,
    fingerprint: [u8; 32],
) -> Result<StateTransitionOutcome, RevisionCommitError> {
    if request.expected_parent_generation == request.result_generation
        || request.result_generation.as_str() == "g0"
    {
        return Err(RevisionCommitError::Validation(
            nt_domain::revision::RevisionValidationError::InvalidGenerationPair,
        ));
    }
    if let Some(outcome) = lookup_state_operation(
        connection,
        series_id,
        &request.operation_id,
        fingerprint,
        &request,
    )? {
        return Ok(outcome);
    }

    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;

    if let Some(outcome) = lookup_state_operation(
        &transaction,
        series_id,
        &request.operation_id,
        fingerprint,
        &request,
    )? {
        drop(transaction);
        return Ok(outcome);
    }

    let current: String = transaction
        .query_row(
            "SELECT generation_id FROM current_generation WHERE singleton = 1 AND series_id = ?1",
            [series_id.as_str()],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?
        .ok_or(RevisionCommitError::Commit(
            GenerationCommitError::CorruptWorkspace,
        ))?;
    if current != request.expected_parent_generation.as_str() {
        return Err(RevisionCommitError::Commit(
            GenerationCommitError::StaleGeneration,
        ));
    }

    let _active_import_pins =
        crate::import::pin_active_for_generic(&transaction, store, series_id)?;

    let mut state = load_unit_state_tx(
        &transaction,
        series_id,
        &request.volume_id,
        &request.unit_id,
    )?;
    let (axis, from_state, to_state, detail) =
        apply_unit_transition(&mut state, &request.transition)?;

    let committed_at = now_utc_ms()?;
    insert_generation_and_objects(
        &transaction,
        series_id,
        &request.expected_parent_generation,
        &request.result_generation,
        &request.operation_id,
        fingerprint,
        &[],
        committed_at,
    )?;

    let (q_state, q_rev_id, q_detail) = encode_quality_columns(&state.quality);
    let (v_state, v_reasons) = match &state.validity {
        nt_domain::revision::ValidityState::Valid => ("valid", None),
        nt_domain::revision::ValidityState::NeedsRevalidation { reasons } => (
            "needs_revalidation",
            Some(encode_invalidation_reasons(reasons)),
        ),
    };
    let e_state = state.execution.kind_str();
    let e_task = state.execution.task_id().map(|id| id.as_str().to_owned());
    let e_reason = state.execution.reason().map(str::to_owned);

    transaction
        .execute(
            "UPDATE p03_unit_states \
             SET generation_id = ?1, quality_state = ?2, quality_review_id = ?3, quality_detail = ?4, \
                 validity_state = ?5, validity_reasons = ?6, \
                 execution_state = ?7, execution_task_id = ?8, execution_reason = ?9, updated_at_utc_ms = ?10 \
             WHERE series_id = ?11 AND volume_id = ?12 AND unit_id = ?13",
            (
                request.result_generation.as_str(),
                q_state,
                q_rev_id.as_deref(),
                q_detail.as_deref(),
                v_state,
                v_reasons.as_deref(),
                e_state,
                e_task.as_deref(),
                e_reason.as_deref(),
                committed_at,
                series_id.as_str(),
                request.volume_id.as_str(),
                request.unit_id.to_hex(),
            ),
        )
        .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;

    if axis == "quality" {
        transaction
            .execute(
                "UPDATE p03_revisions \
                 SET quality_state = ?1, quality_review_id = ?2, quality_detail = ?3 \
                 WHERE series_id = ?4 AND volume_id = ?5 AND revision_id = ?6",
                (
                    q_state,
                    q_rev_id.as_deref(),
                    q_detail.as_deref(),
                    series_id.as_str(),
                    request.volume_id.as_str(),
                    state.current_revision.as_str(),
                ),
            )
            .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;
    }

    let encoded_snapshot = encode_state_snapshot_detail(&detail, &state);
    transaction
        .execute(
            "INSERT INTO p03_state_events( \
                 series_id, operation_id, event_ordinal, volume_id, unit_id, revision_id, \
                 generation_id, axis, from_state, to_state, detail, created_at_utc_ms \
             ) VALUES (?1, ?2, 0, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            (
                series_id.as_str(),
                request.operation_id.as_str(),
                request.volume_id.as_str(),
                request.unit_id.to_hex(),
                state.current_revision.as_str(),
                request.result_generation.as_str(),
                axis,
                from_state,
                to_state,
                encoded_snapshot,
                committed_at,
            ),
        )
        .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;

    advance_current_generation(
        &transaction,
        series_id,
        &request.expected_parent_generation,
        &request.result_generation,
    )?;

    #[cfg(target_os = "linux")]
    _active_import_pins
        .require_sources_current(&transaction, &[])
        .map_err(|error| match error {
            nt_application::volume_import::ImportWriteError::Generation(err) => {
                RevisionCommitError::Commit(err)
            }
            _ => RevisionCommitError::Commit(GenerationCommitError::CorruptWorkspace),
        })?;

    match transaction.commit() {
        Ok(()) => Ok(StateTransitionOutcome {
            generation: GenerationCommitResult {
                generation_id: request.result_generation,
                replayed: false,
            },
            state,
        }),
        Err(_) => lookup_state_operation(
            connection,
            series_id,
            &request.operation_id,
            fingerprint,
            &request,
        )
        .map_err(|err| match err {
            RevisionCommitError::Commit(GenerationCommitError::OperationConflict)
            | RevisionCommitError::Commit(GenerationCommitError::CorruptWorkspace) => err,
            _ => RevisionCommitError::Commit(GenerationCommitError::CommitOutcomeUnknown),
        })?
        .ok_or(RevisionCommitError::Commit(
            GenerationCommitError::CommitOutcomeUnknown,
        )),
    }
}

pub(crate) fn record_outbox_status_tx(
    connection: &mut Connection,
    series_id: &SeriesId,
    job_id: &OutboxJobId,
    status: OutboxJobStatus,
    last_error: Option<&str>,
) -> Result<OutboxJobSnapshot, RevisionCommitError> {
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;
    let current = read_outbox_job_row(&transaction, series_id, job_id)
        .map_err(|_| RevisionCommitError::Commit(GenerationCommitError::CorruptWorkspace))?
        .ok_or(RevisionCommitError::UnitNotFound)?;

    if matches!(
        current.status,
        OutboxJobStatus::Completed
            | OutboxJobStatus::Superseded
            | OutboxJobStatus::DeferredConflict
    ) {
        return Ok(current);
    }

    let now = now_utc_ms()?;
    let updated = transaction
        .execute(
            "UPDATE p03_markdown_outbox \
             SET status = ?1, last_error = ?2, updated_at_utc_ms = ?3 \
             WHERE series_id = ?4 AND job_id = ?5 AND status IN ('pending', 'pending_io_retry')",
            (
                status.as_str(),
                last_error,
                now,
                series_id.as_str(),
                job_id.as_str(),
            ),
        )
        .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;
    if updated != 1 {
        return Err(RevisionCommitError::Commit(
            GenerationCommitError::CorruptWorkspace,
        ));
    }

    let updated_row = read_outbox_job_row(&transaction, series_id, job_id)
        .map_err(|_| RevisionCommitError::Commit(GenerationCommitError::CorruptWorkspace))?
        .ok_or(RevisionCommitError::Commit(
            GenerationCommitError::CorruptWorkspace,
        ))?;
    transaction
        .commit()
        .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;
    Ok(updated_row)
}

pub(crate) fn lookup_revision_operation(
    connection: &Connection,
    series_id: &SeriesId,
    operation_id: &OperationId,
    expected_fingerprint: [u8; 32],
    verify_against: Option<(&RevisionWriteRequest, Option<ObjectReference>)>,
) -> Result<Option<RevisionCommitOutcome>, RevisionCommitError> {
    let op_row = connection
        .query_row(
            "SELECT request_fingerprint, result_generation_id \
             FROM generation_operations WHERE series_id = ?1 AND operation_id = ?2",
            (series_id.as_str(), operation_id.as_str()),
            |row| Ok((row.get::<_, Vec<u8>>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()
        .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;
    let Some((recorded_fingerprint, recorded_gen)) = op_row else {
        return Ok(None);
    };
    if recorded_fingerprint.as_slice() != expected_fingerprint {
        return Err(RevisionCommitError::Commit(
            GenerationCommitError::OperationConflict,
        ));
    }
    let generation_id = GenerationId::parse(recorded_gen)
        .map_err(|_| RevisionCommitError::Commit(GenerationCommitError::CorruptWorkspace))?;

    #[allow(clippy::type_complexity)]
    let rev_row: Option<(
        String,
        String,
        String,
        Option<String>,
        String,
        i64,
        String,
        String,
        String,
    )> = connection
        .query_row(
            "SELECT volume_id, revision_id, unit_id, parent_revision_id, body_object_hash, body_byte_len, \
                    author_kind, author_label, reason \
             FROM p03_revisions WHERE series_id = ?1 AND generation_id = ?2",
            (series_id.as_str(), generation_id.as_str()),
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                    row.get(8)?,
                ))
            },
        )
        .optional()
        .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;
    let Some((
        vol_id,
        rev_id_raw,
        unit_id_raw,
        parent_rev,
        body_hash,
        body_len,
        auth_kind,
        auth_label,
        reason,
    )) = rev_row
    else {
        return Err(RevisionCommitError::Commit(
            GenerationCommitError::OperationConflict,
        ));
    };

    let revision_id = RevisionId::parse(rev_id_raw)
        .map_err(|_| RevisionCommitError::Commit(GenerationCommitError::CorruptWorkspace))?;
    let unit_id = TranslationUnitId::parse(&unit_id_raw)
        .map_err(|_| RevisionCommitError::Commit(GenerationCommitError::CorruptWorkspace))?;

    let outbox = read_outbox_by_operation(connection, series_id, operation_id)?;

    if let Some((request, rendered_object)) = verify_against {
        let len_matches = i64::try_from(request.body_object.byte_len) == Ok(body_len);
        if vol_id != request.unit_key.scope.volume_id.as_str()
            || revision_id != request.revision_id
            || unit_id != request.unit_id
            || parent_rev.as_deref() != request.parent_revision_id.as_ref().map(RevisionId::as_str)
            || body_hash != request.body_object.hash.to_hex()
            || !len_matches
            || auth_kind != request.author.kind.as_str()
            || auth_label != request.author.label
            || reason != request.reason
        {
            return Err(RevisionCommitError::Commit(
                GenerationCommitError::OperationConflict,
            ));
        }

        match (&request.outbox, &outbox, rendered_object) {
            (Some(req_outbox), Some(db_outbox), Some(_)) => {
                if db_outbox.job_id != req_outbox.job_id
                    || db_outbox.projection_id != req_outbox.projection_id
                    || db_outbox.target_relative_path != req_outbox.target_relative_path
                    || db_outbox.target_content_sha256 != req_outbox.target_content_sha256
                {
                    return Err(RevisionCommitError::Commit(
                        GenerationCommitError::OperationConflict,
                    ));
                }
            }
            (None, None, None) => {}
            _ => {
                return Err(RevisionCommitError::Commit(
                    GenerationCommitError::OperationConflict,
                ));
            }
        }
    }

    Ok(Some(RevisionCommitOutcome {
        generation: GenerationCommitResult {
            generation_id,
            replayed: true,
        },
        revision_id,
        unit_id,
        outbox,
    }))
}

pub(crate) fn read_outbox_by_operation(
    connection: &Connection,
    series_id: &SeriesId,
    operation_id: &OperationId,
) -> Result<Option<OutboxJobSnapshot>, RevisionCommitError> {
    let job_id: Option<String> = connection
        .query_row(
            "SELECT job_id FROM p03_markdown_outbox WHERE series_id = ?1 AND operation_id = ?2",
            (series_id.as_str(), operation_id.as_str()),
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;
    let Some(job_id) = job_id else {
        return Ok(None);
    };
    let parsed_job = OutboxJobId::parse(job_id)
        .map_err(|_| RevisionCommitError::Commit(GenerationCommitError::CorruptWorkspace))?;
    read_outbox_job_row(connection, series_id, &parsed_job)
        .map_err(|_| RevisionCommitError::Commit(GenerationCommitError::CorruptWorkspace))
}

pub(crate) fn lookup_state_operation(
    connection: &Connection,
    series_id: &SeriesId,
    operation_id: &OperationId,
    fingerprint: [u8; 32],
    request: &StateTransitionWriteRequest,
) -> Result<Option<StateTransitionOutcome>, RevisionCommitError> {
    let op_row = connection
        .query_row(
            "SELECT request_fingerprint, result_generation_id \
             FROM generation_operations WHERE series_id = ?1 AND operation_id = ?2",
            (series_id.as_str(), operation_id.as_str()),
            |row| Ok((row.get::<_, Vec<u8>>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()
        .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;
    let Some((recorded_fingerprint, recorded_gen)) = op_row else {
        return Ok(None);
    };
    if recorded_fingerprint.as_slice() != fingerprint {
        return Err(RevisionCommitError::Commit(
            GenerationCommitError::OperationConflict,
        ));
    }
    let generation_id = GenerationId::parse(recorded_gen)
        .map_err(|_| RevisionCommitError::Commit(GenerationCommitError::CorruptWorkspace))?;

    #[allow(clippy::type_complexity)]
    let event_row: Option<(String, String, String, String, String, String)> = connection
        .query_row(
            "SELECT volume_id, unit_id, revision_id, axis, to_state, detail \
             FROM p03_state_events WHERE series_id = ?1 AND operation_id = ?2 AND event_ordinal = 0",
            (series_id.as_str(), operation_id.as_str()),
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            },
        )
        .optional()
        .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;
    let Some((vol_id, unit_id, rev_id, axis, to_state, detail)) = event_row else {
        return Err(RevisionCommitError::Commit(
            GenerationCommitError::OperationConflict,
        ));
    };
    let expected_axis = match &request.transition {
        UnitStateTransition::Quality(_) => "quality",
        UnitStateTransition::Validity(_) => "validity",
        UnitStateTransition::Execution(_) => "execution",
    };
    if vol_id != request.volume_id.as_str()
        || unit_id != request.unit_id.to_hex()
        || axis != expected_axis
    {
        return Err(RevisionCommitError::Commit(
            GenerationCommitError::OperationConflict,
        ));
    }
    let state = decode_state_snapshot_detail(&rev_id, &detail)
        .map_err(|_| RevisionCommitError::Commit(GenerationCommitError::CorruptWorkspace))?;
    let actual_to_state = match axis.as_str() {
        "quality" => state.quality.kind_str(),
        "validity" => state.validity.kind_str(),
        "execution" => state.execution.kind_str(),
        _ => {
            return Err(RevisionCommitError::Commit(
                GenerationCommitError::CorruptWorkspace,
            ));
        }
    };
    if actual_to_state != to_state {
        return Err(RevisionCommitError::Commit(
            GenerationCommitError::CorruptWorkspace,
        ));
    }
    Ok(Some(StateTransitionOutcome {
        generation: GenerationCommitResult {
            generation_id,
            replayed: true,
        },
        state,
    }))
}

fn encode_state_snapshot_detail(tag: &str, state: &ThreeAxisState) -> String {
    let (q_state, q_rev_id, q_detail) = encode_quality_columns(&state.quality);
    let (v_state, v_reasons) = match &state.validity {
        ValidityState::Valid => ("valid", String::new()),
        ValidityState::NeedsRevalidation { reasons } => {
            ("needs_revalidation", encode_invalidation_reasons(reasons))
        }
    };
    let e_state = state.execution.kind_str();
    let e_task = state.execution.task_id().map_or("", |t| t.as_str());
    let e_reason = state.execution.reason().unwrap_or("");
    let cov = if state.has_valid_coverage { "1" } else { "0" };
    encode_fields(&[
        tag,
        q_state,
        q_rev_id.as_deref().unwrap_or(""),
        q_detail.as_deref().unwrap_or(""),
        v_state,
        &v_reasons,
        e_state,
        e_task,
        e_reason,
        cov,
    ])
}

fn decode_state_snapshot_detail(
    rev_id: &str,
    detail: &str,
) -> Result<ThreeAxisState, RevisionCommitError> {
    let fields = decode_fields(detail)
        .map_err(|_| RevisionCommitError::Commit(GenerationCommitError::CorruptWorkspace))?;
    if fields.len() != 10 {
        return Err(RevisionCommitError::Commit(
            GenerationCommitError::CorruptWorkspace,
        ));
    }
    let current_revision = RevisionId::parse(rev_id)
        .map_err(|_| RevisionCommitError::Commit(GenerationCommitError::CorruptWorkspace))?;
    let q_rev = if fields[2].is_empty() {
        None
    } else {
        Some(fields[2])
    };
    let q_det = if fields[3].is_empty() {
        None
    } else {
        Some(fields[3])
    };
    let quality = decode_quality_columns(fields[1], q_rev, q_det)
        .map_err(|_| RevisionCommitError::Commit(GenerationCommitError::CorruptWorkspace))?;
    let validity = match fields[4] {
        "valid" => ValidityState::Valid,
        "needs_revalidation" => ValidityState::NeedsRevalidation {
            reasons: decode_invalidation_reasons(fields[5]).map_err(|_| {
                RevisionCommitError::Commit(GenerationCommitError::CorruptWorkspace)
            })?,
        },
        _ => {
            return Err(RevisionCommitError::Commit(
                GenerationCommitError::CorruptWorkspace,
            ));
        }
    };
    let e_task = if fields[7].is_empty() {
        None
    } else {
        Some(fields[7])
    };
    let e_reason = if fields[8].is_empty() {
        None
    } else {
        Some(fields[8])
    };
    let execution = decode_execution_columns(fields[6], e_task, e_reason)
        .map_err(|_| RevisionCommitError::Commit(GenerationCommitError::CorruptWorkspace))?;
    let has_valid_coverage = match fields[9] {
        "1" => true,
        "0" => false,
        _ => {
            return Err(RevisionCommitError::Commit(
                GenerationCommitError::CorruptWorkspace,
            ));
        }
    };
    Ok(ThreeAxisState {
        current_revision,
        quality,
        validity,
        execution,
        has_valid_coverage,
    })
}

fn verify_imported_volume_scope(
    transaction: &Transaction<'_>,
    series_id: &SeriesId,
    request: &RevisionWriteRequest,
) -> Result<(), RevisionCommitError> {
    let scope = &request.unit_key.scope;
    let volume = crate::import::read_volume(
        transaction,
        series_id,
        &request.expected_parent_generation,
        &scope.volume_id,
    )
    .map_err(|err| match err {
        nt_application::volume_import::ImportWriteError::Generation(g) => {
            RevisionCommitError::Commit(g)
        }
        nt_application::volume_import::ImportWriteError::InvalidVolume => {
            RevisionCommitError::VolumeScopeMismatch
        }
        _ => RevisionCommitError::VolumeScopeMismatch,
    })?;
    let VolumeState::Imported(imported) = volume.state else {
        return Err(RevisionCommitError::VolumeScopeMismatch);
    };
    if imported.epub_sha256 != scope.epub_sha256
        || imported.mapping_version != scope.mapping_version
    {
        return Err(RevisionCommitError::VolumeScopeMismatch);
    }
    Ok(())
}

fn verify_unit_and_parent_revision(
    transaction: &Transaction<'_>,
    series_id: &SeriesId,
    request: &RevisionWriteRequest,
) -> Result<(), RevisionCommitError> {
    let scope = &request.unit_key.scope;
    let unit_id_hex = request.unit_id.to_hex();
    let expected_ranges_sha = request.unit_key.unit_ranges_sha256()?;

    let existing_unit: Option<ExistingUnitRow> = transaction
        .query_row(
            "SELECT unit_kind, epub_sha256, parser_version, mapping_version, unit_ranges_sha256 \
             FROM p03_translation_units WHERE series_id = ?1 AND volume_id = ?2 AND unit_id = ?3",
            (series_id.as_str(), scope.volume_id.as_str(), &unit_id_hex),
            |row| {
                Ok(ExistingUnitRow {
                    kind: row.get(0)?,
                    epub: row.get(1)?,
                    parser: row.get(2)?,
                    mapping: row.get(3)?,
                    ranges_sha: row.get(4)?,
                })
            },
        )
        .optional()
        .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;

    if let Some(unit) = existing_unit {
        if unit.kind != request.unit_key.kind.as_str()
            || unit.epub.as_slice() != scope.epub_sha256
            || unit.parser != scope.parser_version
            || unit.mapping.as_slice() != scope.mapping_version
            || unit.ranges_sha.as_slice() != expected_ranges_sha
        {
            return Err(RevisionCommitError::VolumeScopeMismatch);
        }
        let current_rev: String = transaction
            .query_row(
                "SELECT current_revision_id FROM p03_unit_states \
                 WHERE series_id = ?1 AND volume_id = ?2 AND unit_id = ?3",
                (series_id.as_str(), scope.volume_id.as_str(), &unit_id_hex),
                |row| row.get(0),
            )
            .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;
        if request.parent_revision_id.as_ref().map(RevisionId::as_str) != Some(current_rev.as_str())
        {
            return Err(RevisionCommitError::ParentRevisionMismatch);
        }
    } else if request.parent_revision_id.is_some() {
        return Err(RevisionCommitError::ParentRevisionMismatch);
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn insert_generation_and_objects(
    transaction: &Transaction<'_>,
    series_id: &SeriesId,
    expected_parent: &GenerationId,
    result_generation: &GenerationId,
    operation_id: &OperationId,
    fingerprint: [u8; 32],
    objects: &[ObjectReference],
    committed_at: i64,
) -> Result<(), RevisionCommitError> {
    transaction
        .execute(
            "INSERT INTO generations(series_id, generation_id, parent_generation_id, created_at_utc_ms) \
             VALUES (?1, ?2, ?3, ?4)",
            (
                series_id.as_str(),
                result_generation.as_str(),
                expected_parent.as_str(),
                committed_at,
            ),
        )
        .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;

    let mut inserted_hashes = BTreeSet::new();
    for object in objects {
        if !inserted_hashes.insert(object.hash) {
            continue;
        }
        let byte_len = i64::try_from(object.byte_len)
            .map_err(|_| RevisionCommitError::Commit(GenerationCommitError::StorageFailure))?;
        transaction
            .execute(
                "INSERT INTO generation_object_refs(series_id, generation_id, object_hash, byte_len) \
                 VALUES (?1, ?2, ?3, ?4)",
                (
                    series_id.as_str(),
                    result_generation.as_str(),
                    object.hash.to_hex(),
                    byte_len,
                ),
            )
            .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;
    }

    transaction
        .execute(
            "INSERT INTO generation_operations( \
                 series_id, operation_id, request_fingerprint, expected_parent_generation_id, \
                 result_generation_id, committed_at_utc_ms \
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            (
                series_id.as_str(),
                operation_id.as_str(),
                fingerprint.as_slice(),
                expected_parent.as_str(),
                result_generation.as_str(),
                committed_at,
            ),
        )
        .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;

    Ok(())
}

fn ensure_translation_unit_rows(
    transaction: &Transaction<'_>,
    series_id: &SeriesId,
    request: &RevisionWriteRequest,
    committed_at: i64,
) -> Result<(), RevisionCommitError> {
    if request.parent_revision_id.is_some() {
        return Ok(());
    }
    let scope = &request.unit_key.scope;
    let unit_id_hex = request.unit_id.to_hex();
    let ranges_sha = request.unit_key.unit_ranges_sha256()?;
    transaction
        .execute(
            "INSERT INTO p03_translation_units( \
                 series_id, volume_id, unit_id, unit_kind, epub_sha256, parser_version, \
                 mapping_version, unit_ranges_sha256, created_generation_id, created_at_utc_ms \
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            (
                series_id.as_str(),
                scope.volume_id.as_str(),
                &unit_id_hex,
                request.unit_key.kind.as_str(),
                scope.epub_sha256.as_slice(),
                scope.parser_version.as_str(),
                scope.mapping_version.as_slice(),
                ranges_sha.as_slice(),
                request.result_generation.as_str(),
                committed_at,
            ),
        )
        .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;

    for (ordinal, range) in request.unit_key.unit_ranges.iter().enumerate() {
        let ordinal = i64::try_from(ordinal).map_err(|_| RevisionCommitError::StorageFailure)?;
        transaction
            .execute(
                "INSERT INTO p03_unit_source_ranges( \
                     series_id, volume_id, unit_id, ordinal, canonical_path, block_id, unit_start, unit_end \
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                (
                    series_id.as_str(),
                    scope.volume_id.as_str(),
                    &unit_id_hex,
                    ordinal,
                    range.canonical_path.as_str(),
                    range.block_id.to_hex(),
                    i64::from(range.start),
                    i64::from(range.end),
                ),
            )
            .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;
    }
    Ok(())
}

fn insert_revision_and_state_rows(
    transaction: &Transaction<'_>,
    series_id: &SeriesId,
    request: &RevisionWriteRequest,
    committed_at: i64,
) -> Result<(), RevisionCommitError> {
    insert_revision_and_state_rows_with_ordinal(transaction, series_id, request, committed_at, 0)
}

fn insert_revision_and_state_rows_with_ordinal(
    transaction: &Transaction<'_>,
    series_id: &SeriesId,
    request: &RevisionWriteRequest,
    committed_at: i64,
    event_ordinal: i64,
) -> Result<(), RevisionCommitError> {
    let scope = &request.unit_key.scope;
    let unit_id_hex = request.unit_id.to_hex();
    let byte_len = i64::try_from(request.body_object.byte_len)
        .map_err(|_| RevisionCommitError::StorageFailure)?;

    transaction
        .execute(
            "INSERT INTO p03_revisions( \
                 series_id, volume_id, revision_id, unit_id, parent_revision_id, generation_id, \
                 body_object_hash, body_byte_len, author_kind, author_label, reason, \
                 quality_state, quality_review_id, quality_detail, created_at_utc_ms \
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 'pending_review', NULL, NULL, ?12)",
            (
                series_id.as_str(),
                scope.volume_id.as_str(),
                request.revision_id.as_str(),
                &unit_id_hex,
                request
                    .parent_revision_id
                    .as_ref()
                    .map(RevisionId::as_str),
                request.result_generation.as_str(),
                request.body_object.hash.to_hex(),
                byte_len,
                request.author.kind.as_str(),
                request.author.label.as_str(),
                request.reason.as_str(),
                committed_at,
            ),
        )
        .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;

    let existing_validity_and_exec: Option<ExistingValidityExecRow> = transaction
        .query_row(
            "SELECT validity_state, validity_reasons, execution_state, execution_task_id, execution_reason \
             FROM p03_unit_states WHERE series_id = ?1 AND volume_id = ?2 AND unit_id = ?3",
            (series_id.as_str(), scope.volume_id.as_str(), &unit_id_hex),
            |row| {
                Ok(ExistingValidityExecRow {
                    validity_state: row.get(0)?,
                    validity_reasons: row.get(1)?,
                    execution_state: row.get(2)?,
                    execution_task_id: row.get(3)?,
                    execution_reason: row.get(4)?,
                })
            },
        )
        .optional()
        .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;

    if let Some(prev) = existing_validity_and_exec {
        transaction
            .execute(
                "UPDATE p03_unit_states \
                 SET current_revision_id = ?1, generation_id = ?2, has_valid_coverage = 1, \
                     quality_state = 'pending_review', quality_review_id = NULL, quality_detail = NULL, \
                     validity_state = ?3, validity_reasons = ?4, \
                     execution_state = ?5, execution_task_id = ?6, execution_reason = ?7, \
                     updated_at_utc_ms = ?8 \
                 WHERE series_id = ?9 AND volume_id = ?10 AND unit_id = ?11",
                (
                    request.revision_id.as_str(),
                    request.result_generation.as_str(),
                    prev.validity_state,
                    prev.validity_reasons,
                    prev.execution_state,
                    prev.execution_task_id,
                    prev.execution_reason,
                    committed_at,
                    series_id.as_str(),
                    scope.volume_id.as_str(),
                    &unit_id_hex,
                ),
            )
            .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;
    } else {
        transaction
            .execute(
                "INSERT INTO p03_unit_states( \
                     series_id, volume_id, unit_id, current_revision_id, generation_id, has_valid_coverage, \
                     quality_state, quality_review_id, quality_detail, validity_state, validity_reasons, \
                     execution_state, execution_task_id, execution_reason, updated_at_utc_ms \
                 ) VALUES (?1, ?2, ?3, ?4, ?5, 1, 'pending_review', NULL, NULL, 'valid', NULL, 'idle', NULL, NULL, ?6)",
                (
                    series_id.as_str(),
                    scope.volume_id.as_str(),
                    &unit_id_hex,
                    request.revision_id.as_str(),
                    request.result_generation.as_str(),
                    committed_at,
                ),
            )
            .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;
    }

    let from_rev = request
        .parent_revision_id
        .as_ref()
        .map_or("", RevisionId::as_str);
    transaction
        .execute(
            "INSERT INTO p03_state_events( \
                 series_id, operation_id, event_ordinal, volume_id, unit_id, revision_id, \
                 generation_id, axis, from_state, to_state, detail, created_at_utc_ms \
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'revision', ?8, 'pending_review', ?9, ?10)",
            (
                series_id.as_str(),
                request.operation_id.as_str(),
                event_ordinal,
                scope.volume_id.as_str(),
                &unit_id_hex,
                request.revision_id.as_str(),
                request.result_generation.as_str(),
                from_rev,
                encode_fields(&[
                    request.author.kind.as_str(),
                    request.author.label.as_str(),
                    request.reason.as_str(),
                ]),
                committed_at,
            ),
        )
        .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;

    Ok(())
}

fn insert_projection_and_outbox(
    transaction: &Transaction<'_>,
    series_id: &SeriesId,
    request: &RevisionWriteRequest,
    outbox: &nt_domain::revision::OutboxProjectionPlan,
    rendered_object: ObjectReference,
    committed_at: i64,
) -> Result<OutboxJobSnapshot, RevisionCommitError> {
    let scope = &request.unit_key.scope;
    let projection_hex = outbox.projection_id.to_hex();

    let existing_projection: Option<ExistingProjectionRow> = transaction
        .query_row(
            "SELECT volume_id, epub_sha256, parser_version, mapping_version, chapter_anchor \
             FROM p03_projections WHERE series_id = ?1 AND projection_id = ?2",
            (series_id.as_str(), &projection_hex),
            |row| {
                Ok(ExistingProjectionRow {
                    volume_id: row.get(0)?,
                    epub: row.get(1)?,
                    parser: row.get(2)?,
                    mapping: row.get(3)?,
                    anchor: row.get(4)?,
                })
            },
        )
        .optional()
        .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;

    if let Some(proj) = existing_projection {
        if proj.volume_id != scope.volume_id.as_str()
            || proj.epub.as_slice() != scope.epub_sha256
            || proj.parser != scope.parser_version
            || proj.mapping.as_slice() != scope.mapping_version
            || proj.anchor != outbox.chapter_anchor
        {
            return Err(RevisionCommitError::VolumeScopeMismatch);
        }
        transaction
            .execute(
                "UPDATE p03_projections \
                 SET readonly_preamble_sha256 = ?1, target_relative_path = ?2, \
                     generation_id = ?3, updated_at_utc_ms = ?4 \
                 WHERE series_id = ?5 AND projection_id = ?6",
                (
                    outbox.readonly_preamble_sha256.as_slice(),
                    outbox.target_relative_path.as_str(),
                    request.result_generation.as_str(),
                    committed_at,
                    series_id.as_str(),
                    &projection_hex,
                ),
            )
            .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;
    } else {
        transaction
            .execute(
                "INSERT INTO p03_projections( \
                     series_id, projection_id, volume_id, epub_sha256, parser_version, \
                     mapping_version, chapter_anchor, readonly_preamble_sha256, \
                     target_relative_path, generation_id, updated_at_utc_ms \
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                (
                    series_id.as_str(),
                    &projection_hex,
                    scope.volume_id.as_str(),
                    scope.epub_sha256.as_slice(),
                    scope.parser_version.as_str(),
                    scope.mapping_version.as_slice(),
                    outbox.chapter_anchor.as_str(),
                    outbox.readonly_preamble_sha256.as_slice(),
                    outbox.target_relative_path.as_str(),
                    request.result_generation.as_str(),
                    committed_at,
                ),
            )
            .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;
    }

    for (ordinal, unit) in outbox.units.iter().enumerate() {
        let rev_belongs_to_unit: bool = transaction
            .query_row(
                "SELECT EXISTS ( \
                     SELECT 1 FROM p03_revisions \
                     WHERE series_id = ?1 AND volume_id = ?2 AND unit_id = ?3 AND revision_id = ?4 \
                 )",
                (
                    series_id.as_str(),
                    scope.volume_id.as_str(),
                    unit.unit_id.to_hex(),
                    unit.base_revision_id.as_str(),
                ),
                |row| row.get(0),
            )
            .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;
        if !rev_belongs_to_unit {
            return Err(RevisionCommitError::ParentRevisionMismatch);
        }
        let ordinal = i64::try_from(ordinal).map_err(|_| RevisionCommitError::StorageFailure)?;
        transaction
            .execute(
                "INSERT INTO p03_projection_units( \
                     series_id, projection_id, generation_id, ordinal, unit_id, volume_id, \
                     base_revision_id, rendered_unit_sha256 \
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                (
                    series_id.as_str(),
                    &projection_hex,
                    request.result_generation.as_str(),
                    ordinal,
                    unit.unit_id.to_hex(),
                    scope.volume_id.as_str(),
                    unit.base_revision_id.as_str(),
                    unit.rendered_unit_sha256.as_slice(),
                ),
            )
            .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;
    }

    let rendered_byte_len =
        i64::try_from(rendered_object.byte_len).map_err(|_| RevisionCommitError::StorageFailure)?;
    transaction
        .execute(
            "INSERT INTO p03_markdown_outbox( \
                 series_id, job_id, operation_id, volume_id, generation_id, projection_id, \
                 target_relative_path, target_content_sha256, expected_previous_file_sha256, \
                 rendered_object_hash, rendered_byte_len, status, last_error, updated_at_utc_ms \
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 'pending', NULL, ?12)",
            (
                series_id.as_str(),
                outbox.job_id.as_str(),
                request.operation_id.as_str(),
                scope.volume_id.as_str(),
                request.result_generation.as_str(),
                &projection_hex,
                outbox.target_relative_path.as_str(),
                outbox.target_content_sha256.as_slice(),
                outbox
                    .expected_previous_file_sha256
                    .as_ref()
                    .map(|hash| hash.as_slice()),
                rendered_object.hash.to_hex(),
                rendered_byte_len,
                committed_at,
            ),
        )
        .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;

    Ok(OutboxJobSnapshot {
        job_id: outbox.job_id.clone(),
        operation_id: request.operation_id.clone(),
        projection_id: outbox.projection_id,
        generation_id: request.result_generation.clone(),
        target_relative_path: outbox.target_relative_path.clone(),
        target_content_sha256: outbox.target_content_sha256,
        expected_previous_file_sha256: outbox.expected_previous_file_sha256,
        status: OutboxJobStatus::Pending,
        last_error: None,
        updated_at_utc_ms: committed_at,
    })
}

fn load_unit_state_tx(
    connection: &Connection,
    series_id: &SeriesId,
    volume_id: &nt_domain::workspace::VolumeId,
    unit_id: &TranslationUnitId,
) -> Result<ThreeAxisState, RevisionCommitError> {
    #[allow(clippy::type_complexity)]
    let row: Option<(
        String,
        i64,
        String,
        Option<String>,
        Option<String>,
        String,
        Option<String>,
        String,
        Option<String>,
        Option<String>,
    )> = connection
        .query_row(
            "SELECT current_revision_id, has_valid_coverage, \
                    quality_state, quality_review_id, quality_detail, \
                    validity_state, validity_reasons, \
                    execution_state, execution_task_id, execution_reason \
             FROM p03_unit_states WHERE series_id = ?1 AND volume_id = ?2 AND unit_id = ?3",
            (series_id.as_str(), volume_id.as_str(), unit_id.to_hex()),
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                    row.get(8)?,
                    row.get(9)?,
                ))
            },
        )
        .optional()
        .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;
    let Some((
        rev_raw,
        has_cov,
        q_state,
        q_rev_id,
        q_detail,
        v_state,
        v_reasons,
        e_state,
        e_task,
        e_reason,
    )) = row
    else {
        return Err(RevisionCommitError::UnitNotFound);
    };

    let current_revision = RevisionId::parse(rev_raw)
        .map_err(|_| RevisionCommitError::Commit(GenerationCommitError::CorruptWorkspace))?;
    let quality = decode_quality_columns(&q_state, q_rev_id.as_deref(), q_detail.as_deref())
        .map_err(|_| RevisionCommitError::Commit(GenerationCommitError::CorruptWorkspace))?;
    let validity = match v_state.as_str() {
        "valid" => ValidityState::Valid,
        "needs_revalidation" => ValidityState::NeedsRevalidation {
            reasons: decode_invalidation_reasons(v_reasons.as_deref().unwrap_or("")).map_err(
                |_| RevisionCommitError::Commit(GenerationCommitError::CorruptWorkspace),
            )?,
        },
        _ => {
            return Err(RevisionCommitError::Commit(
                GenerationCommitError::CorruptWorkspace,
            ));
        }
    };
    let execution = decode_execution_columns(&e_state, e_task.as_deref(), e_reason.as_deref())
        .map_err(|_| RevisionCommitError::Commit(GenerationCommitError::CorruptWorkspace))?;

    Ok(ThreeAxisState {
        current_revision,
        quality,
        validity,
        execution,
        has_valid_coverage: has_cov != 0,
    })
}

fn apply_unit_transition(
    state: &mut ThreeAxisState,
    transition: &UnitStateTransition,
) -> Result<(&'static str, String, String, String), RevisionCommitError> {
    match transition {
        UnitStateTransition::Quality(event) => {
            let from = state.quality.kind_str().to_owned();
            state.apply_quality_event(event.clone())?;
            let to = state.quality.kind_str().to_owned();
            let detail = match &state.quality {
                QualityState::Approved(ev) => ev.review_id.clone(),
                QualityState::Rejected { review_id, .. } => review_id.clone(),
                _ => String::new(),
            };
            Ok(("quality", from, to, detail))
        }
        UnitStateTransition::Validity(event) => {
            let from = state.validity.kind_str().to_owned();
            state.apply_validity_event(event.clone())?;
            let to = state.validity.kind_str().to_owned();
            let detail = match event {
                ValidityEvent::MarkNeedsRevalidation { reason } => reason.stable_tag(),
                ValidityEvent::MarkValid { resolution_id, .. } => resolution_id.clone(),
            };
            Ok(("validity", from, to, detail))
        }
        UnitStateTransition::Execution(event) => {
            let from = state.execution.kind_str().to_owned();
            state.apply_execution_event(event.clone())?;
            let to = state.execution.kind_str().to_owned();
            let detail = state
                .execution
                .task_id()
                .map(|id| id.as_str().to_owned())
                .unwrap_or_default();
            Ok(("execution", from, to, detail))
        }
    }
}

fn advance_current_generation(
    transaction: &Transaction<'_>,
    series_id: &SeriesId,
    expected_parent: &GenerationId,
    result_generation: &GenerationId,
) -> Result<(), RevisionCommitError> {
    let updated = transaction
        .execute(
            "UPDATE current_generation SET generation_id = ?1 \
             WHERE singleton = 1 AND series_id = ?2 AND generation_id = ?3",
            (
                result_generation.as_str(),
                series_id.as_str(),
                expected_parent.as_str(),
            ),
        )
        .map_err(|err| RevisionCommitError::Commit(map_commit_sqlite_error(err)))?;
    if updated != 1 {
        return Err(RevisionCommitError::Commit(
            GenerationCommitError::StaleGeneration,
        ));
    }
    Ok(())
}

pub(crate) fn verify_rendered_markdown_digest(
    outbox: &nt_domain::revision::OutboxProjectionPlan,
) -> Result<(), RevisionCommitError> {
    let mut hasher = Sha256::new();
    hasher.update(outbox.rendered_markdown.as_bytes());
    let actual_sha: [u8; 32] = hasher.finalize().into();
    if actual_sha != outbox.target_content_sha256 {
        return Err(RevisionCommitError::BodyObjectMismatch);
    }
    Ok(())
}

pub(crate) fn stage_rendered_markdown(
    store: &impl ImmutableObjectStore,
    outbox: &nt_domain::revision::OutboxProjectionPlan,
) -> Result<ObjectReference, RevisionCommitError> {
    verify_rendered_markdown_digest(outbox)?;
    let mut bytes = outbox.rendered_markdown.as_bytes();
    store.put(&mut bytes).map_err(RevisionCommitError::from)
}

pub(crate) fn verify_utf8_body_object(
    body_utf8: &str,
    expected: ObjectReference,
) -> Result<(), RevisionCommitError> {
    if u64::try_from(body_utf8.len()).ok() != Some(expected.byte_len) {
        return Err(RevisionCommitError::BodyObjectMismatch);
    }
    let mut hasher = Sha256::new();
    hasher.update(body_utf8.as_bytes());
    let actual: [u8; 32] = hasher.finalize().into();
    if ObjectHash::from_bytes(actual) != expected.hash {
        return Err(RevisionCommitError::BodyObjectMismatch);
    }
    Ok(())
}

fn hash_field(hasher: &mut Sha256, field: &[u8]) {
    hasher.update((field.len() as u64).to_be_bytes());
    hasher.update(field);
}

fn hash_opt_field(hasher: &mut Sha256, field: Option<&[u8]>) {
    match field {
        Some(bytes) => {
            hasher.update([1]);
            hash_field(hasher, bytes);
        }
        None => hasher.update([0]),
    }
}

struct ExistingUnitRow {
    kind: String,
    epub: Vec<u8>,
    parser: String,
    mapping: Vec<u8>,
    ranges_sha: Vec<u8>,
}

struct ExistingValidityExecRow {
    validity_state: String,
    validity_reasons: Option<String>,
    execution_state: String,
    execution_task_id: Option<String>,
    execution_reason: Option<String>,
}

struct ExistingProjectionRow {
    volume_id: String,
    epub: Vec<u8>,
    parser: String,
    mapping: Vec<u8>,
    anchor: String,
}

fn now_utc_ms() -> Result<i64, RevisionCommitError> {
    let duration = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| RevisionCommitError::StorageFailure)?;
    i64::try_from(duration.as_millis()).map_err(|_| RevisionCommitError::StorageFailure)
}
