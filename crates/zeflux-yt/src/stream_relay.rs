//! Hands YouTube video to `ffmpeg` at the full speed of the connection.
//!
//! YouTube slows a request for a whole file down to about twice the bitrate of the video. That leaves
//! too little to start and seek quickly, to catch up with the sound or to play faster. Requests for a
//! few megabytes come at full speed, but `ffmpeg` cannot split its request into these. So it reads from
//! this relay, on the loopback interface, which does.

use crate::download::extract_clen_from_url;
use crate::http::shared_http_client;
use parking_lot::Mutex;
use reqwest::header::{ACCEPT_ENCODING, RANGE, USER_AGENT};
use reqwest::{Client, Response, StatusCode};
use std::collections::VecDeque;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Handle;
use tokio::time::{sleep, timeout};
use tracing::debug;
use url::Url;

/// The first request after a start or a seek asks for this much, each one after it for twice as much as
/// the one before, up to the largest.
const FIRST_PIECE: u64 = 1024 * 1024;
const LARGEST_PIECE: u64 = 8 * 1024 * 1024;

/// How long YouTube may stay silent in the middle of a piece, and how often in a row it may fail.
const SILENCE: Duration = Duration::from_secs(12);
const MAX_FAILURES: u32 = 5;

/// One video plays at a time. A few more stay readable while `ffmpeg` moves from one to the next.
const KEPT_STREAMS: usize = 4;
const MAX_REQUEST_HEAD: usize = 16 * 1024;

struct Stream {
    /// The path the stream is found under. It cannot be guessed, so other programs cannot read it.
    path: String,
    url: String,
    size: u64,
}

type Streams = Arc<Mutex<VecDeque<Arc<Stream>>>>;

/// The relay. It listens for as long as the runtime it was started on.
pub struct StreamRelay {
    address: SocketAddr,
    streams: Streams,
}

impl StreamRelay {
    pub fn start(runtime: &Handle) -> io::Result<Self> {
        Self::start_with(runtime, shared_http_client())
    }

    fn start_with(runtime: &Handle, client: Client) -> io::Result<Self> {
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?;
        let listener = {
            let _on_runtime = runtime.enter();
            TcpListener::from_std(listener)?
        };
        let streams = Streams::default();
        let known = Arc::clone(&streams);
        runtime.spawn(async move {
            loop {
                match listener.accept().await {
                    Ok((socket, _)) => {
                        tokio::spawn(answer(socket, Arc::clone(&known), client.clone()));
                    }
                    // Too many open files, for one. That passes.
                    Err(_) => sleep(Duration::from_millis(50)).await,
                }
            }
        });
        Ok(Self { address, streams })
    }

    /// Where to read `url` from instead of YouTube. `None` unless it is a file there of known size.
    pub fn address_of(&self, url: &str) -> Option<String> {
        let parsed = Url::parse(url).ok()?;
        if parsed.scheme() != "https" || !parsed.host_str()?.ends_with(".googlevideo.com") {
            return None;
        }
        Some(self.add(url, extract_clen_from_url(url)?))
    }

    fn add(&self, url: &str, size: u64) -> String {
        let mut streams = self.streams.lock();
        let known = streams.iter().find(|stream| stream.url == url).map(|s| s.path.clone());
        let path = known.unwrap_or_else(|| {
            let path = format!("/{}", uuid::Uuid::new_v4().simple());
            let stream = Stream { path: path.clone(), url: url.to_string(), size };
            streams.push_back(Arc::new(stream));
            while streams.len() > KEPT_STREAMS {
                streams.pop_front();
            }
            path
        });
        format!("http://{}{path}", self.address)
    }
}

/// What a request asks for: a path, the bytes from `from` on, up to `until` if that is given.
#[derive(Debug, PartialEq)]
struct Request<'a> {
    path: &'a str,
    from: u64,
    until: Option<u64>,
    ranged: bool,
    user_agent: Option<&'a str>,
}

impl<'a> Request<'a> {
    fn parse(head: &'a str) -> Option<Self> {
        let mut lines = head.split("\r\n");
        let path = lines.next()?.strip_prefix("GET ")?.split(' ').next()?;
        let mut request = Self { path, from: 0, until: None, ranged: false, user_agent: None };
        for line in lines {
            let Some((name, value)) = line.split_once(':') else {
                continue;
            };
            let value = value.trim();
            if name.eq_ignore_ascii_case("range") {
                let (from, last) = value.strip_prefix("bytes=")?.split_once('-')?;
                request.from = from.parse().ok()?;
                request.until = last.parse().ok().map(|last: u64| last.saturating_add(1));
                request.ranged = true;
            } else if name.eq_ignore_ascii_case("user-agent") {
                request.user_agent = Some(value);
            }
        }
        Some(request)
    }
}

