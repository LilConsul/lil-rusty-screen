//! A named pipe for lines of text between programs of one user on one computer.

use std::ffi::c_void;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED,
    ERROR_PIPE_NOT_CONNECTED, GENERIC_READ, GENERIC_WRITE, HANDLE, HLOCAL, LocalFree,
    WAIT_OBJECT_0, WAIT_TIMEOUT, WIN32_ERROR,
};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
    TokenUser,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_SHARE_NONE,
    OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
    WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeServerProcessId, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, WaitNamedPipeW,
};
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, INFINITE, OpenProcess, OpenProcessToken, PROCESS_SYNCHRONIZE,
    SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};
use windows::core::{Error, HSTRING, PWSTR};

use crate::message::MAX_MESSAGE;

/// Read at once, and what a client can write before the server reads.
const CHUNK: usize = 16 * 1024;

/// One end. Reading and writing may happen on two threads at once.
pub(crate) struct Pipe {
    handle: OwnedHandle,
    closing: Signal,
}

impl Pipe {
    fn new(handle: OwnedHandle) -> io::Result<Self> {
        Ok(Self {
            handle,
            closing: Signal::new()?,
        })
    }

    /// Waits up to `limit` while the listener is busy with other clients.
    pub fn connect(name: &str, limit: Duration) -> io::Result<Self> {
        let until = Instant::now() + limit;
        let name = HSTRING::from(name);
        loop {
            // SAFETY: the name is valid. The server may learn who the user is, but not act as them.
            let opened = unsafe {
                CreateFileW(
                    &name,
                    (GENERIC_READ | GENERIC_WRITE).0,
                    FILE_SHARE_NONE,
                    None,
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                    None,
                )
            };
            match opened {
                Ok(handle) => return Self::new(owned(handle)),
                Err(error) if !is(&error, ERROR_PIPE_BUSY) => return Err(error.into()),
                Err(_) => {}
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            // Zero would mean the default of the pipe. The next attempt tells what went wrong.
            // SAFETY: the name is valid.
            let _ = unsafe { WaitNamedPipeW(&name, milliseconds(left).max(1)) };
        }
    }

    /// The next line without its end. `buffer` keeps what came after it.
    ///
    /// `UnexpectedEof` if the other end is gone, `InvalidData` if the line is no text or longer
    /// than [`MAX_MESSAGE`].
    pub fn read_line(&self, buffer: &mut Vec<u8>) -> io::Result<String> {
        let mut searched = 0;
        loop {
            let end = buffer[searched..].iter().position(|&byte| byte == b'\n');
            let length = end.map_or(buffer.len(), |end| searched + end);
            if length >= MAX_MESSAGE {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "the message is too long",
                ));
            }
            if end.is_some() {
                let line = buffer.drain(..=length).take(length).collect();
                return String::from_utf8(line)
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error));
            }
            searched = length;
            buffer.resize(length + CHUNK, 0);
            let read = self.read(&mut buffer[length..]);
            buffer.truncate(length + *read.as_ref().unwrap_or(&0));
            read?;
        }
    }

    fn read(&self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = self.closing.run(&self.handle, None, |state| {
            // SAFETY: `run` returns when Windows is done with the buffer and with `state`.
            unsafe { ReadFile(raw(&self.handle), Some(buffer), None, Some(state)) }
        });
        read.map_err(
            |error| match error.raw_os_error().map(|code| WIN32_ERROR(code as u32)) {
                Some(ERROR_BROKEN_PIPE | ERROR_PIPE_NOT_CONNECTED) => {
                    io::ErrorKind::UnexpectedEof.into()
                }
                _ => error,
            },
        )
    }

    /// `line` has no line end. After an error the connection is useless: a part may be sent.
    /// The server's end waits until the client has read all of it.
    pub fn write_line(&self, line: &str, limit: Duration) -> io::Result<()> {
        self.write(format!("{line}\n").as_bytes(), limit)
    }

    fn write(&self, bytes: &[u8], limit: Duration) -> io::Result<()> {
        let written = self.closing.run(&self.handle, Some(limit), |state| {
            // SAFETY: `run` returns when Windows is done with the bytes and with `state`.
            unsafe { WriteFile(raw(&self.handle), Some(bytes), None, Some(state)) }
        })?;
        match written == bytes.len() {
            true => Ok(()),
            false => Err(io::ErrorKind::WriteZero.into()),
        }
    }

    /// Ends every read and write with `ConnectionAborted`, now and later.
    pub fn close(&self) {
        self.closing.set();
    }

    /// The id of the process that listens. Only for the client's end.
    pub fn server_process(&self) -> io::Result<u32> {
        let mut id = 0;
        // SAFETY: the handle is open, and `id` is writable.
        unsafe { GetNamedPipeServerProcessId(raw(&self.handle), &mut id) }?;
        Ok(id)
    }
}

