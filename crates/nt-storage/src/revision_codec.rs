//! Canonical injective text encoding for storing structured three-axis details in SQLite TEXT.

use nt_application::revision::RevisionReadError;
use nt_domain::revision::{
    ExecutionState, ExecutionTaskId, InvalidationReason, QualityState, ReviewEvidence, RevisionId,
};

pub(crate) fn encode_fields(fields: &[&str]) -> String {
    let mut out = String::new();
    for field in fields {
        out.push_str(&format!("{}:", field.len()));
        out.push_str(field);
        out.push(';');
    }
    out
}

pub(crate) fn decode_fields(mut input: &str) -> Result<Vec<&str>, RevisionReadError> {
    let mut fields = Vec::new();
    while !input.is_empty() {
        let Some(colon) = input.find(':') else {
            return Err(RevisionReadError::CorruptWorkspace);
        };
        let len: usize = input[..colon]
            .parse()
            .map_err(|_| RevisionReadError::CorruptWorkspace)?;
        let rest = &input[colon + 1..];
        if rest.len() < len + 1 || !rest.is_char_boundary(len) {
            return Err(RevisionReadError::CorruptWorkspace);
        }
        let value = &rest[..len];
        let after = &rest[len..];
        if !after.starts_with(';') {
            return Err(RevisionReadError::CorruptWorkspace);
        }
        fields.push(value);
        input = &after[1..];
    }
    Ok(fields)
}

pub(crate) fn encode_quality_columns(
    quality: &QualityState,
) -> (&'static str, Option<String>, Option<String>) {
    match quality {
        QualityState::PendingReview => ("pending_review", None, None),
        QualityState::Approved(evidence) => {
            let mut fields = vec![
                evidence.target_revision.as_str(),
                evidence.verifier_label.as_str(),
            ];
            for basis in &evidence.basis_refs {
                fields.push(basis.as_str());
            }
            (
                "approved",
                Some(evidence.review_id.clone()),
                Some(encode_fields(&fields)),
            )
        }
        QualityState::Rejected { review_id, reason } => (
            "rejected",
            Some(review_id.clone()),
            Some(encode_fields(&[reason.as_str()])),
        ),
        QualityState::Superseded { replaced_by } => (
            "superseded",
            None,
            Some(encode_fields(&[replaced_by.as_str()])),
        ),
    }
}

pub(crate) fn decode_quality_columns(
    kind: &str,
    review_id: Option<&str>,
    detail: Option<&str>,
) -> Result<QualityState, RevisionReadError> {
    match kind {
        "pending_review" => Ok(QualityState::PendingReview),
        "approved" => {
            let review_id = review_id
                .ok_or(RevisionReadError::CorruptWorkspace)?
                .to_owned();
            let detail = detail.ok_or(RevisionReadError::CorruptWorkspace)?;
            let fields = decode_fields(detail)?;
            if fields.len() < 3 {
                return Err(RevisionReadError::CorruptWorkspace);
            }
            let target_revision =
                RevisionId::parse(fields[0]).map_err(|_| RevisionReadError::CorruptWorkspace)?;
            Ok(QualityState::Approved(ReviewEvidence {
                review_id,
                target_revision,
                verifier_label: fields[1].to_owned(),
                basis_refs: fields[2..].iter().map(|s| (*s).to_owned()).collect(),
            }))
        }
        "rejected" => {
            let review_id = review_id
                .ok_or(RevisionReadError::CorruptWorkspace)?
                .to_owned();
            let detail = detail.ok_or(RevisionReadError::CorruptWorkspace)?;
            let fields = decode_fields(detail)?;
            if fields.len() != 1 {
                return Err(RevisionReadError::CorruptWorkspace);
            }
            Ok(QualityState::Rejected {
                review_id,
                reason: fields[0].to_owned(),
            })
        }
        "superseded" => {
            let detail = detail.ok_or(RevisionReadError::CorruptWorkspace)?;
            let fields = decode_fields(detail)?;
            if fields.len() != 1 {
                return Err(RevisionReadError::CorruptWorkspace);
            }
            let replaced_by =
                RevisionId::parse(fields[0]).map_err(|_| RevisionReadError::CorruptWorkspace)?;
            Ok(QualityState::Superseded { replaced_by })
        }
        _ => Err(RevisionReadError::CorruptWorkspace),
    }
}