/// Answers one request. An error means that whoever asked has hung up, which `ffmpeg` does to seek.
async fn answer(mut socket: TcpStream, streams: Streams, client: Client) -> io::Result<()> {
    socket.set_nodelay(true)?;
    let head = read_head(&mut socket).await?;
    let request = Request::parse(&head);
    let found = request.as_ref().and_then(|request| {
        streams.lock().iter().find(|stream| stream.path == request.path).cloned()
    });
    let (Some(request), Some(stream)) = (request, found) else {
        return refuse(&mut socket, StatusCode::NOT_FOUND).await;
    };
    let until = request.until.unwrap_or(stream.size).min(stream.size);
    if request.from >= until {
        return refuse(&mut socket, StatusCode::RANGE_NOT_SATISFIABLE).await;
    }

    let mut at = request.from;
    let mut piece = FIRST_PIECE;
    let mut failures = 0;
    while at < until {
        let end = (at + piece).min(until);
        let mut ask = client
            .get(&stream.url)
            .header(RANGE, format!("bytes={at}-{}", end - 1))
            .header(ACCEPT_ENCODING, "identity")
            // The reader sets the pace: a paused video keeps its request open.
            .timeout(Duration::from_secs(24 * 3600));
        if let Some(user_agent) = request.user_agent {
            ask = ask.header(USER_AGENT, user_agent);
        }
        let started_at = at;
        match timeout(SILENCE, ask.send()).await {
            Ok(Ok(response)) if response.status() == StatusCode::PARTIAL_CONTENT => {
                if at == request.from {
                    socket.write_all(head_of_answer(&request, until, stream.size).as_bytes()).await?;
                }
                at = pass_on(response, &mut socket, at, end).await?;
            }
            // Refused before anything was sent: `ffmpeg` and the app see the reason.
            Ok(Ok(response)) if at == request.from => {
                return refuse(&mut socket, response.status()).await;
            }
            _ => {}
        }
        if at == end {
            piece = (piece * 2).min(LARGEST_PIECE);
        } else {
            failures = if at > started_at { 1 } else { failures + 1 };
            debug!(at, failures, "a piece of the video broke off");
            if failures > MAX_FAILURES {
                // The answer ends early, and `ffmpeg` asks again for the rest.
                break;
            }
            sleep(Duration::from_millis(150) * failures).await;
        }
    }
    socket.shutdown().await
}

/// Copies a piece that starts at `at` and ends before `end`. Returns how far it got.
async fn pass_on(
    mut response: Response,
    socket: &mut TcpStream,
    mut at: u64,
    end: u64,
) -> io::Result<u64> {
    while let Ok(Ok(Some(bytes))) = timeout(SILENCE, response.chunk()).await {
        let size = bytes.len().min((end - at) as usize);
        socket.write_all(&bytes[..size]).await?;
        at += size as u64;
        if at == end {
            break;
        }
    }
    Ok(at)
}

fn head_of_answer(request: &Request, until: u64, size: u64) -> String {
    let (status, range) = if request.ranged {
        let range = format!("Content-Range: bytes {}-{}/{size}\r\n", request.from, until - 1);
        ("206 Partial Content", range)
    } else {
        ("200 OK", String::new())
    };
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/octet-stream\r\nAccept-Ranges: bytes\r\n\
         {range}Content-Length: {}\r\nConnection: close\r\n\r\n",
        until - request.from
    )
}

async fn refuse(socket: &mut TcpStream, status: StatusCode) -> io::Result<()> {
    let head = format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    socket.write_all(head.as_bytes()).await?;
    socket.shutdown().await
}

