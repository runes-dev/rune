//! Execute a compiled program from an anonymous in-memory file on Linux.
//!
//! `memfd_create` gives the executable bytes a file descriptor with no path on
//! disk and `fexecve` asks the kernel to exec that descriptor directly. The
//! linker can write into the same descriptor through `/proc/<pid>/fd/<fd>`.

use std::ffi::{c_char, c_int, c_uint, CString};
use std::fs::File;
use std::os::fd::{AsRawFd, FromRawFd};
use std::process::ExitCode;

extern "C" {
    fn memfd_create(name: *const c_char, flags: c_uint) -> c_int;
    fn fexecve(fd: c_int, argv: *const *const c_char, envp: *const *const c_char) -> c_int;
    static environ: *const *const c_char;
}

/// An anonymous file that can hold a linked executable and be exec'd.
pub fn create() -> Result<File, String> {
    let fd = unsafe { memfd_create(c"rune".as_ptr(), 0) };
    if fd < 0 {
        return Err(format!("memfd_create: {}", std::io::Error::last_os_error()));
    }
    Ok(unsafe { File::from_raw_fd(fd) })
}

/// A path the linker child can open to write into `file`.
pub fn output_path(file: &File) -> String {
    format!("/proc/{}/fd/{}", std::process::id(), file.as_raw_fd())
}

/// Replace this process with the executable held in `file`.
pub fn exec_file(file: File, arguments: &[String]) -> Result<ExitCode, String> {
    let argv = Argv::new(arguments)?;
    unsafe { fexecve(file.as_raw_fd(), argv.as_ptr(), environ) };
    Err(format!("fexecve: {}", std::io::Error::last_os_error()))
}

struct Argv {
    /// Keeps every argument string alive for as long as `pointers` is used.
    owned: Vec<CString>,
    pointers: Vec<*const c_char>,
}

impl Argv {
    fn new(arguments: &[String]) -> Result<Self, String> {
        let mut owned = vec![CString::new("rune").map_err(|_| "invalid argv0".to_string())?];
        for argument in arguments {
            owned.push(
                CString::new(argument.as_str())
                    .map_err(|_| format!("{}: argument contains a null byte", argument))?,
            );
        }
        let mut pointers: Vec<*const c_char> = owned.iter().map(|value| value.as_ptr()).collect();
        pointers.push(std::ptr::null());
        Ok(Self { owned, pointers })
    }

    fn as_ptr(&self) -> *const *const c_char {
        debug_assert_eq!(self.pointers.len(), self.owned.len() + 1);
        self.pointers.as_ptr()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_create_names_a_memfd_in_proc() {
        let file = create().unwrap();
        let target = std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd())).unwrap();
        assert!(target.to_string_lossy().starts_with("/memfd:"));
    }

    #[test]
    fn test_output_path_names_the_current_process_descriptor() {
        let file = create().unwrap();
        assert_eq!(
            output_path(&file),
            format!("/proc/{}/fd/{}", std::process::id(), file.as_raw_fd())
        );
    }

    #[test]
    fn test_argv_starts_with_the_program_name_and_ends_with_null() {
        let argv = Argv::new(&["one".to_string(), "two".to_string()]).unwrap();
        assert_eq!(argv.pointers.len(), 4);
        assert!(argv.pointers[3].is_null());
        let values: Vec<String> = argv.pointers[..3]
            .iter()
            .map(|pointer| {
                unsafe { std::ffi::CStr::from_ptr(*pointer) }
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(values, vec!["rune", "one", "two"]);
    }

    #[test]
    fn test_argv_rejects_a_null_byte() {
        assert!(Argv::new(&["a\0b".to_string()]).is_err());
    }
}
