//! Downloads through Windows, which knows the proxy and the certificates of the PC.

use std::ffi::c_void;
use std::fmt::Write;

use windows::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect,
    WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetTimeouts,
};
use windows::Win32::Security::Cryptography::{
    BCRYPT_ALG_HANDLE, BCRYPT_SHA1_ALG_HANDLE, BCRYPT_SHA256_ALG_HANDLE, BCryptHash,
};
use windows::core::{Error, HSTRING, PCWSTR, w};

/// In milliseconds: to find the server and to connect to it.
const CONNECT: i32 = 10_000;
/// In milliseconds, between two parts of the answer.
const ANSWER: i32 = 15_000;
const OK: u32 = 200;
const PART: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    /// What the server answered, if it did.
    pub status: Option<u32>,
    pub text: String,
}

impl From<String> for Problem {
    fn from(text: String) -> Self {
        Self { status: None, text }
    }
}

/// The file at `url`, or why there is none. More than `limit` bytes are an error.
pub fn get(url: &str, limit: usize) -> Result<Vec<u8>, Problem> {
    download(url, limit, &mut |_| {})
}

/// Like [`get`]. `progress` gets the number of bytes that are here.
pub fn download(
    url: &str,
    limit: usize,
    progress: &mut dyn FnMut(usize),
) -> Result<Vec<u8>, Problem> {
    let Address {
        is_secure,
        host,
        port,
        path,
    } = Address::parse(url).ok_or_else(|| format!("{url}: not a web address"))?;
    let problem = |error: Error| {
        // Windows has no text for the codes of WinHTTP here.
        let code = error.code().0 & 0xffff;
        Problem::from(format!("{host}: no connection (error {code})"))
    };
    // SAFETY: all texts end with a zero and outlive the calls.
    let session = Handle::new(unsafe {
        WinHttpOpen(
            w!("lil-rusty-screen"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        )
    })
    .map_err(problem)?;
    // SAFETY: `session` is open.
    unsafe { WinHttpSetTimeouts(session.0, CONNECT, CONNECT, ANSWER, ANSWER) }.map_err(problem)?;
    // SAFETY: `session` is open, and the text outlives the call.
    let server = unsafe { WinHttpConnect(session.0, &HSTRING::from(host), port, 0) };
    let server = Handle::new(server).map_err(problem)?;
    let flags = if is_secure {
        WINHTTP_FLAG_SECURE
    } else {
        WINHTTP_OPEN_REQUEST_FLAGS(0)
    };
    // SAFETY: `server` is open, all texts outlive the call, and no list of types is allowed.
    let request = Handle::new(unsafe {
        WinHttpOpenRequest(
            server.0,
            w!("GET"),
            &HSTRING::from(path),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        )
    })
    .map_err(problem)?;
    // SAFETY: `request` is open and has no body.
    unsafe {
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(problem)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(problem)?;
    }
    let status = status(&request).map_err(problem)?;
    if status != OK {
        return Err(Problem {
            status: Some(status),
            text: format!("{url}: the server answers {status}"),
        });
    }
    let mut body = Vec::new();
    loop {
        let start = body.len();
        body.resize(start + PART, 0);
        let mut count = 0;
        // SAFETY: `body` has room for `PART` bytes from `start` on.
        unsafe {
            let part = body[start..].as_mut_ptr().cast();
            WinHttpReadData(request.0, part, PART as u32, &mut count)
        }
        .map_err(problem)?;
        body.truncate(start + count as usize);
        if body.len() > limit {
            return Err(format!("{url}: larger than {limit} bytes").into());
        }
        if count == 0 {
            return Ok(body);
        }
        progress(body.len());
    }
}

fn status(request: &Handle) -> windows::core::Result<u32> {
    let mut status = 0_u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: `status` has room for `size` bytes, which this flag asks for.
    unsafe {
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut status).cast()),
            &mut size,
            std::ptr::null_mut(),
        )
    }?;
    Ok(status)
}