/// Reads up to the empty line that ends the head of a request.
async fn read_head(socket: &mut TcpStream) -> io::Result<String> {
    let mut head = Vec::new();
    while !head.windows(4).any(|end| end == b"\r\n\r\n") {
        if head.len() > MAX_REQUEST_HEAD || socket.read_buf(&mut head).await? == 0 {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    String::from_utf8(head).map_err(|_| io::ErrorKind::InvalidData.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const SIZE: usize = 5_000_000;

    fn video() -> Vec<u8> {
        (0..SIZE).map(|i| (i % 251) as u8).collect()
    }

    /// Stands in for YouTube. It notes the ranges it is asked for, answers with `status`, and breaks
    /// off in the middle of the answer whose number is `broken`.
    async fn youtube(status: u16, broken: usize) -> (String, Arc<Mutex<Vec<(usize, usize)>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/videoplayback", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (notes, count) = (Arc::clone(&asked), Arc::new(AtomicUsize::new(0)));
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let (notes, count) = (Arc::clone(&notes), Arc::clone(&count));
                tokio::spawn(async move {
                    let head = read_head(&mut socket).await.unwrap();
                    let request = Request::parse(&head).unwrap();
                    let (from, until) = (request.from as usize, request.until.unwrap() as usize);
                    notes.lock().push((from, until));
                    let number = count.fetch_add(1, Ordering::SeqCst);
                    let sent = if number == broken { (until - from) / 2 } else { until - from };
                    let head = format!(
                        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        until - from
                    );
                    socket.write_all(head.as_bytes()).await.unwrap();
                    let _ = socket.write_all(&video()[from..from + sent]).await;
                });
            }
        });
        (url, asked)
    }

    async fn relay_to(url: &str) -> (StreamRelay, String) {
        let relay = StreamRelay::start_with(&Handle::current(), Client::new()).unwrap();
        let address = relay.add(url, SIZE as u64);
        (relay, address)
    }

    #[tokio::test]
    async fn a_file_arrives_whole_in_growing_pieces() {
        let (url, asked) = youtube(206, usize::MAX).await;
        let (_relay, address) = relay_to(&url).await;
        let answer = Client::new().get(&address).header(RANGE, "bytes=1000-").send().await.unwrap();
        assert_eq!(answer.status(), 206);
        assert_eq!(answer.headers()["content-range"], "bytes 1000-4999999/5000000");
        assert!(answer.bytes().await.unwrap() == video()[1000..]);
        let first = 1000 + FIRST_PIECE as usize;
        assert_eq!(
            *asked.lock(),
            [(1000, first), (first, first + 2 * FIRST_PIECE as usize), (3_146_728, SIZE)]
        );
    }

    #[tokio::test]
    async fn a_piece_that_breaks_off_goes_on_where_it_stopped() {
        let (url, asked) = youtube(206, 1).await;
        let (_relay, address) = relay_to(&url).await;
        let answer = Client::new().get(&address).send().await.unwrap();
        assert_eq!(answer.status(), 200);
        assert!(answer.bytes().await.unwrap() == video());
        assert!(asked.lock().len() >= 3);
    }

    #[tokio::test]
    async fn a_refusal_keeps_its_reason_and_unknown_paths_lead_nowhere() {
        let (url, _) = youtube(403, usize::MAX).await;
        let (relay, address) = relay_to(&url).await;
        let status = |address: String| async move {
            Client::new().get(address).send().await.unwrap().status().as_u16()
        };
        assert_eq!(status(address).await, 403);
        assert_eq!(status(format!("http://{}/videoplayback", relay.address)).await, 404);
    }

    #[tokio::test]
    async fn only_files_on_the_servers_of_youtube_are_relayed() {
        let relay = StreamRelay::start(&Handle::current()).unwrap();
        let file = "https://rr1---sn-abc.googlevideo.com/videoplayback?itag=137&clen=5000";
        let address = relay.address_of(file).expect("relayed");
        assert!(address.starts_with("http://127.0.0.1:"));
        assert_eq!(relay.address_of(file), Some(address), "the same file keeps its address");
        for other in [
            "https://rr1---sn-abc.googlevideo.com/videoplayback?itag=137",
            "https://manifest.googlevideo.com/api/manifest/hls_variant/index.m3u8",
            "https://googlevideo.com.example.org/videoplayback?clen=5000",
            "http://rr1---sn-abc.googlevideo.com/videoplayback?clen=5000",
            "/Users/demo/video.mp4",
        ] {
            assert_eq!(relay.address_of(other), None, "{other}");
        }
        for number in 0..KEPT_STREAMS + 3 {
            relay.address_of(&format!("{file}&n={number}"));
        }
        assert_eq!(relay.streams.lock().len(), KEPT_STREAMS);
    }

    #[test]
    fn requests_are_read_the_way_ffmpeg_writes_them() {
        let head = "GET /abc HTTP/1.1\r\nUser-Agent: Lavf/60.3.100\r\nAccept: */*\r\n\
                    Range: bytes=4096-\r\nConnection: close\r\nHost: 127.0.0.1:5000\r\n\r\n";
        let expected = Request {
            path: "/abc",
            from: 4096,
            until: None,
            ranged: true,
            user_agent: Some("Lavf/60.3.100"),
        };
        assert_eq!(Request::parse(head), Some(expected));
        assert_eq!(Request::parse("POST /abc HTTP/1.1\r\n\r\n"), None);
    }
}