/// Another program, to learn when it ends.
pub(crate) struct Process(OwnedHandle);

impl Process {
    pub fn open(id: u32) -> io::Result<Self> {
        // SAFETY: no preconditions.
        let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, id) }?;
        Ok(Self(owned(process)))
    }

    /// Whether it ended within `limit`.
    pub fn wait(&self, limit: Duration) -> bool {
        // SAFETY: the handle is open.
        unsafe { WaitForSingleObject(raw(&self.0), milliseconds(limit)) == WAIT_OBJECT_0 }
    }
}

pub(crate) struct Listener {
    name: String,
    /// Waits for the next client. While it exists, no other program can take the name.
    instance: Mutex<Option<OwnedHandle>>,
    closing: Signal,
}

impl Listener {
    /// Fails if another program listens at `name`.
    pub fn new(name: &str) -> io::Result<Self> {
        Ok(Self {
            name: name.to_owned(),
            instance: Mutex::new(Some(create(name, true)?)),
            closing: Signal::new()?,
        })
    }

    pub fn accept(&self) -> io::Result<Pipe> {
        let mut instance = self.instance.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            let handle = match instance.take() {
                Some(handle) => handle,
                None => create(&self.name, false)?,
            };
            let connected = self.closing.run(&handle, None, |state| {
                // SAFETY: `run` returns when Windows is done with `state`.
                unsafe { ConnectNamedPipe(raw(&handle), Some(state)) }
            });
            let code = match &connected {
                Ok(_) => None,
                Err(error) => error.raw_os_error().map(|code| WIN32_ERROR(code as u32)),
            };
            // Without a new instance now, the next call tries again.
            *instance = create(&self.name, false).ok();
            match code {
                // It came before the call, and may have left again.
                Some(ERROR_PIPE_CONNECTED) => {}
                Some(ERROR_NO_DATA) => continue,
                _ => drop(connected?),
            }
            return Pipe::new(handle);
        }
    }

    /// Ends a waiting `accept` and all later ones.
    pub fn close(&self) {
        self.closing.set();
    }
}

/// An event that stays set.
struct Signal(OwnedHandle);

impl Signal {
    fn new() -> io::Result<Self> {
        // SAFETY: no preconditions.
        let event = unsafe { CreateEventW(None, true, false, None) }?;
        Ok(Self(owned(event)))
    }

    fn set(&self) {
        // SAFETY: the event is open.
        let _ = unsafe { SetEvent(raw(&self.0)) };
    }

    fn is_set(&self) -> bool {
        // SAFETY: the event is open.
        unsafe { WaitForSingleObject(raw(&self.0), 0) == WAIT_OBJECT_0 }
    }

    /// Runs one overlapped operation on `handle` to its end, which comes early when this signal is
    /// set or the time is over. In every case Windows does not use the operation's memory
    /// afterwards. Returns the number of bytes.
    fn run(
        &self,
        handle: &OwnedHandle,
        limit: Option<Duration>,
        start: impl FnOnce(*mut OVERLAPPED) -> windows::core::Result<()>,
    ) -> io::Result<usize> {
        if self.is_set() {
            return Err(io::ErrorKind::ConnectionAborted.into());
        }
        let done = Self::new()?;
        let mut state = OVERLAPPED {
            hEvent: raw(&done.0),
            ..Default::default()
        };
        if let Err(error) = start(&mut state)
            && !is(&error, ERROR_IO_PENDING)
        {
            return Err(error.into());
        }
        let limit = limit.map_or(INFINITE, milliseconds);
        // SAFETY: both events are open.
        let ended = unsafe { WaitForMultipleObjects(&[raw(&done.0), raw(&self.0)], false, limit) };
        if ended != WAIT_OBJECT_0 {
            // SAFETY: `state` belongs to an operation on `handle`. It may have ended just now.
            let _ = unsafe { CancelIoEx(raw(handle), Some(&state)) };
        }
        let mut count = 0;
        // SAFETY: as above. This waits until Windows is done with `state`.
        let result = unsafe { GetOverlappedResult(raw(handle), &state, &mut count, true) };
        match result {
            Ok(()) => Ok(count as usize),
            Err(_) if ended == WAIT_TIMEOUT => Err(io::ErrorKind::TimedOut.into()),
            Err(_) if self.is_set() => Err(io::ErrorKind::ConnectionAborted.into()),
            Err(error) => Err(error.into()),
        }
    }
}

