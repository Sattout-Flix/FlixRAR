//! "Compress and email": hands the new archive to the user's mail program (Simple MAPI).

use std::path::Path;

/// Opens a new message with `file` attached and waits until the user is done with it.
#[cfg(windows)]
pub fn send(file: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    #[repr(C)]
    struct FileDesc {
        reserved: u32,
        flags: u32,
        position: u32,
        path: *const u16,
        name: *const u16,
        file_type: *const u8,
    }
    #[repr(C)]
    struct Message {
        reserved: u32,
        subject: *const u16,
        text: *const u16,
        message_type: *const u16,
        date: *const u16,
        conversation: *const u16,
        flags: u32,
        originator: *const u8,
        recipient_count: u32,
        recipients: *const u8,
        file_count: u32,
        files: *const FileDesc,
    }
    type SendMail = unsafe extern "system" fn(usize, usize, *const Message, u32, u32) -> u32;
    const LOGON_UI: u32 = 0x1;
    const DIALOG: u32 = 0x8;
    const USER_ABORT: u32 = 1;

    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain([0]).collect::<Vec<u16>>();
    let path = wide(file.as_os_str());
    let name = wide(file.file_name().unwrap_or_default());
    let dll: Vec<u16> = "mapi32.dll\0".encode_utf16().collect();
    // SAFETY: the name ends in zero. The library stays loaded for the rest of the process.
    let module = unsafe { LoadLibraryW(dll.as_ptr()) };
    if module.is_null() {
        return Err("mapi32.dll is missing".to_owned());
    }
    // SAFETY: the name ends in zero and `module` is a loaded library.
    let proc = unsafe { GetProcAddress(module, c"MAPISendMailW".as_ptr().cast()) }
        .ok_or_else(|| "no mail program".to_owned())?;
    // SAFETY: MAPISendMailW has this signature.
    let send_mail: SendMail = unsafe { std::mem::transmute(proc) };
    let attachment = FileDesc {
        reserved: 0,
        flags: 0,
        position: u32::MAX,
        path: path.as_ptr(),
        name: name.as_ptr(),
        file_type: null(),
    };
    let message = Message {
        reserved: 0,
        subject: name.as_ptr(),
        text: null(),
        message_type: null(),
        date: null(),
        conversation: null(),
        flags: 0,
        originator: null_mut(),
        recipient_count: 0,
        recipients: null_mut(),
        file_count: 1,
        files: &attachment,
    };
    // SAFETY: every pointer in `message` outlives the call.
    match unsafe { send_mail(0, 0, &message, LOGON_UI | DIALOG, 0) } {
        0 | USER_ABORT => Ok(()),
        code => Err(format!("MAPI error {code}")),
    }
}

#[cfg(not(windows))]
pub fn send(_file: &Path) -> Result<(), String> {
    Err("email is supported on Windows only".to_owned())
}

/// Shows the file selected in Explorer, so it can be attached by hand.
pub fn reveal(file: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("explorer")
            .raw_arg(format!("/select,\"{}\"", file.display()))
            .spawn();
    }
    #[cfg(not(windows))]
    let _ = file;
}
