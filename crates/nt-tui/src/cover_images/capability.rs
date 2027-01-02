use super::{CapabilityState, CapabilityStatus, CellPixelSize, ImageProtocol, PROTOCOL_CAPACITY};
use std::time::Instant;

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CapabilityReply {
    PrimaryDeviceAttributes { sixel_supported: bool },
    CellPixelSize(CellPixelSize),
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ReplyOutcome {
    Applied(CapabilityReply),
    Late(CapabilityReply),
    Ignored(CapabilityReply),
    Rejected,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct UnixProbeOutcome {
    pub(crate) protocol: Option<ImageProtocol>,
    pub(crate) cell_pixel_size: Option<CellPixelSize>,
    pub(crate) saw_da1: bool,
}

#[cfg(test)]
pub(crate) fn apply_reply(
    state: &mut CapabilityState,
    candidate: &[u8],
    received_at: Instant,
) -> ReplyOutcome {
    if candidate.len() > PROTOCOL_CAPACITY || received_at < state.query_started_at {
        return ReplyOutcome::Rejected;
    }
    if parse_reply(candidate).is_none() {
        return ReplyOutcome::Rejected;
    }

    state.protocol_buffer[..candidate.len()].copy_from_slice(candidate);
    state.protocol_len = candidate.len();
    apply_buffered_reply(state, received_at)
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub(crate) fn apply_buffered_reply(
    state: &mut CapabilityState,
    received_at: Instant,
) -> ReplyOutcome {
    let len = state.protocol_len;
    if len > PROTOCOL_CAPACITY || received_at < state.query_started_at {
        return ReplyOutcome::Rejected;
    }

    let Some(reply) = parse_reply(&state.protocol_buffer[..len]) else {
        return ReplyOutcome::Rejected;
    };

    if received_at > state.deadline {
        state.late_reply = true;
        if !is_ready(state)
            && matches!(
                state.state,
                CapabilityStatus::Pending
                    | CapabilityStatus::SixelSupported
                    | CapabilityStatus::KittySupported
            )
        {
            state.state = CapabilityStatus::TimedOut;
        }
        return ReplyOutcome::Late(reply);
    }

    if matches!(
        state.state,
        CapabilityStatus::TimedOut | CapabilityStatus::QueryError
    ) {
        return ReplyOutcome::Ignored(reply);
    }

    match reply {
        CapabilityReply::PrimaryDeviceAttributes { sixel_supported } => {
            state.state = if sixel_supported {
                CapabilityStatus::SixelSupported
            } else {
                CapabilityStatus::Unsupported
            };
        }
        CapabilityReply::CellPixelSize(size) => {
            state.cell_pixel_size = Some(size);
        }
    }

    ReplyOutcome::Applied(reply)
}

pub(crate) const fn is_ready(state: &CapabilityState) -> bool {
    matches!(
        state.state,
        CapabilityStatus::SixelSupported | CapabilityStatus::KittySupported
    ) && state.cell_pixel_size.is_some()
}

pub(crate) const fn active_protocol(state: &CapabilityState) -> Option<ImageProtocol> {
    if !is_ready(state) {
        return None;
    }
    match state.state {
        CapabilityStatus::KittySupported => Some(ImageProtocol::Kitty),
        CapabilityStatus::SixelSupported => Some(ImageProtocol::Sixel),
        _ => None,
    }
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn has_complete_da1_reply(bytes: &[u8]) -> bool {
    let mut i = 0;
    while i + 3 < bytes.len() {
        if bytes[i] == 0x1b && bytes[i + 1] == b'[' && bytes[i + 2] == b'?' {
            let mut j = i + 3;
            while j < bytes.len() && (bytes[j].is_ascii_digit() || bytes[j] == b';') {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'c' && j > i + 3 {
                return true;
            }
        }
        i += 1;
    }
    false
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn parse_unix_probe_bytes(
    bytes: &[u8],
    fallback_cell: Option<CellPixelSize>,
) -> UnixProbeOutcome {
    let mut kitty_supported = false;
    let mut sixel_supported = false;
    let mut saw_da1 = false;
    let mut cell_pixel_size = None;

    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != 0x1b || i + 1 >= bytes.len() {
            i += 1;
            continue;
        }
        match bytes[i + 1] {
            b'_' if bytes.get(i + 2) == Some(&b'G') => {
                // Kitty Graphics APC reply: ESC _ G <params> ; <status> ESC \
                let body_start = i + 3;
                let mut end = body_start;
                let mut terminated = false;
                while end + 1 < bytes.len() {
                    if bytes[end] == 0x1b && bytes[end + 1] == b'\\' {
                        terminated = true;
                        break;
                    }
                    end += 1;
                }
                if terminated {
                    if parse_kitty_graphics_ok(&bytes[body_start..end]) {
                        kitty_supported = true;
                    }
                    i = end + 2;
                    continue;
                }
            }
            b'[' => {
                let mut end = i + 2;
                while end < bytes.len() && !(0x40..=0x7e).contains(&bytes[end]) {
                    end += 1;
                }
                if end < bytes.len() {
                    let seq = &bytes[i..=end];
                    if let Some(reply) = parse_reply(seq) {
                        match reply {
                            CapabilityReply::PrimaryDeviceAttributes { sixel_supported: s } => {
                                saw_da1 = true;
                                sixel_supported |= s;
                            }
                            CapabilityReply::CellPixelSize(size) => {
                                cell_pixel_size = Some(size);
                            }
                        }
                    }
                    i = end + 1;
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }

    let protocol = if kitty_supported {
        Some(ImageProtocol::Kitty)
    } else if sixel_supported {
        Some(ImageProtocol::Sixel)
    } else {
        None
    };

    UnixProbeOutcome {
        protocol,
        cell_pixel_size: cell_pixel_size.or(fallback_cell),
        saw_da1,
    }
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn parse_kitty_graphics_ok(body: &[u8]) -> bool {
    let Some(semi) = body.iter().position(|&b| b == b';') else {
        return false;
    };
    let params = &body[..semi];
    let status = &body[semi + 1..];
    if status != b"OK" {
        return false;
    }
    params.split(|&b| b == b',').any(|kv| kv == b"i=31")
}

fn parse_reply(candidate: &[u8]) -> Option<CapabilityReply> {
    if candidate.starts_with(b"\x1b[?") {
        parse_primary_device_attributes(candidate)
    } else {
        parse_cell_pixel_size(candidate)
    }
}

fn parse_primary_device_attributes(candidate: &[u8]) -> Option<CapabilityReply> {
    let parameters = candidate.strip_prefix(b"\x1b[?")?.strip_suffix(b"c")?;
    if parameters.is_empty() {
        return None;
    }

    let mut sixel_supported = false;
    for parameter in parameters.split(|byte| *byte == b';') {
        if parse_decimal_u16(parameter)? == 4 {
            sixel_supported = true;
        }
    }

    Some(CapabilityReply::PrimaryDeviceAttributes { sixel_supported })
}

fn parse_cell_pixel_size(candidate: &[u8]) -> Option<CapabilityReply> {
    let parameters = candidate.strip_prefix(b"\x1b[")?.strip_suffix(b"t")?;
    let mut fields = parameters.split(|byte| *byte == b';');

    if fields.next()? != b"6" {
        return None;
    }

    let height = parse_decimal_u16(fields.next()?)?;
    let width = parse_decimal_u16(fields.next()?)?;
    if fields.next().is_some() {
        return None;
    }

    Some(CapabilityReply::CellPixelSize(CellPixelSize::new(
        width, height,
    )?))
}

fn parse_decimal_u16(digits: &[u8]) -> Option<u16> {
    if digits.is_empty() {
        return None;
    }

    let mut value = 0u16;
    for digit in digits {
        if !digit.is_ascii_digit() {
            return None;
        }
        value = value
            .checked_mul(10)?
            .checked_add(u16::from(*digit - b'0'))?;
    }
    Some(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn pending_state() -> (Instant, CapabilityState) {
        let started = Instant::now();
        let state = CapabilityState::pending(started).expect("500 ms deadline");
        (started, state)
    }

    #[test]
    fn t401_da1_requires_complete_parameter_four() {
        let (started, mut state) = pending_state();
        let response = b"\x1b[?1;4;6c";
        assert_eq!(
            apply_reply(&mut state, response, started),
            ReplyOutcome::Applied(CapabilityReply::PrimaryDeviceAttributes {
                sixel_supported: true
            })
        );
        assert_eq!(state.state, CapabilityStatus::SixelSupported);
        assert!(!state.late_reply);

        let (started, mut state) = pending_state();
        let response = b"\x1b[?14;1c";
        assert_eq!(
            apply_reply(&mut state, response, started),
            ReplyOutcome::Applied(CapabilityReply::PrimaryDeviceAttributes {
                sixel_supported: false
            })
        );
        assert_eq!(state.state, CapabilityStatus::Unsupported);
        assert!(!is_ready(&state));
    }

    #[test]
    fn t401_da1_accepts_parameter_four_in_any_complete_position() {
        let (started, mut state) = pending_state();
        assert!(matches!(
            apply_reply(&mut state, b"\x1b[?0;6;4c", started),
            ReplyOutcome::Applied(CapabilityReply::PrimaryDeviceAttributes {
                sixel_supported: true
            })
        ));
        assert_eq!(state.state, CapabilityStatus::SixelSupported);
    }

    #[test]
    fn t402_cell_size_maps_wire_height_width_to_width_height() {
        let (started, mut state) = pending_state();
        assert_eq!(
            apply_reply(&mut state, b"\x1b[6;24;8t", started),
            ReplyOutcome::Applied(CapabilityReply::CellPixelSize(
                CellPixelSize::new(8, 24).expect("positive cell size")
            ))
        );
        let size = state.cell_pixel_size.expect("cell size stored");
        assert_eq!(size.width(), 8);
        assert_eq!(size.height(), 24);
        assert_eq!(state.state, CapabilityStatus::Pending);
        assert!(!is_ready(&state));
    }

    #[test]
    fn t402_da1_and_cell_replies_can_arrive_in_either_order() {
        let (started, mut state) = pending_state();
        assert!(matches!(
            apply_reply(&mut state, b"\x1b[6;16;9t", started),
            ReplyOutcome::Applied(CapabilityReply::CellPixelSize(_))
        ));
        assert!(!is_ready(&state));
        assert!(matches!(
            apply_reply(&mut state, b"\x1b[?4c", started),
            ReplyOutcome::Applied(CapabilityReply::PrimaryDeviceAttributes {
                sixel_supported: true
            })
        ));
        assert!(is_ready(&state));

        let (started, mut state) = pending_state();
        apply_reply(&mut state, b"\x1b[?4c", started);
        assert!(!is_ready(&state));
        apply_reply(&mut state, b"\x1b[6;16;9t", started);
        assert!(is_ready(&state));
    }

    #[test]
    fn t402_rejects_malformed_incomplete_zero_and_overflow_replies() {
        let malformed: &[&[u8]] = &[
            b"",
            b"\x1b[?4",
            b"\x1b[?4x",
            b"\x1b[4c",
            b"\x1b[?;4c",
            b"\x1b[?4;;6c",
            b"\x1b[?65536;4c",
            b"\x1b[6;0;8t",
            b"\x1b[6;16;0t",
            b"\x1b[6;16t",
            b"\x1b[6;16;8;1t",
            b"\x1b[6;65536;8t",
            b"\x1b[6;16;65536t",
            b"\x1b[6;16;8T",
            b"\x1b[6;16;8t\n",
        ];

        for candidate in malformed {
            let (started, mut state) = pending_state();
            assert_eq!(
                apply_reply(&mut state, candidate, started),
                ReplyOutcome::Rejected,
                "candidate should be rejected: {candidate:?}"
            );
            assert_eq!(state.state, CapabilityStatus::Pending);
            assert_eq!(state.protocol_len, 0);
            assert_eq!(state.cell_pixel_size, None);
            assert!(!state.late_reply);
        }
    }

    #[test]
    fn t402_accepts_exactly_96_bytes_and_rejects_97_before_copying() {
        let (started, mut state) = pending_state();
        let mut candidate = [0u8; PROTOCOL_CAPACITY];
        candidate[..3].copy_from_slice(b"\x1b[?");
        let mut len = 3;
        candidate[len] = b'4';
        len += 1;
        for index in 1..46 {
            candidate[len] = b';';
            len += 1;
            if index == 1 {
                candidate[len..len + 2].copy_from_slice(b"10");
                len += 2;
            } else {
                candidate[len] = b'4';
                len += 1;
            }
        }
        candidate[len] = b'c';
        len += 1;
        assert_eq!(len, PROTOCOL_CAPACITY);
        assert!(matches!(
            apply_reply(&mut state, &candidate, started),
            ReplyOutcome::Applied(CapabilityReply::PrimaryDeviceAttributes {
                sixel_supported: true
            })
        ));
        assert_eq!(state.protocol_len, PROTOCOL_CAPACITY);
        assert_eq!(&state.protocol_buffer[..PROTOCOL_CAPACITY], &candidate);

        let (started, mut state) = pending_state();
        let oversized = [b' '; PROTOCOL_CAPACITY + 1];
        assert_eq!(
            apply_reply(&mut state, &oversized, started),
            ReplyOutcome::Rejected
        );
        assert_eq!(state.protocol_len, 0);
        assert_eq!(state.protocol_buffer, [0; PROTOCOL_CAPACITY]);
    }

    #[test]
    fn t402_deadline_is_500_ms_and_exact_boundary_is_timely() {
        let started = Instant::now();
        let mut state = CapabilityState::pending(started).expect("deadline within range");

        assert_eq!(
            state.deadline.duration_since(started),
            Duration::from_millis(500)
        );
        let deadline = state.deadline;
        assert!(matches!(
            apply_reply(&mut state, b"\x1b[?4c", deadline),
            ReplyOutcome::Applied(CapabilityReply::PrimaryDeviceAttributes {
                sixel_supported: true
            })
        ));
        assert!(!state.late_reply);
    }

    #[test]
    fn t402_valid_late_reply_times_out_without_readiness() {
        let (_started, mut state) = pending_state();
        let late_at = state.deadline + Duration::from_nanos(1);
        assert!(matches!(
            apply_reply(&mut state, b"\x1b[?4c", late_at),
            ReplyOutcome::Late(CapabilityReply::PrimaryDeviceAttributes {
                sixel_supported: true
            })
        ));
        assert_eq!(state.state, CapabilityStatus::TimedOut);
        assert!(state.late_reply);
        assert!(!is_ready(&state));
    }

    #[test]
    fn t402_late_second_reply_cannot_complete_an_expired_probe() {
        let (started, mut state) = pending_state();
        apply_reply(&mut state, b"\x1b[?4c", started);
        assert_eq!(state.state, CapabilityStatus::SixelSupported);
        let late_at = state.deadline + Duration::from_nanos(1);
        assert!(matches!(
            apply_reply(&mut state, b"\x1b[6;16;8t", late_at),
            ReplyOutcome::Late(CapabilityReply::CellPixelSize(_))
        ));
        assert_eq!(state.state, CapabilityStatus::TimedOut);
        assert_eq!(state.cell_pixel_size, None);
        assert!(state.late_reply);
        assert!(!is_ready(&state));
    }

    #[test]
    fn t402_reply_before_query_start_is_rejected() {
        let (started, mut state) = pending_state();
        let before_start = started - Duration::from_nanos(1);
        assert_eq!(
            apply_reply(&mut state, b"\x1b[?4c", before_start),
            ReplyOutcome::Rejected
        );
        assert_eq!(state.state, CapabilityStatus::Pending);
        assert_eq!(state.protocol_len, 0);
    }

    #[test]
    fn t402_pending_rejects_a_start_time_without_room_for_deadline() {
        fn from_nanos(nanos: u128) -> Duration {
            Duration::new(
                u64::try_from(nanos / 1_000_000_000).expect("seconds fit Duration"),
                (nanos % 1_000_000_000) as u32,
            )
        }

        let base = Instant::now();
        let mut low = 0u128;
        let mut high = Duration::MAX.as_nanos();
        while low < high {
            let middle = low + (high - low).div_ceil(2);
            if base.checked_add(from_nanos(middle)).is_some() {
                low = middle;
            } else {
                high = middle - 1;
            }
        }

        let half_second = Duration::from_millis(250).as_nanos();
        assert!(low > half_second);
        let near_limit = base
            .checked_add(from_nanos(low - half_second))
            .expect("near-limit start");
        assert!(CapabilityState::pending(near_limit).is_none());
    }

    #[test]
    fn unix_probe_parses_kitty_and_cell_size_for_kitty_and_ghostty() {
        let reply = b"\x1b_Gi=31;OK\x1b\\\x1b[6;22;11t\x1b[?62;22c";
        assert!(has_complete_da1_reply(reply));
        let parsed = parse_unix_probe_bytes(reply, CellPixelSize::new(8, 16));
        assert_eq!(parsed.protocol, Some(ImageProtocol::Kitty));
        assert_eq!(parsed.cell_pixel_size, CellPixelSize::new(11, 22));
        assert!(parsed.saw_da1);
    }

    #[test]
    fn unix_probe_prefers_kitty_when_both_kitty_and_sixel_are_reported() {
        let reply = b"\x1b_Gi=31;OK\x1b\\\x1b[?62;4;22c";
        let fallback = CellPixelSize::new(9, 18);
        let parsed = parse_unix_probe_bytes(reply, fallback);
        assert_eq!(parsed.protocol, Some(ImageProtocol::Kitty));
        assert_eq!(parsed.cell_pixel_size, fallback);
        assert!(parsed.saw_da1);
    }

    #[test]
    fn unix_probe_selects_sixel_and_uses_window_size_fallback_without_16t() {
        let reply = b"\x1b[?62;4;15;22c";
        let fallback = CellPixelSize::new(10, 20);
        let parsed = parse_unix_probe_bytes(reply, fallback);
        assert_eq!(parsed.protocol, Some(ImageProtocol::Sixel));
        assert_eq!(parsed.cell_pixel_size, fallback);
        assert!(parsed.saw_da1);
    }

    #[test]
    fn unix_probe_reports_unsupported_for_plain_vt_and_rejects_partial_da1() {
        assert!(!has_complete_da1_reply(b"\x1b[?62;4"));
        let parsed = parse_unix_probe_bytes(b"\x1b[?62;22c", CellPixelSize::new(8, 16));
        assert_eq!(parsed.protocol, None);
        assert!(parsed.saw_da1);
    }
}