/// An instance of the pipe that only the current user can open.
fn create(name: &str, is_first: bool) -> io::Result<OwnedHandle> {
    // Not the owner's rights: the files of an elevated program belong to all administrators.
    let access = HSTRING::from(format!("D:P(A;;GA;;;{})", user_sid()?));
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: the text is valid, and `descriptor` is writable.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            &access,
            SDDL_REVISION_1,
            &mut descriptor,
            None,
        )
    }?;
    let _freed_at_the_end = Local(descriptor.0);
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: false.into(),
    };
    let mut mode = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
    if is_first {
        mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    // SAFETY: the name and the attributes are valid and live through the call.
    let handle = unsafe {
        CreateNamedPipeW(
            &HSTRING::from(name),
            mode,
            PIPE_TYPE_BYTE | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            // No buffer: what the server wrote is what the client read.
            0,
            CHUNK as u32,
            0,
            Some(&attributes),
        )
    };
    if handle.is_invalid() {
        return Err(Error::from_thread().into());
    }
    Ok(owned(handle))
}

fn user_sid() -> io::Result<String> {
    let mut token = HANDLE::default();
    // SAFETY: `token` is writable.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }?;
    let token = owned(token);
    let mut size = 0;
    // SAFETY: without a buffer it only tells the size, as an error.
    let _ = unsafe { GetTokenInformation(raw(&token), TokenUser, None, 0, &mut size) };
    // Of `u64`, for the alignment of `TOKEN_USER`.
    let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
    let start = buffer.as_mut_ptr().cast();
    // SAFETY: the buffer has room for `size` bytes, and holds a `TOKEN_USER` afterwards. Its SID
    // points into the buffer.
    unsafe {
        GetTokenInformation(raw(&token), TokenUser, Some(start), size, &mut size)?;
        text_of((*start.cast::<TOKEN_USER>()).User.Sid)
    }
}

/// # Safety
///
/// `sid` must be valid.
unsafe fn text_of(sid: PSID) -> io::Result<String> {
    let mut text = PWSTR::null();
    // SAFETY: `sid` is valid, `text` is writable and a valid string afterwards.
    unsafe {
        ConvertSidToStringSidW(sid, &mut text)?;
        let _freed_at_the_end = Local(text.0.cast());
        text.to_string().map_err(io::Error::other)
    }
}

/// Memory that Windows allocated for the caller.
struct Local(*mut c_void);

impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: made only from memory that has to be freed this way, and nobody else does it.
        unsafe { LocalFree(Some(HLOCAL(self.0))) };
    }
}

