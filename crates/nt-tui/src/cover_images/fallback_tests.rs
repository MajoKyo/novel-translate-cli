use crate::cover_images::{CoverController, CoverUnavailableReason, ViewportRect};
use crate::{BookCoverFailure, BookCoverResolution};
use std::time::{Duration, Instant};

#[test]
fn t20_fallback_states_report_clear_vietnamese_status_for_timeout_and_missing_cover() {
    let ctx = crate::book_browser::tests::context();
    let vp = ViewportRect::new(1, 7, 14, 6).unwrap();

    // Missing cover declaration -> localized status.
    let mut missing = CoverController::new(None);
    missing.set_resolution(
        ctx.clone(),
        BookCoverResolution::Unavailable(BookCoverFailure::NotDeclared),
    );
    let t0 = Instant::now();
    missing.begin_probe(t0);
    missing.apply_protocol_reply(b"\x1b[?62;4c", t0);
    missing.apply_protocol_reply(b"\x1b[6;16;8t", t0);
    assert!(missing.sync_ui(Some((ctx.clone(), vp)), t0));
    assert!(missing.status_line().contains("chưa khai báo ảnh bìa"));
    assert!(missing.active_sixel(vp).is_none());

    // Capability timeout past 500ms -> localized Sixel unavailable guidance, late reply stays isolated.
    let mut timed_out = CoverController::new(None);
    timed_out.set_resolution(
        ctx.clone(),
        BookCoverResolution::Declared(Box::new(crate::BookCoverDeclaration {
            context: ctx.clone(),
            image: crate::book_reading::BookImageId(0),
            name: "cover.png".into(),
            media_type: Some("image/png".into()),
            byte_len: Some(64),
            object_sha256: Some([1u8; 32]),
        })),
    );
    timed_out.begin_probe(t0);
    let after_deadline = t0 + Duration::from_millis(600);
    assert!(timed_out.sync_ui(Some((ctx, vp)), after_deadline));
    assert!(timed_out.status_line().contains("Windows Terminal"));
    let late = timed_out.apply_protocol_reply(b"\x1b[?62;4c", after_deadline);
    assert!(matches!(
        late,
        crate::cover_images::capability::ReplyOutcome::Late(_)
    ));
    assert!(timed_out.active_sixel(vp).is_none());
}

#[test]
fn t20_unavailable_reasons_all_map_to_nonempty_vietnamese_messages() {
    for reason in [
        CoverUnavailableReason::NoDeclaredCover,
        CoverUnavailableReason::InvalidSource,
        CoverUnavailableReason::UnsupportedFormat,
        CoverUnavailableReason::UnsafeSvg,
        CoverUnavailableReason::SourceLimit,
        CoverUnavailableReason::WorkerLimit,
        CoverUnavailableReason::UnboundedCodec,
        CoverUnavailableReason::EncodeLimit,
        CoverUnavailableReason::DecodeFailure,
        CoverUnavailableReason::CapabilityUnavailable,
    ] {
        let msg = crate::cover_images::localized_unavailable_reason(reason);
        assert!(msg.starts_with("Bìa: "));
    }
}

#[test]
fn t20_declared_cover_failures_keep_their_typed_fallback_and_localized_message() {
    for (failure, expected) in [
        (
            BookCoverFailure::NotDeclared,
            CoverUnavailableReason::NoDeclaredCover,
        ),
        (
            BookCoverFailure::MalformedDeclaration,
            CoverUnavailableReason::InvalidSource,
        ),
        (
            BookCoverFailure::AmbiguousDeclaration,
            CoverUnavailableReason::InvalidSource,
        ),
        (
            BookCoverFailure::MissingTarget,
            CoverUnavailableReason::InvalidSource,
        ),
        (
            BookCoverFailure::NonImageTarget,
            CoverUnavailableReason::UnsupportedFormat,
        ),
        (
            BookCoverFailure::ExternalTarget,
            CoverUnavailableReason::InvalidSource,
        ),
        (
            BookCoverFailure::SourceUnavailable,
            CoverUnavailableReason::InvalidSource,
        ),
        (
            BookCoverFailure::ExceedsByteLimit,
            CoverUnavailableReason::SourceLimit,
        ),
        (
            BookCoverFailure::UnsupportedPackageVersion,
            CoverUnavailableReason::UnsupportedFormat,
        ),
    ] {
        let (actual, message) = crate::cover_images::localized_cover_failure(failure);
        assert_eq!(actual, expected, "fallback for {failure:?}");
        assert!(message.starts_with("Bìa: "), "localized {failure:?}");
        assert!(
            crate::cover_images::localized_unavailable_reason(actual).starts_with("Bìa: "),
            "status line for {failure:?}"
        );
    }
}
