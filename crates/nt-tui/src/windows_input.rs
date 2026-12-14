use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use crossterm_winapi::{Console, ConsoleMode, EventFlags, Handle, InputRecord, KeyEventRecord};
use std::collections::HashSet;
use std::io;
use std::time::{Duration, Instant};

const VK_BACK: u16 = 0x08;
const VK_TAB: u16 = 0x09;
const VK_RETURN: u16 = 0x0d;
const VK_ESCAPE: u16 = 0x1b;
const VK_SPACE: u16 = 0x20;
const VK_PRIOR: u16 = 0x21;
const VK_NEXT: u16 = 0x22;
const VK_END: u16 = 0x23;
const VK_HOME: u16 = 0x24;
const VK_LEFT: u16 = 0x25;
const VK_UP: u16 = 0x26;
const VK_RIGHT: u16 = 0x27;
const VK_DOWN: u16 = 0x28;
const VK_INSERT: u16 = 0x2d;
const VK_DELETE: u16 = 0x2e;
const VK_F1: u16 = 0x70;
const VK_F24: u16 = 0x87;

const SHIFT_PRESSED: u32 = 0x0010;
const ALT_PRESSED: u32 = 0x0003;
const CONTROL_PRESSED: u32 = 0x000c;
const ENHANCED_KEY: u32 = 0x0100;
const WAIT_OBJECT_0: u32 = 0;
const WAIT_TIMEOUT: u32 = 258;
const WAIT_FAILED: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct PhysicalKey {
    virtual_key: u16,
    scan_code: u16,
    enhanced: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct NativeKeyEvent {
    key_down: bool,
    repeat_count: u16,
    virtual_key: u16,
    scan_code: u16,
    unicode: u32,
    modifiers: KeyModifiers,
    enhanced: bool,
}

impl From<KeyEventRecord> for NativeKeyEvent {
    fn from(record: KeyEventRecord) -> Self {
        let control_state = record.control_key_state;
        let mut modifiers = KeyModifiers::NONE;
        if control_state.has_state(SHIFT_PRESSED) {
            modifiers.insert(KeyModifiers::SHIFT);
        }
        if control_state.has_state(ALT_PRESSED) {
            modifiers.insert(KeyModifiers::ALT);
        }
        if control_state.has_state(CONTROL_PRESSED) {
            modifiers.insert(KeyModifiers::CONTROL);
        }

        let enhanced = control_state.has_state(ENHANCED_KEY);
        Self {
            key_down: record.key_down,
            repeat_count: record.repeat_count,
            virtual_key: record.virtual_key_code,
            scan_code: record.virtual_scan_code,
            unicode: u32::from(record.u_char),
            modifiers,
            enhanced,
        }
    }
}

impl NativeKeyEvent {
    fn key_code(self) -> Option<KeyCode> {
        let code = match self.virtual_key {
            VK_BACK => KeyCode::Backspace,
            VK_TAB if self.modifiers.contains(KeyModifiers::SHIFT) => KeyCode::BackTab,
            VK_TAB => KeyCode::Tab,
            VK_RETURN => KeyCode::Enter,
            VK_ESCAPE => KeyCode::Esc,
            VK_SPACE => KeyCode::Char(' '),
            VK_PRIOR => KeyCode::PageUp,
            VK_NEXT => KeyCode::PageDown,
            VK_END => KeyCode::End,
            VK_HOME => KeyCode::Home,
            VK_LEFT => KeyCode::Left,
            VK_UP => KeyCode::Up,
            VK_RIGHT => KeyCode::Right,
            VK_DOWN => KeyCode::Down,
            VK_INSERT => KeyCode::Insert,
            VK_DELETE => KeyCode::Delete,
            VK_F1..=VK_F24 => KeyCode::F((self.virtual_key - VK_F1 + 1) as u8),
            0x41..=0x5a
                if self.modifiers.contains(KeyModifiers::CONTROL)
                    && !self.modifiers.contains(KeyModifiers::ALT) =>
            {
                KeyCode::Char((self.virtual_key as u8 as char).to_ascii_lowercase())
            }
            _ => {
                let scalar = self.unicode;
                if scalar == 0 {
                    return None;
                }
                KeyCode::Char(char::from_u32(scalar)?)
            }
        };
        Some(code)
    }

    fn identity(self) -> PhysicalKey {
        PhysicalKey {
            virtual_key: self.virtual_key,
            scan_code: self.scan_code,
            enhanced: self.enhanced,
        }
    }
}

#[derive(Default)]
struct WindowsKeyState {
    physical_down: HashSet<PhysicalKey>,
    down_at_focus_gain: HashSet<u16>,
}

#[derive(Default)]
struct WindowsSurrogateBuffer {
    pending: Option<u16>,
}

impl WindowsSurrogateBuffer {
    fn convert(&mut self, native: NativeKeyEvent, event: Option<KeyEvent>) -> Option<KeyEvent> {
        if let Some(event) = event {
            self.pending = None;
            return Some(event);
        }

        if !(0xd800..=0xdfff).contains(&native.unicode) {
            return None;
        }

        let unit = native.unicode as u16;
        let Some(previous) = self.pending.take() else {
            self.pending = Some(unit);
            return None;
        };

        char::decode_utf16([previous, unit])
            .next()?
            .ok()
            .map(|character| KeyEvent::new(KeyCode::Char(character), native.modifiers))
    }
}

impl WindowsKeyState {
    fn process_key(
        &mut self,
        native: NativeKeyEvent,
        is_virtual_key_down: impl Fn(u16) -> bool,
    ) -> Option<KeyEvent> {
        let identity = native.identity();
        let kind = if native.key_down {
            let already_down = self.down_at_focus_gain.contains(&native.virtual_key)
                || self
                    .physical_down
                    .iter()
                    .any(|pressed| pressed.virtual_key == native.virtual_key);
            self.physical_down.insert(identity);

            if already_down || native.repeat_count > 1 {
                KeyEventKind::Repeat
            } else {
                KeyEventKind::Press
            }
        } else {
            // Terminal input may omit the scan code on one half of a key pair.
            // Keep known physical scans and main/keypad identities distinct.
            self.physical_down.retain(|pressed| {
                !(pressed.virtual_key == native.virtual_key
                    && pressed.enhanced == native.enhanced
                    && (pressed.scan_code == native.scan_code
                        || pressed.scan_code == 0
                        || native.scan_code == 0))
            });
            if self.down_at_focus_gain.contains(&native.virtual_key)
                && !is_virtual_key_down(native.virtual_key)
            {
                self.down_at_focus_gain.remove(&native.virtual_key);
            }
            KeyEventKind::Release
        };

        native
            .key_code()
            .map(|code| KeyEvent::new_with_kind(code, native.modifiers, kind))
    }

    fn reconcile_focus(&mut self, is_virtual_key_down: impl Fn(u16) -> bool) {
        let virtual_keys: HashSet<_> = self
            .physical_down
            .iter()
            .map(|pressed| pressed.virtual_key)
            .chain(self.down_at_focus_gain.iter().copied())
            .collect();

        self.physical_down.clear();
        self.down_at_focus_gain.clear();
        self.down_at_focus_gain.extend(
            virtual_keys
                .into_iter()
                .filter(|virtual_key| is_virtual_key_down(*virtual_key)),
        );
    }
}

use crate::cover_images::{CAPABILITY_DEADLINE, CoverController, PROTOCOL_CAPACITY};

const ESC_PROBE_WINDOW: Duration = Duration::from_millis(25);

#[derive(Clone, Copy)]
enum ProtocolInterceptState {
    Idle,
    SawEsc {
        native: NativeKeyEvent,
        started: Instant,
    },
    InCsi {
        esc: NativeKeyEvent,
        len: usize,
        started: Instant,
    },
    Replay {
        esc: NativeKeyEvent,
        len: usize,
        index: usize,
    },
}

enum ProtocolStep {
    Pass,
    Hold,
    Consumed,
    FlushEscThenCurrent(NativeKeyEvent),
    ReplayThenCurrent(NativeKeyEvent),
}

struct ProtocolReplyInterceptor {
    state: ProtocolInterceptState,
    suppress_release_char: Option<u32>,
}

impl Default for ProtocolReplyInterceptor {
    fn default() -> Self {
        Self {
            state: ProtocolInterceptState::Idle,
            suppress_release_char: None,
        }
    }
}

impl ProtocolReplyInterceptor {
    fn waiting_timeout(&self, now: Instant) -> Option<Duration> {
        match self.state {
            ProtocolInterceptState::Idle => None,
            ProtocolInterceptState::SawEsc { started, .. } => {
                Some(ESC_PROBE_WINDOW.saturating_sub(now.saturating_duration_since(started)))
            }
            ProtocolInterceptState::InCsi { started, .. } => {
                Some(CAPABILITY_DEADLINE.saturating_sub(now.saturating_duration_since(started)))
            }
            ProtocolInterceptState::Replay { .. } => Some(Duration::ZERO),
        }
    }

    fn take_expired(&mut self, now: Instant) -> Option<NativeKeyEvent> {
        if self.waiting_timeout(now) != Some(Duration::ZERO) {
            return None;
        }
        match self.state {
            ProtocolInterceptState::SawEsc { native, .. } => {
                self.state = ProtocolInterceptState::Idle;
                Some(native)
            }
            ProtocolInterceptState::InCsi { esc, len, .. } => {
                self.state = ProtocolInterceptState::Replay { esc, len, index: 0 };
                None
            }
            _ => None,
        }
    }

    fn next_replayed_key(
        &mut self,
        controller: &mut crate::cover_images::CoverController,
    ) -> Option<NativeKeyEvent> {
        let ProtocolInterceptState::Replay { esc, len, index } = self.state else {
            return None;
        };
        if index >= len {
            self.state = ProtocolInterceptState::Idle;
            controller.clear_protocol_sequence();
            return None;
        }
        let byte = controller.buffered_protocol_byte(index)?;
        if index + 1 == len {
            self.state = ProtocolInterceptState::Idle;
            controller.clear_protocol_sequence();
        } else {
            self.state = ProtocolInterceptState::Replay {
                esc,
                len,
                index: index + 1,
            };
        }
        if index == 0 {
            Some(esc)
        } else {
            Some(NativeKeyEvent {
                key_down: true,
                repeat_count: 1,
                virtual_key: 0,
                scan_code: 0,
                unicode: u32::from(byte),
                modifiers: KeyModifiers::NONE,
                enhanced: false,
            })
        }
    }

    fn feed_key(
        &mut self,
        native: NativeKeyEvent,
        now: Instant,
        controller: &mut crate::cover_images::CoverController,
    ) -> ProtocolStep {
        if !native.key_down {
            if let Some(expected) = self.suppress_release_char.take()
                && native.unicode == expected
                && native.virtual_key == 0
            {
                return ProtocolStep::Consumed;
            }
            return ProtocolStep::Pass;
        }
        let no_mods = native.modifiers == KeyModifiers::NONE;
        let replayable_byte = no_mods
            && native.virtual_key == 0
            && native.scan_code == 0
            && native.repeat_count == 1
            && !native.enhanced;
        let byte = (native.unicode <= 0x7f).then_some(native.unicode as u8);

        match self.state {
            ProtocolInterceptState::Idle => {
                if no_mods && byte == Some(0x1b) {
                    if !controller.start_protocol_sequence()
                        || controller.append_protocol_byte(0x1b).is_none()
                    {
                        return ProtocolStep::Pass;
                    }
                    self.state = ProtocolInterceptState::SawEsc {
                        native,
                        started: now,
                    };
                    self.suppress_release_char = Some(native.unicode);
                    ProtocolStep::Hold
                } else {
                    ProtocolStep::Pass
                }
            }
            ProtocolInterceptState::SawEsc {
                native: esc,
                started,
            } => {
                if replayable_byte && byte == Some(b'[') {
                    let Some(len) = controller.append_protocol_byte(b'[') else {
                        self.state = ProtocolInterceptState::Idle;
                        controller.clear_protocol_sequence();
                        return ProtocolStep::FlushEscThenCurrent(esc);
                    };
                    self.state = ProtocolInterceptState::InCsi { esc, len, started };
                    self.suppress_release_char = Some(native.unicode);
                    ProtocolStep::Consumed
                } else {
                    self.state = ProtocolInterceptState::Idle;
                    controller.clear_protocol_sequence();
                    ProtocolStep::FlushEscThenCurrent(esc)
                }
            }
            ProtocolInterceptState::InCsi { esc, len, started } => {
                let Some(b) = byte.filter(|b| replayable_byte && (0x20..=0x7e).contains(b)) else {
                    self.state = ProtocolInterceptState::Replay { esc, len, index: 0 };
                    return ProtocolStep::ReplayThenCurrent(native);
                };
                let Some(next_len) = controller.append_protocol_byte(b) else {
                    self.state = ProtocolInterceptState::Replay { esc, len, index: 0 };
                    return ProtocolStep::ReplayThenCurrent(native);
                };
                self.suppress_release_char = Some(native.unicode);
                if (0x40..=0x7e).contains(&b) {
                    if matches!(
                        controller.apply_buffered_protocol_reply(now),
                        crate::cover_images::ReplyOutcome::Rejected
                    ) {
                        self.state = ProtocolInterceptState::Replay {
                            esc,
                            len: next_len,
                            index: 0,
                        };
                    } else {
                        self.state = ProtocolInterceptState::Idle;
                        controller.clear_protocol_sequence();
                    }
                } else if eligible_reply_prefix(controller, next_len) {
                    self.state = ProtocolInterceptState::InCsi {
                        esc,
                        len: next_len,
                        started,
                    };
                } else {
                    self.state = ProtocolInterceptState::Replay {
                        esc,
                        len: next_len,
                        index: 0,
                    };
                }
                ProtocolStep::Consumed
            }
            ProtocolInterceptState::Replay { .. } => ProtocolStep::Pass,
        }
    }
}

// Mirrors the two complete reply grammars. Only partial prefixes that can
// still fit a valid completion are eligible for the longer input window.
fn eligible_reply_prefix(controller: &CoverController, len: usize) -> bool {
    let (da1, offset, fields_required) = match controller.buffered_protocol_byte(2) {
        Some(b'?') => (true, 3, 1),
        Some(b'6') if len == 3 => return true,
        Some(b'6') if controller.buffered_protocol_byte(3) == Some(b';') => (false, 4, 2),
        _ => return false,
    };
    let mut fields = 1usize;
    let mut value = None;
    for index in offset..len {
        match controller.buffered_protocol_byte(index) {
            Some(b';')
                if value.is_some_and(|v| da1 || v > 0) && (da1 || fields < fields_required) =>
            {
                fields += 1;
                value = None;
            }
            Some(digit @ b'0'..=b'9') => {
                let Some(next) = u16::checked_mul(value.unwrap_or(0), 10)
                    .and_then(|v| v.checked_add(u16::from(digit - b'0')))
                else {
                    return false;
                };
                value = Some(next);
            }
            _ => return false,
        }
    }
    let needs_digit = value.is_none_or(|v| !da1 && v == 0);
    let minimum_remaining =
        1 + usize::from(needs_digit) + 2 * fields_required.saturating_sub(fields);
    len + minimum_remaining <= PROTOCOL_CAPACITY
}

#[derive(Default)]
struct WindowsInputKeys {
    key_state: WindowsKeyState,
    surrogate_buffer: WindowsSurrogateBuffer,
    protocol: ProtocolReplyInterceptor,
    pending_native: Option<NativeKeyEvent>,
}

impl WindowsInputKeys {
    fn drain(
        &mut self,
        now: Instant,
        mut controller: Option<&mut CoverController>,
    ) -> Option<Event> {
        let mut expired_esc = self.protocol.take_expired(now);
        loop {
            if let Some(native) = expired_esc.take().or_else(|| {
                controller
                    .as_deref_mut()
                    .and_then(|cover| self.protocol.next_replayed_key(cover))
            }) {
                if let Some(event) = self.convert(native, true) {
                    return Some(event);
                }
                continue;
            }
            let native = self.pending_native.take()?;
            if let Some(event) = self.feed(native, now, controller.as_deref_mut()) {
                return Some(event);
            }
        }
    }

    fn feed(
        &mut self,
        native: NativeKeyEvent,
        now: Instant,
        controller: Option<&mut CoverController>,
    ) -> Option<Event> {
        let step = controller.map_or(ProtocolStep::Pass, |cover| {
            self.protocol.feed_key(native, now, cover)
        });
        match step {
            ProtocolStep::Hold | ProtocolStep::Consumed => None,
            ProtocolStep::FlushEscThenCurrent(esc) => {
                self.pending_native = Some(native);
                self.convert(esc, true)
            }
            ProtocolStep::ReplayThenCurrent(current) => {
                self.pending_native = Some(current);
                None
            }
            ProtocolStep::Pass => self.convert(native, false),
        }
    }

    fn convert(&mut self, native: NativeKeyEvent, replayed: bool) -> Option<Event> {
        let event = self.key_state.process_key(native, is_virtual_key_down);
        let converted = self.surrogate_buffer.convert(native, event).map(Event::Key);
        if replayed {
            let mut release = native;
            release.key_down = false;
            let _ = self.key_state.process_key(release, is_virtual_key_down);
        }
        converted
    }
}

pub(crate) struct WindowsInputReader {
    console: Console,
    input_handle: Handle,
    keys: WindowsInputKeys,
    mouse_left_down: bool,
    original_mode: u32,
}

impl WindowsInputReader {
    pub(crate) fn new() -> io::Result<Self> {
        let input = Handle::current_in_handle()?;
        let original_mode = ConsoleMode::from(input.clone()).mode()?;
        Ok(Self {
            console: Console::from(input.clone()),
            input_handle: input,
            keys: WindowsInputKeys::default(),
            mouse_left_down: false,
            original_mode,
        })
    }

    pub(crate) fn restore_input_mode(&self) -> io::Result<()> {
        ConsoleMode::from(self.input_handle.clone()).set_mode(self.original_mode)
    }

    pub(crate) fn enable_mouse_input(&self) -> io::Result<()> {
        const ENABLE_MOUSE_INPUT: u32 = 0x0010;
        const ENABLE_QUICK_EDIT: u32 = 0x0040;
        const ENABLE_EXTENDED_FLAGS: u32 = 0x0080;
        let input = ConsoleMode::from(self.input_handle.clone());
        input.set_mode(
            (input.mode()? | ENABLE_MOUSE_INPUT | ENABLE_EXTENDED_FLAGS) & !ENABLE_QUICK_EDIT,
        )
    }

    pub(crate) fn read_event(&mut self) -> io::Result<Event> {
        loop {
            if let Some(event) = self.read_event_timeout(Duration::MAX)? {
                return Ok(event);
            }
        }
    }

    pub(crate) fn read_event_timeout(&mut self, timeout: Duration) -> io::Result<Option<Event>> {
        self.read_event_timeout_inner(timeout, None)
    }

    pub(crate) fn read_event_timeout_with_cover(
        &mut self,
        timeout: Duration,
        controller: &mut crate::cover_images::CoverController,
    ) -> io::Result<Option<Event>> {
        self.read_event_timeout_inner(timeout, Some(controller))
    }

    fn read_event_timeout_inner(
        &mut self,
        timeout: Duration,
        mut controller: Option<&mut crate::cover_images::CoverController>,
    ) -> io::Result<Option<Event>> {
        let started = Instant::now();
        loop {
            let now = Instant::now();
            if let Some(event) = self.keys.drain(now, controller.as_deref_mut()) {
                return Ok(Some(event));
            }
            let remaining = timeout.saturating_sub(now.saturating_duration_since(started));
            let wait = self
                .keys
                .protocol
                .waiting_timeout(now)
                .map_or(remaining, |w| w.min(remaining));
            if !self.wait_for_input(wait)? {
                if let Some(event) = self.keys.drain(Instant::now(), controller.as_deref_mut()) {
                    return Ok(Some(event));
                }
                if started.elapsed() >= timeout {
                    return Ok(None);
                }
                continue;
            }

            let event = match self.console.read_single_input_event()? {
                InputRecord::KeyEvent(record) => {
                    let native = NativeKeyEvent::from(record);
                    let now = Instant::now();
                    // Input may become ready exactly as the prefix deadline expires.
                    // Drain older units first and retain this native event intact.
                    self.keys.pending_native = Some(native);
                    self.keys.drain(now, controller.as_deref_mut())
                }
                InputRecord::WindowBufferSizeEvent(size) => Some(Event::Resize(
                    size.size.x.max(0) as u16,
                    size.size.y.max(0) as u16,
                )),
                InputRecord::FocusEvent(focus) if focus.set_focus => {
                    self.keys.key_state.reconcile_focus(is_virtual_key_down);
                    Some(Event::FocusGained)
                }
                InputRecord::FocusEvent(_) => {
                    self.mouse_left_down = false;
                    Some(Event::FocusLost)
                }
                InputRecord::MouseEvent(mouse) => {
                    map_windows_mouse_event(&mut self.mouse_left_down, mouse)
                }
                InputRecord::MenuEvent(_) => None,
            };
            if event.is_some() {
                return Ok(event);
            }
        }
    }

    fn wait_for_input(&self, timeout: Duration) -> io::Result<bool> {
        let mut timeout_ms = timeout.as_millis();
        if !timeout.subsec_nanos().is_multiple_of(1_000_000) {
            timeout_ms += 1;
        }
        // `u32::MAX` means INFINITE to WaitForSingleObject, so reserve it.
        let timeout_ms = timeout_ms.min(u128::from(u32::MAX - 1)) as u32;
        let handle = *self.input_handle as *mut std::ffi::c_void;
        let result = unsafe { wait_for_single_object(handle, timeout_ms) };
        match result {
            WAIT_OBJECT_0 => Ok(true),
            WAIT_TIMEOUT => Ok(false),
            WAIT_FAILED => Err(io::Error::last_os_error()),
            _ => Err(io::Error::other("unexpected console input wait result")),
        }
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    #[link_name = "WaitForSingleObject"]
    fn wait_for_single_object(handle: *mut std::ffi::c_void, milliseconds: u32) -> u32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetAsyncKeyState(virtual_key: i32) -> i16;
}

// A double-clicked exe may be delegated to Windows Terminal without WT_SESSION.
// Only address the foreground host that owns this console.
pub(crate) fn toggle_terminal_fullscreen() -> bool {
    type Hwnd = *mut std::ffi::c_void;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetConsoleWindow() -> Hwnd;
    }
    #[repr(C)]
    struct GuiThreadInfo {
        size: u32,
        flags: u32,
        active: Hwnd,
        focus: Hwnd,
        other_windows: [Hwnd; 4],
        caret: [i32; 4],
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetGUIThreadInfo(thread: u32, info: *mut GuiThreadInfo) -> i32;
        fn GetClassNameW(window: Hwnd, name: *mut u16, capacity: i32) -> i32;
        fn GetAncestor(window: Hwnd, flags: u32) -> Hwnd;
        fn PostMessageW(window: Hwnd, message: u32, key: usize, data: isize) -> i32;
    }
    // SAFETY: GUITHREADINFO is a C record of integers and nullable handles.
    // All buffers live through their calls. Posted key messages contain no pointers.
    unsafe {
        let mut info: GuiThreadInfo = std::mem::zeroed();
        info.size = std::mem::size_of::<GuiThreadInfo>() as u32;
        if GetGUIThreadInfo(0, &mut info) == 0
            || info.focus.is_null()
            || info.active.is_null()
            || GetAncestor(info.focus, 2) != info.active
        {
            return false;
        }
        let console = GetConsoleWindow();
        const GA_ROOTOWNER: u32 = 3;
        if console.is_null() || GetAncestor(console, GA_ROOTOWNER) != info.active {
            return false;
        }
        let mut name = [0u16; 64];
        let len = GetClassNameW(info.active, name.as_mut_ptr(), name.len() as i32);
        if len <= 0 {
            return false;
        }
        let class = String::from_utf16_lossy(&name[..len as usize]);
        if class != "CASCADIA_HOSTING_WINDOW_CLASS"
            && !(class == "ConsoleWindowClass" && console == info.active)
        {
            return false;
        }
        const VK_RETURN: usize = 0x0d;
        // Post Alt+Enter (WM_SYSKEYDOWN/WM_SYSKEYUP with Alt context bit) so Windows Terminal
        // toggles fullscreen without colliding with the application's F11 Focus Mode shortcut.
        if class == "CASCADIA_HOSTING_WINDOW_CLASS" {
            PostMessageW(info.focus, 0x0104, VK_RETURN, 0x201c_0001) != 0
                && PostMessageW(
                    info.focus,
                    0x0105,
                    VK_RETURN,
                    0xe01c_0001u32 as i32 as isize,
                ) != 0
        } else {
            false
        }
    }
}

fn is_virtual_key_down(virtual_key: u16) -> bool {
    // The high bit reports the key's current down state. The low bit is deliberately ignored.
    unsafe { GetAsyncKeyState(virtual_key as i32) & i16::MIN != 0 }
}

fn map_windows_mouse_event(
    left_down: &mut bool,
    mouse: crossterm_winapi::MouseEvent,
) -> Option<Event> {
    map_mouse_record(
        left_down,
        mouse.event_flags,
        mouse.button_state.left_button(),
        mouse.button_state.scroll_up(),
        mouse.button_state.scroll_down(),
        mouse.control_key_state.has_state(SHIFT_PRESSED),
        mouse
            .control_key_state
            .has_state(CONTROL_PRESSED | ALT_PRESSED),
        mouse.mouse_position.x,
        mouse.mouse_position.y,
    )
}

#[allow(clippy::too_many_arguments)]
fn map_mouse_record(
    left_down: &mut bool,
    event_flags: EventFlags,
    left_button: bool,
    scroll_up: bool,
    scroll_down: bool,
    shift_pressed: bool,
    ctrl_or_alt_pressed: bool,
    x: i16,
    y: i16,
) -> Option<Event> {
    if x < 0 || y < 0 {
        if matches!(
            event_flags,
            EventFlags::PressOrRelease | EventFlags::DoubleClick
        ) {
            *left_down = left_button;
        }
        return None;
    }
    let column = x as u16;
    let row = y as u16;
    match event_flags {
        EventFlags::PressOrRelease | EventFlags::DoubleClick => {
            let was_down = std::mem::replace(left_down, left_button);
            let just_pressed = left_button && !was_down;
            if just_pressed && !shift_pressed && !ctrl_or_alt_pressed {
                Some(Event::Mouse(MouseEvent {
                    kind: MouseEventKind::Down(MouseButton::Left),
                    column,
                    row,
                    modifiers: KeyModifiers::NONE,
                }))
            } else {
                None
            }
        }
        EventFlags::MouseWheeled if !ctrl_or_alt_pressed => {
            let kind = if scroll_up {
                MouseEventKind::ScrollUp
            } else if scroll_down {
                MouseEventKind::ScrollDown
            } else {
                return None;
            };
            Some(Event::Mouse(MouseEvent {
                kind,
                column,
                row,
                modifiers: KeyModifiers::NONE,
            }))
        }
        EventFlags::MouseMoved if !left_button && !shift_pressed && !ctrl_or_alt_pressed => {
            Some(Event::Mouse(MouseEvent {
                kind: MouseEventKind::Moved,
                column,
                row,
                modifiers: KeyModifiers::NONE,
            }))
        }
        EventFlags::MouseWheeled
        | EventFlags::MouseMoved
        | EventFlags::MouseHwheeled
        | EventFlags::Unknown => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        NativeKeyEvent, VK_DOWN, VK_ESCAPE, VK_NEXT, VK_PRIOR, VK_RETURN, VK_TAB, WindowsKeyState,
    };
    use crate::input::{UiAction, dispatch_event};
    use crate::navigation::Screen;
    use crate::state::{AppState, FocusRegion};
    use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers};

    fn native_key(
        virtual_key: u16,
        scan_code: u16,
        enhanced: bool,
        key_down: bool,
        repeat_count: u16,
        modifiers: KeyModifiers,
    ) -> NativeKeyEvent {
        NativeKeyEvent {
            key_down,
            repeat_count,
            virtual_key,
            scan_code,
            unicode: 0,
            modifiers,
            enhanced,
        }
    }

    fn kind(state: &mut WindowsKeyState, key: NativeKeyEvent) -> KeyEventKind {
        state
            .process_key(key, |_| false)
            .expect("key should map to a TUI event")
            .kind
    }

    #[test]
    fn keypad_enter_release_does_not_clear_main_enter() {
        let mut state = WindowsKeyState::default();
        let main_enter = native_key(VK_RETURN, 0x1c, false, true, 1, KeyModifiers::NONE);
        let keypad_enter = native_key(VK_RETURN, 0x1c, true, true, 1, KeyModifiers::NONE);
        let keypad_release = native_key(VK_RETURN, 0x1c, true, false, 1, KeyModifiers::NONE);
        let main_repeat = native_key(VK_RETURN, 0x1c, false, true, 2, KeyModifiers::NONE);
        let main_release = native_key(VK_RETURN, 0x1c, false, false, 1, KeyModifiers::NONE);

        assert_eq!(kind(&mut state, main_enter), KeyEventKind::Press);
        let keypad_event = state
            .process_key(keypad_enter, |_| false)
            .expect("keypad Enter maps");
        assert_eq!(keypad_event.kind, KeyEventKind::Repeat);
        assert!(keypad_event.state.is_empty());
        assert_eq!(kind(&mut state, keypad_release), KeyEventKind::Release);
        assert_eq!(kind(&mut state, main_repeat), KeyEventKind::Repeat);
        assert_eq!(kind(&mut state, main_release), KeyEventKind::Release);
        assert_eq!(kind(&mut state, main_enter), KeyEventKind::Press);
    }

    #[test]
    fn page_up_and_page_down_records_keep_their_scroll_keycodes() {
        let mut state = WindowsKeyState::default();
        let page_up = state
            .process_key(
                native_key(VK_PRIOR, 0x49, true, true, 1, KeyModifiers::NONE),
                |_| false,
            )
            .expect("PageUp record maps");
        let page_down = state
            .process_key(
                native_key(VK_NEXT, 0x51, true, true, 1, KeyModifiers::NONE),
                |_| false,
            )
            .expect("PageDown record maps");

        assert_eq!(page_up.code, KeyCode::PageUp);
        assert_eq!(page_down.code, KeyCode::PageDown);
    }

    #[test]
    fn focus_gain_preserves_held_keys_and_clears_keys_released_while_away() {
        let mut state = WindowsKeyState::default();
        let enter = native_key(VK_RETURN, 0x1c, false, true, 1, KeyModifiers::NONE);
        let enter_repeat = native_key(VK_RETURN, 0x1c, false, true, 2, KeyModifiers::NONE);

        assert_eq!(kind(&mut state, enter), KeyEventKind::Press);
        state.reconcile_focus(|virtual_key| virtual_key == VK_RETURN);
        assert_eq!(kind(&mut state, enter_repeat), KeyEventKind::Repeat);

        state.reconcile_focus(|_| false);
        assert_eq!(kind(&mut state, enter), KeyEventKind::Press);
    }

    #[test]
    fn utf16_surrogate_pair_preserves_a_non_bmp_character() {
        use super::WindowsSurrogateBuffer;

        let mut buffer = WindowsSurrogateBuffer::default();
        let mut high = native_key(0x41, 0x1e, false, true, 1, KeyModifiers::NONE);
        high.unicode = 0xd83d;
        let low = NativeKeyEvent {
            unicode: 0xde00,
            ..high
        };

        assert!(buffer.convert(high, None).is_none());
        let event = buffer
            .convert(low, None)
            .expect("surrogate pair maps to one key event");
        assert_eq!(event.code, KeyCode::Char('😀'));
        assert_eq!(event.kind, KeyEventKind::Press);
    }

    #[test]
    fn altgr_c_preserves_unicode_and_does_not_shutdown_or_open_a_route() {
        let mut key_state = WindowsKeyState::default();
        let mut app = AppState::default();
        let mut altgr_c = native_key(
            0x43,
            0x2e,
            false,
            true,
            1,
            KeyModifiers::CONTROL | KeyModifiers::ALT,
        );
        altgr_c.unicode = 'ć' as u32;

        let event = key_state
            .process_key(altgr_c, |_| false)
            .expect("AltGr+C should retain its printable Unicode key");
        assert_eq!(event.code, KeyCode::Char('ć'));
        assert_eq!(event.modifiers, KeyModifiers::CONTROL | KeyModifiers::ALT);
        assert_eq!(event.kind, KeyEventKind::Press);
        assert_eq!(
            dispatch_event(&mut app, &Event::Key(event), None, None),
            UiAction::None
        );
        assert_eq!(app.current_screen(), Screen::Welcome);
        assert_eq!(app.selected_screen(), Screen::Welcome);
    }

    #[test]
    fn genuine_ctrl_c_still_requests_shutdown() {
        let mut key_state = WindowsKeyState::default();
        let mut app = AppState::default();
        let mut ctrl_c = native_key(0x43, 0x2e, false, true, 1, KeyModifiers::CONTROL);
        ctrl_c.unicode = 0x03;

        let event = key_state
            .process_key(ctrl_c, |_| false)
            .expect("Ctrl+C should map to the shell shutdown event");
        assert_eq!(event.code, KeyCode::Char('c'));
        assert_eq!(
            dispatch_event(&mut app, &Event::Key(event), None, None),
            UiAction::Shutdown
        );
    }

    #[test]
    fn unmapped_key_release_still_clears_physical_key_state() {
        let mut state = WindowsKeyState::default();
        let mut letter = native_key(0x41, 0x1e, false, true, 1, KeyModifiers::NONE);
        letter.unicode = 'a' as u32;
        assert_eq!(kind(&mut state, letter), KeyEventKind::Press);

        letter.key_down = false;
        letter.unicode = 0;
        assert!(state.process_key(letter, |_| false).is_none());

        letter.key_down = true;
        letter.unicode = 'a' as u32;
        assert_eq!(kind(&mut state, letter), KeyEventKind::Press);
    }

    #[test]
    fn repeat_count_and_tab_shift_keep_activation_single_and_focus_stable() {
        let mut state = WindowsKeyState::default();
        let mut app = AppState::default();
        app.set_workspace_open(true);
        app.set_terminal_size(160, 45);
        app.navigate_to(Screen::Overview);
        let tab = native_key(VK_TAB, 0x0f, false, true, 1, KeyModifiers::NONE);
        let repeated_tab = native_key(VK_TAB, 0x0f, false, true, 2, KeyModifiers::NONE);
        let first = state.process_key(tab, |_| false).expect("Tab maps");
        assert_eq!(first.kind, KeyEventKind::Press);
        assert_eq!(
            dispatch_event(&mut app, &Event::Key(first), None, None),
            UiAction::None
        );
        assert_eq!(app.focus_region(), FocusRegion::Exit);

        let repeat = state
            .process_key(repeated_tab, |_| false)
            .expect("repeated Tab maps");
        assert_eq!(repeat.kind, KeyEventKind::Repeat);
        assert_eq!(
            dispatch_event(&mut app, &Event::Key(repeat), None, None),
            UiAction::None
        );
        assert_eq!(app.focus_region(), FocusRegion::Exit);

        let tab_release = native_key(VK_TAB, 0x0f, false, false, 1, KeyModifiers::NONE);
        let release = state
            .process_key(tab_release, |_| false)
            .expect("Tab release maps");
        assert_eq!(release.kind, KeyEventKind::Release);

        let shifted_tab = native_key(VK_TAB, 0x0f, false, true, 1, KeyModifiers::SHIFT);
        let back_tab = state
            .process_key(shifted_tab, |_| false)
            .expect("Shift+Tab maps");
        assert_eq!(back_tab.code, KeyCode::BackTab);
        assert_eq!(back_tab.kind, KeyEventKind::Press);
        assert_eq!(
            dispatch_event(&mut app, &Event::Key(back_tab), None, None),
            UiAction::None
        );
        assert_eq!(app.focus_region(), FocusRegion::Workspace);

        app.set_shell_focus(crate::state::ShellFocus::Sidebar);

        let repeated_down = native_key(VK_DOWN, 0x50, false, true, 2, KeyModifiers::NONE);
        let event = state
            .process_key(repeated_down, |_| false)
            .expect("Down maps");
        assert_eq!(event.code, KeyCode::Down);
        assert_eq!(event.kind, KeyEventKind::Repeat);
        assert_eq!(
            dispatch_event(&mut app, &Event::Key(event), None, None),
            UiAction::None
        );
        assert_eq!(app.current_screen(), Screen::Overview);

        let down = native_key(VK_DOWN, 0x50, false, true, 1, KeyModifiers::NONE);
        let event = state.process_key(down, |_| false).expect("Down maps");
        assert_eq!(event.kind, KeyEventKind::Repeat);
        assert_eq!(
            dispatch_event(&mut app, &Event::Key(event), None, None),
            UiAction::None
        );
        assert_eq!(app.selected_screen(), Screen::ImportEpub);
    }

    fn native_protocol_unit(unit: u16) -> NativeKeyEvent {
        NativeKeyEvent {
            key_down: true,
            repeat_count: 1,
            virtual_key: if unit == 0x1b { VK_ESCAPE } else { 0 },
            scan_code: 0,
            unicode: u32::from(unit),
            modifiers: KeyModifiers::NONE,
            enhanced: false,
        }
    }

    fn collect_keys(
        keys: &mut super::WindowsInputKeys,
        controller: &mut super::CoverController,
        now: super::Instant,
        input: impl IntoIterator<Item = u16>,
        output: &mut Vec<KeyCode>,
    ) {
        let mut drain = |keys: &mut super::WindowsInputKeys| {
            while let Some(Event::Key(event)) = keys.drain(now, Some(controller)) {
                output.push(event.code);
            }
        };
        drain(keys);
        for unit in input {
            keys.pending_native = Some(native_protocol_unit(unit));
            drain(keys);
        }
    }

    #[test]
    fn protocol_replay_precedes_utf16_assembly_for_esc_and_interrupted_csi() {
        let now = super::Instant::now();
        for prefix in ["\x1b", "\x1b[?62;"] {
            for character in ['😀', '𝄞', '𠀀'] {
                let mut keys = super::WindowsInputKeys::default();
                let mut controller = super::CoverController::new(None);
                controller.begin_probe(now);
                let mut actual = Vec::new();
                let mut units = [0; 2];
                let pair = character.encode_utf16(&mut units);
                collect_keys(
                    &mut keys,
                    &mut controller,
                    now,
                    prefix.encode_utf16().chain(pair.iter().copied()),
                    &mut actual,
                );
                let expected = [KeyCode::Esc]
                    .into_iter()
                    .chain(prefix[1..].chars().chain([character]).map(KeyCode::Char))
                    .collect::<Vec<_>>();
                assert_eq!(actual, expected);
            }
        }
    }

    #[test]
    fn fragmented_da1_and_cell_size_replies_stay_out_of_keys_before_and_after_query_deadline() {
        let now = super::Instant::now();
        let later = |ms| now + super::Duration::from_millis(ms);
        for (start, end, late) in [(0, 70, false), (480, 550, true)] {
            let mut keys = super::WindowsInputKeys::default();
            let mut controller = super::CoverController::new(None);
            controller.begin_probe(now);
            let mut actual = Vec::new();
            for (ms, input) in [
                (start, "a\x1b[?62;"),
                (end, "4cb\x1b[6;16;"),
                (end + 80, "8tz"),
            ] {
                if ms > 500 {
                    controller.check_deadline(later(ms));
                }
                collect_keys(
                    &mut keys,
                    &mut controller,
                    later(ms),
                    input.encode_utf16(),
                    &mut actual,
                );
            }
            assert_eq!(
                actual,
                [KeyCode::Char('a'), KeyCode::Char('b'), KeyCode::Char('z')]
            );
            assert_eq!(controller.capability_ready(), !late);
        }
    }

    #[test]
    fn ordinary_escape_and_incomplete_protocol_prefix_have_separate_hard_deadlines() {
        let now = super::Instant::now();
        let later = |ms| now + super::Duration::from_millis(ms);
        for (prefix, deadline) in [("\x1b", 25), ("\x1b[?62;", 500), ("\x1b[6;16;", 500)] {
            let mut keys = super::WindowsInputKeys::default();
            let mut controller = super::CoverController::new(None);
            controller.begin_probe(now);
            let mut actual = Vec::new();
            collect_keys(&mut keys, &mut controller, now, [0x1b], &mut actual);
            collect_keys(
                &mut keys,
                &mut controller,
                later(24),
                prefix[1..].encode_utf16(),
                &mut actual,
            );
            collect_keys(
                &mut keys,
                &mut controller,
                later(deadline - 1),
                [],
                &mut actual,
            );
            assert!(actual.is_empty());
            collect_keys(&mut keys, &mut controller, later(deadline), [], &mut actual);
            let expected = [KeyCode::Esc]
                .into_iter()
                .chain(prefix[1..].chars().map(KeyCode::Char))
                .collect::<Vec<_>>();
            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn unknown_malformed_and_oversized_sequences_are_replayed_exactly() {
        let now = super::Instant::now();
        let accepted_at_limit = format!("\x1b[?{}4c", "0".repeat(super::PROTOCOL_CAPACITY - 5));
        let oversized = format!("\x1b[?{}4c", "0".repeat(super::PROTOCOL_CAPACITY - 4));
        for (input, accepted) in [
            ("\x1b[31m", false),
            ("\x1b[?62;;4c", false),
            ("\x1b[?65536;4c", false),
            ("\x1b[6;0;8t", false),
            ("\x1b[6;16;8;1t", false),
            (accepted_at_limit.as_str(), true),
            (oversized.as_str(), false),
        ] {
            let mut keys = super::WindowsInputKeys::default();
            let mut controller = super::CoverController::new(None);
            controller.begin_probe(now);
            let mut actual = Vec::new();
            collect_keys(
                &mut keys,
                &mut controller,
                now,
                input.encode_utf16(),
                &mut actual,
            );
            if accepted {
                assert!(actual.is_empty());
            } else {
                let expected = [KeyCode::Esc]
                    .into_iter()
                    .chain(input[1..].chars().map(KeyCode::Char))
                    .collect::<Vec<_>>();
                assert_eq!(actual, expected, "{input:?}");
            }
            assert!(
                controller
                    .buffered_protocol_byte(super::PROTOCOL_CAPACITY)
                    .is_none()
            );
        }
    }

    #[test]
    fn mouse_record_maps_single_press_double_click_and_wheel_while_ignoring_hold_and_mods() {
        use super::map_mouse_record;
        use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
        let mut left_down = false;

        // Fresh left press emits one Down(Left).
        let press = map_mouse_record(
            &mut left_down,
            super::EventFlags::PressOrRelease,
            true,
            false,
            false,
            false,
            false,
            12,
            7,
        );
        assert_eq!(
            press,
            Some(Event::Mouse(MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: 12,
                row: 7,
                modifiers: KeyModifiers::NONE,
            }))
        );
        assert!(left_down);

        // Held button does not emit a duplicate click.
        assert_eq!(
            map_mouse_record(
                &mut left_down,
                super::EventFlags::PressOrRelease,
                true,
                false,
                false,
                false,
                false,
                12,
                7,
            ),
            None
        );

        // Release clears left_down and emits nothing.
        assert_eq!(
            map_mouse_record(
                &mut left_down,
                super::EventFlags::PressOrRelease,
                false,
                false,
                false,
                false,
                false,
                12,
                7,
            ),
            None
        );
        assert!(!left_down);

        // DoubleClick after release maps as one normal left click.
        let dbl = map_mouse_record(
            &mut left_down,
            super::EventFlags::DoubleClick,
            true,
            false,
            false,
            false,
            false,
            12,
            7,
        );
        assert_eq!(
            dbl,
            Some(Event::Mouse(MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: 12,
                row: 7,
                modifiers: KeyModifiers::NONE,
            }))
        );

        // Modified click or negative coords ignored.
        left_down = false;
        assert_eq!(
            map_mouse_record(
                &mut left_down,
                super::EventFlags::PressOrRelease,
                true,
                false,
                false,
                true,
                false,
                12,
                7,
            ),
            None
        );
        left_down = false;
        assert_eq!(
            map_mouse_record(
                &mut left_down,
                super::EventFlags::PressOrRelease,
                true,
                false,
                false,
                false,
                false,
                -1,
                7,
            ),
            None
        );

        // Wheel up and down preserve coordinates and ignore Ctrl/Alt-modified wheel.
        assert_eq!(
            map_mouse_record(
                &mut left_down,
                super::EventFlags::MouseWheeled,
                false,
                true,
                false,
                false,
                false,
                40,
                15,
            ),
            Some(Event::Mouse(MouseEvent {
                kind: MouseEventKind::ScrollUp,
                column: 40,
                row: 15,
                modifiers: KeyModifiers::NONE,
            }))
        );
        assert_eq!(
            map_mouse_record(
                &mut left_down,
                super::EventFlags::MouseWheeled,
                false,
                false,
                true,
                false,
                false,
                40,
                15,
            ),
            Some(Event::Mouse(MouseEvent {
                kind: MouseEventKind::ScrollDown,
                column: 40,
                row: 15,
                modifiers: KeyModifiers::NONE,
            }))
        );
        assert_eq!(
            map_mouse_record(
                &mut left_down,
                super::EventFlags::MouseWheeled,
                false,
                false,
                true,
                false,
                true,
                40,
                15,
            ),
            None
        );
        assert_eq!(
            map_mouse_record(
                &mut left_down,
                super::EventFlags::MouseMoved,
                false,
                false,
                false,
                false,
                false,
                40,
                15,
            ),
            Some(Event::Mouse(MouseEvent {
                kind: MouseEventKind::Moved,
                column: 40,
                row: 15,
                modifiers: KeyModifiers::NONE
            }))
        );
    }
}

#[cfg(test)]
#[path = "windows_input/t15_input_tests.rs"]
mod t15_input_tests;