fn raw(handle: &OwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

/// `handle` must be open and belong to nobody else.
fn owned(handle: HANDLE) -> OwnedHandle {
    // SAFETY: every caller passes a handle that it just got from Windows.
    unsafe { OwnedHandle::from_raw_handle(handle.0) }
}

fn is(error: &Error, code: WIN32_ERROR) -> bool {
    WIN32_ERROR::from_error(error) == Some(code)
}

/// Rounded up, so that a wait does not end too early. Never [`INFINITE`].
fn milliseconds(limit: Duration) -> u32 {
    let milliseconds = limit.as_nanos().div_ceil(1_000_000);
    u32::try_from(milliseconds)
        .unwrap_or(INFINITE)
        .min(INFINITE - 1)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::ErrorKind;
    use std::sync::Arc;
    use std::thread;
    use std::time::Instant;

    use windows::Win32::Security::Authorization::{GetSecurityInfo, SE_KERNEL_OBJECT};
    use windows::Win32::Security::{ACCESS_ALLOWED_ACE, ACL, DACL_SECURITY_INFORMATION, GetAce};

    use super::*;

    const LIMIT: Duration = Duration::from_secs(5);

    pub fn name(test: &str) -> String {
        format!(r"\\.\pipe\lrs-control-{}-{test}", std::process::id())
    }

    /// Both ends: of the listener's side, then of the client's.
    fn pair(test: &str) -> (Arc<Pipe>, Arc<Pipe>) {
        let listener = Listener::new(&name(test)).unwrap();
        let client = Pipe::connect(&name(test), LIMIT).unwrap();
        (Arc::new(listener.accept().unwrap()), Arc::new(client))
    }

    fn read(pipe: &Arc<Pipe>) -> thread::JoinHandle<io::Result<String>> {
        let pipe = Arc::clone(pipe);
        thread::spawn(move || pipe.read_line(&mut Vec::new()))
    }

    fn kind<T: std::fmt::Debug>(result: io::Result<T>) -> ErrorKind {
        result.unwrap_err().kind()
    }

    #[test]
    fn both_ends_talk_at_once() {
        let (a, b) = pair("both");
        for _ in 0..100 {
            let (at_a, at_b) = (read(&a), read(&b));
            a.write_line("from a", LIMIT).unwrap();
            b.write_line("from b", LIMIT).unwrap();
            assert_eq!(at_a.join().unwrap().unwrap(), "from b");
            assert_eq!(at_b.join().unwrap().unwrap(), "from a");
        }
    }

    #[test]
    fn lines_arrive_whole() {
        let (a, b) = pair("whole");
        let long = "x".repeat(MAX_MESSAGE - 1);
        let reader = {
            let b = Arc::clone(&b);
            thread::spawn(move || {
                let mut buffer = Vec::new();
                let lines = [(); 5].map(|()| b.read_line(&mut buffer).unwrap());
                (lines, buffer)
            })
        };
        a.write_line(&long, LIMIT).unwrap();
        a.write(b"one\ntwo\n", LIMIT).unwrap();
        // Three pieces, cut inside of letters.
        let letters = "Тема\nend\n".as_bytes();
        for piece in [&letters[..1], &letters[1..5], &letters[5..]] {
            a.write(piece, LIMIT).unwrap();
            thread::sleep(Duration::from_millis(10));
        }
        let ([first, rest @ ..], buffer) = reader.join().unwrap();
        assert!(first == long);
        assert_eq!(rest, ["one", "two", "Тема", "end"]);
        assert!(buffer.is_empty());
    }

    #[test]
    fn a_line_that_is_too_long_is_an_error() {
        let (a, b) = pair("long");
        let writer = thread::spawn(move || a.write(&vec![b'x'; 2 * MAX_MESSAGE], LIMIT));
        let mut buffer = Vec::new();
        assert_eq!(kind(b.read_line(&mut buffer)), ErrorKind::InvalidData);
        assert!(buffer.len() <= MAX_MESSAGE + CHUNK, "{}", buffer.len());
        b.close();
        drop(b);
        assert!(writer.join().unwrap().is_err());

        let (a, b) = pair("a-byte-too-long");
        let reader = read(&a);
        b.write_line(&"x".repeat(MAX_MESSAGE), LIMIT).unwrap();
        assert_eq!(kind(reader.join().unwrap()), ErrorKind::InvalidData);
    }

    #[test]
    fn bytes_that_are_no_text_are_an_error() {
        let (a, b) = pair("no-text");
        b.write(b"\xff\n", LIMIT).unwrap();
        assert_eq!(kind(a.read_line(&mut Vec::new())), ErrorKind::InvalidData);
    }

    #[test]
    fn a_write_to_a_silent_end_times_out() {
        let (a, b) = pair("silent");
        let long = "x".repeat(MAX_MESSAGE - 1);
        // One byte is too much for the server's end, because it waits for the reader.
        for (end, line) in [(&b, &*long), (&a, "")] {
            let started = Instant::now();
            let written = end.write_line(line, Duration::from_millis(100));
            assert_eq!(kind(written), ErrorKind::TimedOut);
            assert!(started.elapsed() < Duration::from_secs(2));
        }
    }

    #[test]
    fn closing_ends_a_waiting_read() {
        let (a, _b) = pair("close-read");
        let reader = read(&a);
        thread::sleep(Duration::from_millis(50));
        a.close();
        assert_eq!(kind(reader.join().unwrap()), ErrorKind::ConnectionAborted);
        assert_eq!(
            kind(a.read_line(&mut Vec::new())),
            ErrorKind::ConnectionAborted
        );
        assert_eq!(kind(a.write_line("x", LIMIT)), ErrorKind::ConnectionAborted);
    }

    /// Without a gap between "is it closed" and the start of a read.
    #[test]
    fn closing_ends_a_read_that_starts_now() {
        let listener = Listener::new(&name("close-race")).unwrap();
        for _ in 0..500 {
            let _client = Pipe::connect(&name("close-race"), LIMIT).unwrap();
            let pipe = Arc::new(listener.accept().unwrap());
            let reader = read(&pipe);
            pipe.close();
            assert_eq!(kind(reader.join().unwrap()), ErrorKind::ConnectionAborted);
        }
    }

    #[test]
    fn closing_ends_a_waiting_accept() {
        let listener = Arc::new(Listener::new(&name("close-accept")).unwrap());
        let accepting = {
            let listener = Arc::clone(&listener);
            thread::spawn(move || listener.accept().map(drop))
        };
        thread::sleep(Duration::from_millis(50));
        listener.close();
        assert_eq!(
            kind(accepting.join().unwrap()),
            ErrorKind::ConnectionAborted
        );
        assert_eq!(
            kind(listener.accept().map(drop)),
            ErrorKind::ConnectionAborted
        );
    }

    #[test]
    fn the_other_end_is_told() {
        for client_goes in [true, false] {
            let (a, b) = pair("told");
            let (stays, goes) = if client_goes { (a, b) } else { (b, a) };
            let reader = read(&stays);
            drop(goes);
            assert_eq!(kind(reader.join().unwrap()), ErrorKind::UnexpectedEof);
        }
    }

    #[test]
    fn nobody_there_is_not_found() {
        let started = Instant::now();
        let connected = Pipe::connect(&name("nobody"), LIMIT).map(drop);
        assert_eq!(kind(connected), ErrorKind::NotFound);
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn nobody_accepts_in_time() {
        let _listener = Listener::new(&name("busy")).unwrap();
        let _first = Pipe::connect(&name("busy"), LIMIT).unwrap();
        let second = Pipe::connect(&name("busy"), Duration::from_millis(100)).map(drop);
        assert_eq!(kind(second), ErrorKind::TimedOut);
    }

    #[test]
    fn many_clients_connect_at_once() {
        let listener = Listener::new(&name("many")).unwrap();
        let clients = [(); 20].map(|()| thread::spawn(|| Pipe::connect(&name("many"), LIMIT)));
        let accepted = [(); 20].map(|()| listener.accept().unwrap());
        for client in clients {
            client.join().unwrap().unwrap();
        }
        drop(accepted);
    }

    #[test]
    fn a_client_that_left_at_once_harms_nobody() {
        let listener = Listener::new(&name("left")).unwrap();
        drop(Pipe::connect(&name("left"), LIMIT).unwrap());
        let next = thread::spawn(|| Pipe::connect(&name("left"), LIMIT).unwrap());
        // Either the lost client or the next one comes first.
        let accepted = listener.accept().unwrap();
        next.join().unwrap().write_line("x", LIMIT).unwrap();
        let line = accepted
            .read_line(&mut Vec::new())
            .or_else(|_| listener.accept()?.read_line(&mut Vec::new()));
        assert_eq!(line.unwrap(), "x");
    }

    #[test]
    fn only_one_listener_per_name() {
        let first = Listener::new(&name("one")).unwrap();
        assert!(Listener::new(&name("one")).is_err());
        drop(first);
        Listener::new(&name("one")).unwrap();
    }

    #[test]
    fn the_server_is_this_process() {
        let (_a, b) = pair("process");
        assert_eq!(b.server_process().unwrap(), std::process::id());
    }

    #[test]
    fn only_the_user_has_access() {
        let (a, _b) = pair("access");
        let mut acl: *mut ACL = std::ptr::null_mut();
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: the handle is open, and both pointers are writable.
        let result = unsafe {
            GetSecurityInfo(
                raw(&a.handle),
                SE_KERNEL_OBJECT,
                DACL_SECURITY_INFORMATION,
                None,
                None,
                Some(&mut acl),
                None,
                Some(&mut descriptor),
            )
        };
        assert!(result.is_ok(), "{result:?}");
        let _descriptor = Local(descriptor.0);
        assert!(!acl.is_null());
        // SAFETY: `acl` points into the descriptor, which lives on. The entry is of the kind that
        // `create` makes, and has the SID at its end.
        let (count, sid) = unsafe {
            let mut entry = std::ptr::null_mut();
            GetAce(acl, 0, &mut entry).unwrap();
            let entry = entry.cast::<ACCESS_ALLOWED_ACE>();
            let sid = PSID((&raw mut (*entry).SidStart).cast());
            ((*acl).AceCount, text_of(sid).unwrap())
        };
        assert_eq!((count, sid), (1, user_sid().unwrap()));
    }
}
