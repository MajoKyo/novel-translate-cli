use super::{ImageActionError as Error, ImagePlatform, SaveDestination};
use std::path::Path;

#[derive(Default)]
pub struct WindowsImages;

#[cfg(not(windows))]
impl ImagePlatform for WindowsImages {
    fn reveal(&self, _source: &Path) -> Result<(), Error> {
        Err(Error::Unavailable)
    }
    fn choose_save(&self, _name: &str) -> Result<Option<SaveDestination>, Error> {
        Err(Error::Unavailable)
    }
}

#[cfg(windows)]
mod native {
    use super::*;
    use crate::image_actions::copy::{FileStamp, observe};
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::PathBuf;
    use std::ptr::{NonNull, null, null_mut};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU32, Ordering};
    use winapi::Interface;
    use winapi::ctypes::c_void;
    use winapi::shared::guiddef::{GUID, REFIID};
    use winapi::shared::wtypesbase::CLSCTX_INPROC_SERVER;
    use winapi::um::combaseapi::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize};
    use winapi::um::objbase::COINIT_APARTMENTTHREADED;
    use winapi::um::shobjidl::{
        FDE_OVERWRITE_RESPONSE, FDE_SHAREVIOLATION_RESPONSE, FDEOR_DEFAULT, FOS_ALLOWMULTISELECT,
        FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_NOTESTFILECREATE, FOS_OVERWRITEPROMPT,
        FOS_PATHMUSTEXIST, IFileDialog, IFileDialogEvents, IFileDialogEventsVtbl, IFileSaveDialog,
    };
    use winapi::um::shobjidl_core::{CLSID_FileSaveDialog, IShellItem, SIGDN_FILESYSPATH};
    use winapi::um::unknwnbase::{IUnknown, IUnknownVtbl};

    const CANCELLED: i32 = 0x8007_04c7_u32 as i32;
    const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
    const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
    static DIALOG: Mutex<()> = Mutex::new(());

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHParseDisplayName(
            name: *const u16,
            bind: *mut c_void,
            pidl: *mut *mut c_void,
            attributes: u32,
            result_attributes: *mut u32,
        ) -> i32;
        fn SHOpenFolderAndSelectItems(
            pidl: *const c_void,
            count: u32,
            children: *const *const c_void,
            flags: u32,
        ) -> i32;
    }

    struct Apartment;
    impl Apartment {
        fn new() -> Result<Self, Error> {
            check(unsafe { CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED) })?;
            Ok(Self)
        }
    }
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { CoUninitialize() };
        }
    }

    struct Com<T>(NonNull<T>);
    impl<T> Drop for Com<T> {
        fn drop(&mut self) {
            unsafe { self.0.cast::<IUnknown>().as_ref().Release() };
        }
    }
    struct ComMemory(NonNull<c_void>);
    impl Drop for ComMemory {
        fn drop(&mut self) {
            unsafe { CoTaskMemFree(self.0.as_ptr()) };
        }
    }

    fn check(code: i32) -> Result<(), Error> {
        if code == 0x8007_0005_u32 as i32 {
            Err(Error::PermissionDenied)
        } else if code < 0 {
            Err(Error::Unavailable)
        } else {
            Ok(())
        }
    }

    fn wide(value: &std::ffi::OsStr) -> Result<Vec<u16>, Error> {
        let mut text: Vec<_> = value.encode_wide().collect();
        if text.is_empty() || text.contains(&0) {
            return Err(Error::Unavailable);
        }
        text.push(0);
        Ok(text)
    }

    fn shell_path(path: &Path) -> Result<Vec<u16>, Error> {
        use std::path::{Component, Prefix};
        let text = wide(path.as_os_str())?;
        match path.components().next() {
            Some(Component::Prefix(prefix)) => match prefix.kind() {
                // The filesystem's verified/pinned canonical path stays
                // verbatim. The Shell parser uses its ordinary namespace and
                // rejects a verbatim disk path with E_INVALIDARG on Windows.
                Prefix::VerbatimDisk(_) => Ok(text[4..].to_vec()),
                Prefix::VerbatimUNC(_, _) => {
                    let mut ordinary = vec![b'\\' as u16, b'\\' as u16];
                    ordinary.extend_from_slice(&text[8..]);
                    Ok(ordinary)
                }
                _ => Ok(text),
            },
            _ => Ok(text),
        }
    }

    unsafe fn item_path(item: *mut IShellItem) -> Result<PathBuf, Error> {
        let item = NonNull::new(item).ok_or(Error::Unavailable)?;
        let mut string = null_mut();
        check(unsafe { item.as_ref().GetDisplayName(SIGDN_FILESYSPATH, &mut string) })?;
        let memory = ComMemory(NonNull::new(string.cast()).ok_or(Error::Unavailable)?);
        let string = memory.0.as_ptr().cast::<u16>();
        let size = (0..32768)
            .find(|&index| unsafe { *string.add(index) == 0 })
            .ok_or(Error::Unavailable)?;
        if size == 0 {
            return Err(Error::Unavailable);
        }
        Ok(PathBuf::from(OsString::from_wide(unsafe {
            std::slice::from_raw_parts(string, size)
        })))
    }

    // This sink only captures consent identity. The native dialog presents its
    // normal overwrite confirmation; a successful Show is still required.
    type SaveObservation = Result<(PathBuf, Option<FileStamp>), Error>;

    #[repr(C)]
    struct Events {
        interface: IFileDialogEvents,
        references: AtomicU32,
        overwrite: Mutex<Option<(PathBuf, FileStamp)>>,
        selected: Mutex<Option<SaveObservation>>,
    }

    impl Events {
        fn record_selection(&self, result: SaveObservation) -> i32 {
            match self.selected.lock() {
                Ok(mut selected) => {
                    *selected = Some(result);
                    // Accept the dialog result, including a captured metadata
                    // error. The caller then shows actionable app feedback.
                    0
                }
                Err(_) => 0x8000_4005_u32 as i32,
            }
        }

        fn take_selection(&self) -> SaveObservation {
            self.selected
                .lock()
                .map_err(|_| Error::Unavailable)?
                .take()
                .ok_or(Error::Unavailable)?
        }
    }

    fn same_guid(left: &GUID, right: &GUID) -> bool {
        left.Data1 == right.Data1
            && left.Data2 == right.Data2
            && left.Data3 == right.Data3
            && left.Data4 == right.Data4
    }

    unsafe extern "system" fn query(
        this: *mut IUnknown,
        iid: REFIID,
        result: *mut *mut c_void,
    ) -> i32 {
        if iid.is_null() || result.is_null() {
            return E_NOINTERFACE;
        }
        unsafe {
            *result = null_mut();
        }
        let iid = unsafe { &*iid };
        if same_guid(iid, &IFileDialogEvents::uuidof()) || same_guid(iid, &IUnknown::uuidof()) {
            unsafe {
                *result = this.cast();
                add_ref(this);
            }
            0
        } else {
            E_NOINTERFACE
        }
    }
    unsafe extern "system" fn add_ref(this: *mut IUnknown) -> u32 {
        unsafe { &*(this.cast::<Events>()) }
            .references
            .fetch_add(1, Ordering::Relaxed)
            + 1
    }
    unsafe extern "system" fn release(this: *mut IUnknown) -> u32 {
        let left = unsafe { &*(this.cast::<Events>()) }
            .references
            .fetch_sub(1, Ordering::AcqRel)
            - 1;
        if left == 0 {
            drop(unsafe { Box::from_raw(this.cast::<Events>()) });
        }
        left
    }
    unsafe extern "system" fn file_ok(
        this: *mut IFileDialogEvents,
        dialog: *mut IFileDialog,
    ) -> i32 {
        let result = (|| -> SaveObservation {
            let mut item = null_mut();
            let dialog = NonNull::new(dialog).ok_or(Error::Unavailable)?;
            check(unsafe { dialog.as_ref().GetResult(&mut item) })?;
            let item = Com(NonNull::new(item).ok_or(Error::Unavailable)?);
            let path = unsafe { item_path(item.0.as_ptr()) }?;
            let stamp = observe(&path)?;
            Ok((path, stamp))
        })();
        unsafe { &*this.cast::<Events>() }.record_selection(result)
    }
    unsafe extern "system" fn folder_changing(
        _this: *mut IFileDialogEvents,
        _dialog: *mut IFileDialog,
        _item: *mut IShellItem,
    ) -> i32 {
        0
    }
    unsafe extern "system" fn notification(
        _this: *mut IFileDialogEvents,
        _dialog: *mut IFileDialog,
    ) -> i32 {
        0
    }
    unsafe extern "system" fn share_violation(
        _this: *mut IFileDialogEvents,
        _dialog: *mut IFileDialog,
        _item: *mut IShellItem,
        _response: *mut FDE_SHAREVIOLATION_RESPONSE,
    ) -> i32 {
        E_NOTIMPL
    }
    unsafe extern "system" fn overwrite(
        this: *mut IFileDialogEvents,
        _dialog: *mut IFileDialog,
        item: *mut IShellItem,
        response: *mut FDE_OVERWRITE_RESPONSE,
    ) -> i32 {
        if response.is_null() {
            return E_NOTIMPL;
        }
        unsafe {
            *response = FDEOR_DEFAULT;
        }
        let result = (|| -> Result<(), Error> {
            let path = unsafe { item_path(item) }?;
            let stamp = observe(&path)?.ok_or(Error::DestinationChanged)?;
            let events = unsafe { &*this.cast::<Events>() };
            *events.overwrite.lock().map_err(|_| Error::Unavailable)? = Some((path, stamp));
            Ok(())
        })();
        if result.is_ok() { 0 } else { E_NOTIMPL }
    }
    static EVENTS_VTABLE: IFileDialogEventsVtbl = IFileDialogEventsVtbl {
        parent: IUnknownVtbl {
            QueryInterface: query,
            AddRef: add_ref,
            Release: release,
        },
        OnFileOk: file_ok,
        OnFolderChanging: folder_changing,
        OnFolderChange: notification,
        OnSelectionChange: notification,
        OnShareViolation: share_violation,
        OnTypeChange: notification,
        OnOverwrite: overwrite,
    };

    struct Subscription<'a> {
        dialog: &'a IFileSaveDialog,
        cookie: u32,
    }
    impl Drop for Subscription<'_> {
        fn drop(&mut self) {
            unsafe { self.dialog.Unadvise(self.cookie) };
        }
    }

    impl ImagePlatform for WindowsImages {
        fn reveal(&self, source: &Path) -> Result<(), Error> {
            let _apartment = Apartment::new()?;
            let path = shell_path(source)?;
            let mut pidl = null_mut();
            check(unsafe {
                SHParseDisplayName(path.as_ptr(), null_mut(), &mut pidl, 0, null_mut())
            })?;
            let pidl = ComMemory(NonNull::new(pidl).ok_or(Error::Unavailable)?);
            // A fully qualified file PIDL with count=0 opens its parent and
            // selects that exact file. No basename or command-line parsing.
            check(unsafe { SHOpenFolderAndSelectItems(pidl.0.as_ptr(), 0, null(), 0) })
        }

        fn choose_save(&self, name: &str) -> Result<Option<SaveDestination>, Error> {
            let _active = DIALOG.try_lock().map_err(|_| Error::Unavailable)?;
            let _apartment = Apartment::new()?;
            let mut object = null_mut();
            check(unsafe {
                CoCreateInstance(
                    &CLSID_FileSaveDialog,
                    null_mut(),
                    CLSCTX_INPROC_SERVER,
                    &IFileSaveDialog::uuidof(),
                    &mut object,
                )
            })?;
            let dialog =
                Com(NonNull::new(object.cast::<IFileSaveDialog>()).ok_or(Error::Unavailable)?);
            let picker = unsafe { dialog.0.as_ref() };
            let mut options = 0;
            check(unsafe { picker.GetOptions(&mut options) })?;
            check(unsafe {
                picker.SetOptions(
                    (options
                        | FOS_OVERWRITEPROMPT
                        | FOS_FORCEFILESYSTEM
                        | FOS_PATHMUSTEXIST
                        | FOS_NOCHANGEDIR
                        | FOS_NOTESTFILECREATE)
                        & !FOS_ALLOWMULTISELECT,
                )
            })?;
            let name = wide(std::ffi::OsStr::new(name))?;
            let title = wide(std::ffi::OsStr::new("Lưu bản sao ảnh gốc"))?;
            check(unsafe { picker.SetFileName(name.as_ptr()) })?;
            check(unsafe { picker.SetTitle(title.as_ptr()) })?;
            let events = Box::into_raw(Box::new(Events {
                interface: IFileDialogEvents {
                    lpVtbl: &EVENTS_VTABLE,
                },
                references: AtomicU32::new(1),
                overwrite: Mutex::new(None),
                selected: Mutex::new(None),
            }));
            let events = Com(NonNull::new(events).ok_or(Error::Unavailable)?);
            let mut cookie = 0;
            check(unsafe { picker.Advise(events.0.as_ptr().cast(), &mut cookie) })?;
            let _subscription = Subscription {
                dialog: picker,
                cookie,
            };
            let shown = unsafe { picker.Show(null_mut()) };
            if shown == CANCELLED {
                return Ok(None);
            }
            check(shown)?;
            let events = unsafe { events.0.as_ref() };
            let (path, observed) = events.take_selection()?;
            let replace = if let Some(stamp) = &observed {
                events
                    .overwrite
                    .lock()
                    .map_err(|_| Error::Unavailable)?
                    .as_ref()
                    == Some(&(path.clone(), stamp.clone()))
            } else {
                false
            };
            if observed.is_some() && !replace {
                return Err(Error::DestinationChanged);
            }
            Ok(Some(SaveDestination {
                path,
                observed,
                replace,
            }))
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn save_observation_permission_error_is_accepted_then_returned_to_the_app() {
            let events = Events {
                interface: IFileDialogEvents {
                    lpVtbl: &EVENTS_VTABLE,
                },
                references: AtomicU32::new(1),
                overwrite: Mutex::new(None),
                selected: Mutex::new(None),
            };
            assert_eq!(events.record_selection(Err(Error::PermissionDenied)), 0);
            assert_eq!(events.take_selection(), Err(Error::PermissionDenied));
            assert_eq!(events.take_selection(), Err(Error::Unavailable));
        }

        #[test]
        fn shell_namespace_accepts_verified_verbatim_paths_without_changing_the_file_name() {
            for (source, expected) in [
                (
                    r"\\?\D:\Bộ ảnh 日本語\same.png",
                    r"D:\Bộ ảnh 日本語\same.png",
                ),
                (
                    r"\\?\UNC\server\share\Bộ ảnh\same.png",
                    r"\\server\share\Bộ ảnh\same.png",
                ),
                (r"D:\Bộ ảnh\same.png", r"D:\Bộ ảnh\same.png"),
            ] {
                let actual = shell_path(Path::new(source)).unwrap();
                assert_eq!(actual.last(), Some(&0));
                assert_eq!(
                    OsString::from_wide(&actual[..actual.len() - 1]),
                    OsString::from(expected)
                );
            }
        }
    }
}
