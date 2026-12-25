//! A download server on this computer. Like the official one it says where the package is kept
//! and sends the range asked for from there; it can also be as bad as the way to a real one gets.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

const CHUNK: usize = 64 * 1024;

/// How the package is sent from now on.
#[derive(Debug, Clone, Default)]
pub(super) struct Manners {
    /// For this many requests more: half of what was asked for, and the connection closed.
    pub cuts: usize,
    /// For requests from this byte on: half of what was asked for, and nothing after that.
    pub holds_from: Option<usize>,
    /// All of it, whatever range was asked for.
    pub ignores_ranges: bool,
    /// Not at all: a page comes instead, as in a hotel before one has paid.
    pub is_a_page: bool,
    /// With one byte changed.
    pub is_damaged: bool,
}

#[derive(Debug, Clone)]
pub(super) struct Request {
    pub path: String,
    /// The bytes it is answered with; none unless it is about the package itself.
    pub range: Range<usize>,
    /// How many of them went out.
    pub sent: usize,
}

pub(super) struct Server {
    shared: Arc<Shared>,
    accepting: Option<JoinHandle<()>>,
}

struct Shared {
    address: SocketAddr,
    name: String,
    package: &'static [u8],
    manners: Mutex<Manners>,
    requests: Mutex<Vec<Request>>,
    is_over: AtomicBool,
}

impl Server {
    /// Has `package` under `name`, and nothing else.
    pub(super) fn start(name: String, package: &'static [u8]) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let shared = Arc::new(Shared {
            address: listener.local_addr().unwrap(),
            name,
            package,
            manners: Mutex::default(),
            requests: Mutex::default(),
            is_over: AtomicBool::new(false),
        });
        let accepting = thread::spawn({
            let shared = Arc::clone(&shared);
            move || {
                for stream in listener.incoming() {
                    if shared.is_over.load(Ordering::SeqCst) {
                        return;
                    }
                    let Ok(stream) = stream else { continue };
                    let shared = Arc::clone(&shared);
                    thread::spawn(move || {
                        // Whoever asked may be gone at any moment.
                        let _ = shared.answer(&stream);
                    });
                }
            }
        });
        Self {
            shared,
            accepting: Some(accepting),
        }
    }

    /// The address the package's name goes after.
    pub(super) fn downloads(&self) -> String {
        format!("http://{}/releases", self.shared.address)
    }

    pub(super) fn behaves(&self, manners: Manners) {
        *self.shared.manners.lock().unwrap() = manners;
    }

    /// Everything it was asked so far, in that order.
    pub(super) fn requests(&self) -> Vec<Request> {
        self.shared.requests.lock().unwrap().clone()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shared.is_over.store(true, Ordering::SeqCst);
        // Wakes the thread that waits for connections.
        if TcpStream::connect(self.shared.address).is_ok()
            && let Some(accepting) = self.accepting.take()
        {
            let _ = accepting.join();
        }
    }
}

impl Shared {
    fn answer(&self, mut stream: &TcpStream) -> io::Result<()> {
        let mut lines = BufReader::new(stream).lines();
        let request = lines.next().transpose()?.unwrap_or_default();
        let mut asked = None;
        for line in lines {
            let line = line?;
            if line.is_empty() {
                break;
            }
            if let Some((name, value)) = line.split_once(':')
                && name.eq_ignore_ascii_case("range")
            {
                asked = parse_range(value.trim());
            }
        }
        let Some(path) = request
            .strip_prefix("GET ")
            .and_then(|rest| rest.split(' ').next())
        else {
            return Ok(());
        };
        if path == format!("/kept/{}", self.name) {
            return self.send(stream, path, asked);
        }
        self.note(path, 0..0);
        if path == format!("/releases/{}", self.name) {
            let place = format!("Location: http://{}/kept/{}\r\n", self.address, self.name);
            return stream.write_all(head("302 Found", 0, &place).as_bytes());
        }
        refuse(stream, "404 Not Found")
    }

    fn send(
        &self,
        mut stream: &TcpStream,
        path: &str,
        asked: Option<Range<usize>>,
    ) -> io::Result<()> {
        let manners = {
            let mut manners = self.manners.lock().unwrap();
            let now = manners.clone();
            manners.cuts = manners.cuts.saturating_sub(1);
            now
        };
        if manners.is_a_page {
            self.note(path, 0..0);
            return refuse(stream, "200 OK");
        }
        let size = self.package.len();
        let (status, range, part) = match asked.filter(|_| !manners.ignores_ranges) {
            Some(asked) => {
                let range = asked.start..asked.end.min(size);
                let part = format!(
                    "Content-Range: bytes {}-{}/{size}\r\n",
                    range.start,
                    range.end - 1
                );
                ("206 Partial Content", range, part)
            }
            None => ("200 OK", 0..size, String::new()),
        };
        let entry = self.note(path, range.clone());
        if range.is_empty() {
            return refuse(stream, "416 Range Not Satisfiable");
        }
        stream.write_all(head(status, range.len(), &part).as_bytes())?;
        let is_held = manners.holds_from.is_some_and(|from| range.start >= from);
        let end = if manners.cuts > 0 || is_held {
            range.start + range.len() / 2
        } else {
            range.end
        };
        let damaged = size / 2;
        for start in (range.start..end).step_by(CHUNK) {
            let mut chunk = self.package[start..end.min(start + CHUNK)].to_vec();
            if manners.is_damaged && (start..start + chunk.len()).contains(&damaged) {
                chunk[damaged - start] ^= 1;
            }
            stream.write_all(&chunk)?;
            self.requests.lock().unwrap()[entry].sent += chunk.len();
        }
        if is_held {
            // Whoever asked says no more; this ends once they are gone.
            let _ = stream.read_exact(&mut [0]);
        }
        Ok(())
    }

    /// Where in the list of requests it is now.
    fn note(&self, path: &str, range: Range<usize>) -> usize {
        let mut requests = self.requests.lock().unwrap();
        requests.push(Request {
            path: path.to_owned(),
            range,
            sent: 0,
        });
        requests.len() - 1
    }
}

/// With a page about it, which must not end up in a package.
fn refuse(mut stream: &TcpStream, status: &str) -> io::Result<()> {
    let page = format!("<html>{status}</html>\n");
    stream.write_all((head(status, page.len(), "") + &page).as_bytes())
}

fn head(status: &str, length: usize, more: &str) -> String {
    format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n{more}\r\n")
}

/// `bytes=<first>-<last>` or `bytes=<first>-`; what makes no sense counts as not said.
fn parse_range(value: &str) -> Option<Range<usize>> {
    let (first, last) = value.strip_prefix("bytes=")?.split_once('-')?;
    let first: usize = first.parse().ok()?;
    let end = if last.is_empty() {
        usize::MAX
    } else {
        last.parse::<usize>().ok()?.checked_add(1)?
    };
    (first < end).then_some(first..end)
}