pub(crate) fn encode_invalidation_reasons(reasons: &[InvalidationReason]) -> String {
    let mut encoded = Vec::with_capacity(reasons.len());
    for reason in reasons {
        let item = match reason {
            InvalidationReason::SourceChanged { summary } => {
                encode_fields(&["source", "", summary.as_str()])
            }
            InvalidationReason::ContextChanged {
                reference_id,
                summary,
            } => encode_fields(&["context", reference_id.as_str(), summary.as_str()]),
            InvalidationReason::ScopeChanged { summary } => {
                encode_fields(&["scope", "", summary.as_str()])
            }
            InvalidationReason::DependencyPending {
                reference_id,
                summary,
            } => encode_fields(&["dependency", reference_id.as_str(), summary.as_str()]),
        };
        encoded.push(item);
    }
    let refs: Vec<&str> = encoded.iter().map(String::as_str).collect();
    encode_fields(&refs)
}

pub(crate) fn decode_invalidation_reasons(
    encoded: &str,
) -> Result<Vec<InvalidationReason>, RevisionReadError> {
    let items = decode_fields(encoded)?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let parts = decode_fields(item)?;
        if parts.len() != 3 {
            return Err(RevisionReadError::CorruptWorkspace);
        }
        let reason = match parts[0] {
            "source" => InvalidationReason::SourceChanged {
                summary: parts[2].to_owned(),
            },
            "context" => InvalidationReason::ContextChanged {
                reference_id: parts[1].to_owned(),
                summary: parts[2].to_owned(),
            },
            "scope" => InvalidationReason::ScopeChanged {
                summary: parts[2].to_owned(),
            },
            "dependency" => InvalidationReason::DependencyPending {
                reference_id: parts[1].to_owned(),
                summary: parts[2].to_owned(),
            },
            _ => return Err(RevisionReadError::CorruptWorkspace),
        };
        out.push(reason);
    }
    Ok(out)
}

pub(crate) fn decode_execution_columns(
    kind: &str,
    task_id: Option<&str>,
    reason: Option<&str>,
) -> Result<ExecutionState, RevisionReadError> {
    match kind {
        "idle" => Ok(ExecutionState::Idle),
        "queued" => {
            let task = ExecutionTaskId::parse(task_id.ok_or(RevisionReadError::CorruptWorkspace)?)
                .map_err(|_| RevisionReadError::CorruptWorkspace)?;
            Ok(ExecutionState::Queued { task_id: task })
        }
        "running" => {
            let task = ExecutionTaskId::parse(task_id.ok_or(RevisionReadError::CorruptWorkspace)?)
                .map_err(|_| RevisionReadError::CorruptWorkspace)?;
            Ok(ExecutionState::Running { task_id: task })
        }
        "paused" => {
            let task = ExecutionTaskId::parse(task_id.ok_or(RevisionReadError::CorruptWorkspace)?)
                .map_err(|_| RevisionReadError::CorruptWorkspace)?;
            let reason = reason
                .ok_or(RevisionReadError::CorruptWorkspace)?
                .to_owned();
            Ok(ExecutionState::Paused {
                task_id: task,
                reason,
            })
        }
        "failed" => {
            let task = ExecutionTaskId::parse(task_id.ok_or(RevisionReadError::CorruptWorkspace)?)
                .map_err(|_| RevisionReadError::CorruptWorkspace)?;
            let reason = reason
                .ok_or(RevisionReadError::CorruptWorkspace)?
                .to_owned();
            Ok(ExecutionState::Failed {
                task_id: task,
                reason,
            })
        }
        _ => Err(RevisionReadError::CorruptWorkspace),
    }
}
