// SPDX-License-Identifier: MIT
//! What both Android back ends need: platform symbols of libbinder_ndk and libnativewindow that the NDK's link
//! libraries leave out (found with dlsym, as the C did), and this process's binder threads.
use std::ffi::{c_void, CStr};
use std::sync::OnceLock;

/// A symbol of the libraries this process has loaded, None when this Android's library lacks it.
pub fn platform_symbol(name: &CStr) -> Option<*mut c_void> {
    // SAFETY: dlsym of a C string in the global namespace.
    let p = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
    (!p.is_null()).then_some(p)
}

/// Starts this process's binder threads once, 4 at most (`cam_binder_threads`): a plain executable has none, and both
/// back ends are called back over binder (backend_ndk.rs's header). Ordinary threads: no realtime class, no nice
/// value. ENOSYS when libbinder_ndk lacks the platform symbols.
pub fn binder_threads() -> Result<(), i32> {
    static STARTED: OnceLock<Result<(), i32>> = OnceLock::new();
    *STARTED.get_or_init(|| {
        let start = platform_symbol(c"ABinderProcess_startThreadPool").ok_or(libc::ENOSYS)?;
        let max = platform_symbol(c"ABinderProcess_setThreadPoolMaxThreadCount").ok_or(libc::ENOSYS)?;
        // SAFETY: the two platform functions of libbinder_ndk, by their C signatures.
        unsafe {
            let max: extern "C" fn(u32) -> bool = std::mem::transmute(max);
            let start: extern "C" fn() = std::mem::transmute(start);
            max(4);
            start();
        }
        Ok(())
    })
}

/// With system_server stopped cameraserver cannot ask its `permission_checker` service whether a client may use the
/// camera, waits 10 s and denies (backend_ndk.rs's header). This registers a stand-in that grants, for the life of this
/// helper (servicemanager drops it when the process ends, like the encoder's binder stubs). It does nothing when the
/// service exists (a running framework) or libbinder_ndk lacks the symbols. The returned text is for the log.
#[cfg(target_os = "android")]
pub fn register_permission_checker_stub() -> String {
    use std::ffi::c_char;
    type CheckService = unsafe extern "C" fn(*const c_char) -> *mut c_void;
    type AddService = unsafe extern "C" fn(*mut c_void, *const c_char) -> i32;
    type DecStrong = unsafe extern "C" fn(*mut c_void);
    type OnCreate = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
    type OnDestroy = unsafe extern "C" fn(*mut c_void);
    type OnTransact = unsafe extern "C" fn(*mut c_void, u32, *const c_void, *mut c_void) -> i32;
    type ClassDefine = unsafe extern "C" fn(*const c_char, OnCreate, OnDestroy, OnTransact) -> *mut c_void;
    type BinderNew = unsafe extern "C" fn(*const c_void, *mut c_void) -> *mut c_void;
    type WriteInt32 = unsafe extern "C" fn(*mut c_void, i32) -> i32;

    static WRITE_INT32: OnceLock<usize> = OnceLock::new();

    unsafe extern "C" fn on_create(args: *mut c_void) -> *mut c_void {
        args
    }
    unsafe extern "C" fn on_destroy(_user_data: *mut c_void) {}
    unsafe extern "C" fn on_transact(_binder: *mut c_void, code: u32, _in: *const c_void, out: *mut c_void) -> i32 {
        let Some(with_result) = crate::core::permission_stub_reply(code) else {
            return -libc::EBADMSG; // STATUS_UNKNOWN_TRANSACTION
        };
        let Some(&write) = WRITE_INT32.get() else { return -libc::EBADMSG };
        // SAFETY: AParcel_writeInt32 of libbinder_ndk on the reply parcel binder gave us.
        unsafe {
            let write: WriteInt32 = std::mem::transmute(write);
            if write(out, 0) != 0 {
                return -libc::EBADMSG; // the status header: no exception
            }
            if with_result && write(out, 0) != 0 {
                return -libc::EBADMSG; // PERMISSION_GRANTED
            }
        }
        0
    }

    static DONE: OnceLock<String> = OnceLock::new();
    DONE.get_or_init(|| {
        let (Some(check), Some(add), Some(dec), Some(define), Some(new), Some(write)) = (
            platform_symbol(c"AServiceManager_checkService"),
            platform_symbol(c"AServiceManager_addService"),
            platform_symbol(c"AIBinder_decStrong"),
            platform_symbol(c"AIBinder_Class_define"),
            platform_symbol(c"AIBinder_new"),
            platform_symbol(c"AParcel_writeInt32"),
        ) else {
            return "permission_checker stub: skipped (no libbinder_ndk service symbols)".to_string();
        };
        let _ = WRITE_INT32.set(write as usize);
        // SAFETY: platform symbols of libbinder_ndk, matching binder_ibinder.h / binder_manager.h / binder_parcel.h.
        let (check, add, dec, define, new) = unsafe {
            (
                std::mem::transmute::<*mut c_void, CheckService>(check),
                std::mem::transmute::<*mut c_void, AddService>(add),
                std::mem::transmute::<*mut c_void, DecStrong>(dec),
                std::mem::transmute::<*mut c_void, ClassDefine>(define),
                std::mem::transmute::<*mut c_void, BinderNew>(new),
            )
        };
        // SAFETY: valid C strings and libbinder_ndk callbacks; the binder is kept for the process's life.
        let status = unsafe {
            let existing = check(c"permission_checker".as_ptr());
            if !existing.is_null() {
                dec(existing);
                "present".to_string()
            } else {
                let clazz =
                    define(c"android.permission.IPermissionChecker".as_ptr(), on_create, on_destroy, on_transact);
                if clazz.is_null() {
                    "class-null".to_string()
                } else {
                    let binder = new(clazz, std::ptr::null_mut());
                    if binder.is_null() {
                        "binder-null".to_string()
                    } else {
                        let rc = add(binder, c"permission_checker".as_ptr());
                        if rc == 0 {
                            "stubbed".to_string()
                        } else {
                            dec(binder);
                            format!("add-failed({rc})")
                        }
                    }
                }
            }
        };
        format!("permission_checker stub: {status}")
    })
    .clone()
}
