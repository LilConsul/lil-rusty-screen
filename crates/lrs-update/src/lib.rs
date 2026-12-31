//! Finds a newer release on GitHub, remembers it for both programs, and starts its installer.
//!
//! The monitor calls what needs the network only in short processes of their own: WinHTTP keeps
//! more than a megabyte for as long as a process lives.

mod check;
mod install;
mod known;
mod release;
pub mod web;

pub use check::{ADDRESS, check};
pub use install::{can_install, fetch, forget_old, start};
pub use known::{Known, Started};
pub use release::{Installer, PAGE, Release, Version};

#[cfg(test)]
pub(crate) mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::path::PathBuf;
    use std::{fs, thread};

    /// An empty folder, removed at the end.
    pub struct Folder(pub PathBuf);

    impl Folder {
        pub fn new(name: &str) -> Self {
            let name = format!("lrs-update-{}-{name}", std::process::id());
            let path = std::env::temp_dir().join(name);
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// The address of a server that answers once, and promises `length` bytes.
    pub fn serve_part(status: &'static str, body: Vec<u8>, length: usize) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let lines = BufReader::new(&stream).lines();
            let request: Vec<_> = lines
                .map_while(Result::ok)
                .take_while(|line| !line.is_empty())
                .collect();
            assert!(request[0].starts_with("GET /a/b.png "), "{request:?}");
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        });
        format!("http://{address}/a/b.png")
    }

    pub fn serve(status: &'static str, body: impl Into<Vec<u8>>) -> String {
        let body = body.into();
        let length = body.len();
        serve_part(status, body, length)
    }
}