/// The name that Git gives to a file with this content.
pub fn git_hash(content: &[u8]) -> String {
    let mut object = format!("blob {}\0", content.len()).into_bytes();
    object.extend_from_slice(content);
    let mut hash = [0; 20];
    fill(BCRYPT_SHA1_ALG_HANDLE, &object, &mut hash);
    to_hex(&hash)
}

pub fn sha256(content: &[u8]) -> String {
    let mut hash = [0; 32];
    fill(BCRYPT_SHA256_ALG_HANDLE, content, &mut hash);
    to_hex(&hash)
}

fn fill(algorithm: BCRYPT_ALG_HANDLE, content: &[u8], hash: &mut [u8]) {
    // SAFETY: the algorithm is built into Windows, and both slices are valid.
    let result = unsafe { BCryptHash(algorithm, None, content, hash) };
    result.ok().expect("Windows knows the algorithm");
}

fn to_hex(hash: &[u8]) -> String {
    hash.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

struct Handle(*mut c_void);

impl Handle {
    fn new(handle: *mut c_void) -> windows::core::Result<Self> {
        if handle.is_null() {
            Err(Error::from_thread())
        } else {
            Ok(Self(handle))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is open and closed once.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

struct Address<'a> {
    is_secure: bool,
    host: &'a str,
    port: u16,
    path: &'a str,
}

impl<'a> Address<'a> {
    fn parse(url: &'a str) -> Option<Self> {
        let (scheme, rest) = url.split_once("://")?;
        let (is_secure, usual_port) = match scheme {
            "https" => (true, 443),
            "http" => (false, 80),
            _ => return None,
        };
        let (server, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        let (host, port) = match server.split_once(':') {
            Some((host, port)) => (host, port.parse().ok()?),
            None => (server, usual_port),
        };
        (!host.is_empty()).then_some(Self {
            is_secure,
            host,
            port,
            path,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;
    use crate::tests::serve;

    #[test]
    fn a_file_arrives_whole() {
        let body: Vec<u8> = (0..200_000_u32)
            .map(|number| (number % 251) as u8)
            .collect();
        assert_eq!(
            get(&serve("200 OK", body.clone()), body.len()).unwrap(),
            body
        );
        assert!(get(&serve("200 OK", ""), 0).unwrap().is_empty());
    }

    #[test]
    fn progress_grows_to_the_whole() {
        let mut seen = Vec::new();
        let address = serve("200 OK", vec![7; 200_000]);
        download(&address, 200_000, &mut |bytes| seen.push(bytes)).unwrap();
        assert!(
            seen.is_sorted() && seen.last() == Some(&200_000),
            "{seen:?}"
        );
    }

    #[test]
    fn sha256_is_the_known_one() {
        assert_eq!(
            sha256(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn what_goes_wrong_is_told() {
        let error = get(&serve("404 Not Found", "no"), 10).unwrap_err();
        assert_eq!(error.status, Some(404));
        let error = get(&serve("200 OK", vec![0; 11]), 10).unwrap_err();
        assert!(error.text.ends_with("larger than 10 bytes"), "{error:?}");
        for url in ["", "a/b", "file://C:/x", "https://", "http://a:b/"] {
            assert!(
                get(url, 10)
                    .unwrap_err()
                    .text
                    .ends_with("not a web address"),
                "{url}"
            );
        }
        let closed = {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            format!("http://{}/", listener.local_addr().unwrap())
        };
        let error = get(&closed, 10).unwrap_err();
        assert!(
            error.text.starts_with("127.0.0.1: no connection"),
            "{error:?}"
        );
    }

    #[test]
    fn hashes_are_those_of_git() {
        // From `git hash-object`.
        assert_eq!(git_hash(b""), "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391");
        assert_eq!(
            git_hash(b"hello\n"),
            "ce013625030ba8dba906f756967f9e9ca394464a"
        );
    }
}
