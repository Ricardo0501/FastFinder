//! Cross-platform IPC transport (Windows Named Pipes & Unix Domain Sockets).

#[cfg(target_os = "windows")]
pub const DEFAULT_ENDPOINT: &str = r"\\.\pipe\FastFinderIndexV1";

#[cfg(not(target_os = "windows"))]
pub const DEFAULT_ENDPOINT: &str = "/tmp/fastfinder-index-v1.sock";

#[cfg(target_os = "windows")]
mod imp {
    use parking_lot::Mutex;
    use std::fs::{File, OpenOptions};
    use std::io::{self, Read, Write};
    use std::os::windows::io::{FromRawHandle, RawHandle};
    use std::time::Duration;
    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED,
        HANDLE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE,
        PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    };

    const PIPE_ACCESS_DUPLEX: u32 = 0x0000_0003;

    pub struct IpcStream(File);

    impl Read for IpcStream {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.0.read(buf)
        }
    }

    impl Write for IpcStream {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.write(buf)
        }
        fn flush(&mut self) -> io::Result<()> {
            self.0.flush()
        }
    }

    pub struct IpcListener {
        endpoint: String,
        wide_name: Vec<u16>,
        pending_handle: Mutex<Option<usize>>,
    }

    impl IpcListener {
        pub fn bind(endpoint: &str) -> io::Result<Self> {
            let wide_name: Vec<u16> = endpoint.encode_utf16().chain(std::iter::once(0)).collect();
            let first = create_pipe_instance(&wide_name)?;
            Ok(Self {
                endpoint: endpoint.to_string(),
                wide_name,
                pending_handle: Mutex::new(Some(first as usize)),
            })
        }

        pub fn accept(&self) -> io::Result<IpcStream> {
            let handle = match self.pending_handle.lock().take() {
                Some(raw) => raw as HANDLE,
                None => create_pipe_instance(&self.wide_name)?,
            };

            let connected = unsafe { ConnectNamedPipe(handle, std::ptr::null_mut()) };
            if connected == 0 {
                let code = unsafe { GetLastError() };
                if code != ERROR_PIPE_CONNECTED {
                    unsafe {
                        CloseHandle(handle);
                    }
                    return Err(io::Error::from_raw_os_error(code as i32));
                }
            }

            // Pre-create next listening instance so clients never hit ERROR_FILE_NOT_FOUND between requests.
            if let Ok(next) = create_pipe_instance(&self.wide_name) {
                let mut guard = self.pending_handle.lock();
                if guard.is_none() {
                    *guard = Some(next as usize);
                } else {
                    unsafe {
                        CloseHandle(next);
                    }
                }
            }

            let file = unsafe { File::from_raw_handle(handle as RawHandle) };
            Ok(IpcStream(file))
        }

        pub fn endpoint(&self) -> &str {
            &self.endpoint
        }
    }

    impl Drop for IpcListener {
        fn drop(&mut self) {
            if let Some(raw) = self.pending_handle.lock().take() {
                let h = raw as HANDLE;
                if h != INVALID_HANDLE_VALUE && !h.is_null() {
                    unsafe {
                        CloseHandle(h);
                    }
                }
            }
        }
    }

    fn create_pipe_instance(wide_name: &[u16]) -> io::Result<HANDLE> {
        let handle = unsafe {
            CreateNamedPipeW(
                wide_name.as_ptr(),
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                PIPE_UNLIMITED_INSTANCES,
                64 * 1024,
                64 * 1024,
                0,
                std::ptr::null(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            Err(io::Error::last_os_error())
        } else {
            Ok(handle)
        }
    }

    pub fn connect(endpoint: &str) -> io::Result<IpcStream> {
        for attempt in 0..15 {
            match OpenOptions::new().read(true).write(true).open(endpoint) {
                Ok(file) => return Ok(IpcStream(file)),
                Err(err)
                    if (err.raw_os_error() == Some(ERROR_PIPE_BUSY as i32)
                        || err.raw_os_error() == Some(ERROR_FILE_NOT_FOUND as i32))
                        && attempt < 14 =>
                {
                    std::thread::sleep(Duration::from_millis(15));
                }
                Err(err) => return Err(err),
            }
        }
        OpenOptions::new()
            .read(true)
            .write(true)
            .open(endpoint)
            .map(IpcStream)
    }

    pub fn wake_listener(endpoint: &str) {
        let _ = OpenOptions::new().read(true).write(true).open(endpoint);
    }
}

#[cfg(unix)]
mod imp {
    use std::io;
    use std::os::unix::net::{UnixListener, UnixStream};

    pub type IpcStream = UnixStream;

    pub struct IpcListener {
        endpoint: String,
        listener: UnixListener,
    }

    impl IpcListener {
        pub fn bind(endpoint: &str) -> io::Result<Self> {
            let _ = std::fs::remove_file(endpoint);
            let listener = UnixListener::bind(endpoint)?;
            Ok(Self {
                endpoint: endpoint.to_string(),
                listener,
            })
        }

        pub fn accept(&self) -> io::Result<IpcStream> {
            let (stream, _) = self.listener.accept()?;
            Ok(stream)
        }

        pub fn endpoint(&self) -> &str {
            &self.endpoint
        }
    }

    impl Drop for IpcListener {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.endpoint);
        }
    }

    pub fn connect(endpoint: &str) -> io::Result<IpcStream> {
        UnixStream::connect(endpoint)
    }

    pub fn wake_listener(endpoint: &str) {
        let _ = UnixStream::connect(endpoint);
    }
}

pub use imp::{connect, wake_listener, IpcListener, IpcStream};
