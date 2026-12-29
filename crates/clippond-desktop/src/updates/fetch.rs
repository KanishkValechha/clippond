//! Fetches a file with `curl`, which is part of macOS and which pacman needs too.
//! It knows the certificates and proxies of this computer, and it saves us an HTTP
//! client of our own for one request a day.

use super::Trouble;
use std::{
    io::{Read, Write},
    process::{Child, Command, Stdio},
};

const CURL: &str = "/usr/bin/curl";

/// Its exit codes where a server can't be reached: no address for a name, nobody there,
/// no answer in time, and somebody in between who isn't that server.
const UNREACHED: [i32; 5] = [5, 6, 7, 28, 35];

/// See [`super::Outside::fetch`]. The address comes from us, or from a file that we
/// signed.
pub fn fetch(
    url: &str,
    limit: u64,
    into: &mut dyn Write,
    so_far: &dyn Fn(u64),
) -> Result<(), Trouble> {
    let mut curl = start(url).map_err(|_| Trouble::Server)?;
    let copied = copy(&mut curl, limit, into, so_far);
    if copied.is_err() {
        let _ = curl.kill();
    }
    let ended = curl.wait_with_output().map_err(|_| Trouble::Server)?;
    copied?;
    let asked = ended.stderr.iter().any(|b| (b'1'..=b'9').contains(b));
    outcome(ended.status.code(), asked)
}

/// GitHub may have been `asked` although nothing came: it leads to another server, or
/// stays silent.
fn outcome(code: Option<i32>, asked: bool) -> Result<(), Trouble> {
    match code {
        Some(0) => Ok(()),
        Some(code) if UNREACHED.contains(&code) && !asked => Err(Trouble::Offline),
        _ => Err(Trouble::Server),
    }
}

fn start(url: &str) -> std::io::Result<Child> {
    // A test has a server of its own on this computer, and no certificate.
    let encrypted = !url.starts_with("http://127.0.0.1:");
    let only = if encrypted { "=https" } else { "=http" };
    Command::new(CURL)
        // This has to come first. The user's own settings could add anything.
        .arg("--disable")
        .args(["--silent", "--fail", "--location", "--max-redirs", "5"])
        .args(["--proto", only, "--proto-redir", only])
        // Nothing about the version, the computer or the user.
        .args(["--user-agent", "Clippond"])
        .args(["--connect-timeout", "20"])
        // Slower than this for so long, and nobody would wait for it.
        .args(["--speed-limit", "1000", "--speed-time", "30"])
        // How often it was led elsewhere, and when the encrypted connection stood, which the
        // request follows at once. Both are zero if nobody was asked. That is all it says there.
        .args([
            "--write-out",
            "%{stderr}%{num_redirects} %{time_appconnect}",
        ])
        .args(["--", url])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
}

fn copy(
    curl: &mut Child,
    limit: u64,
    into: &mut dyn Write,
    so_far: &dyn Fn(u64),
) -> Result<(), Trouble> {
    let mut from = curl.stdout.take().ok_or(Trouble::Server)?;
    let (mut piece, mut total) = (vec![0; 64 * 1024], 0);
    loop {
        let n = from.read(&mut piece).map_err(|_| Trouble::Server)?;
        if n == 0 {
            return Ok(());
        }
        total += n as u64;
        // Whatever this is, it isn't what we came for.
        if total > limit {
            return Err(Trouble::NotOurs);
        }
        into.write_all(&piece[..n]).map_err(|_| Trouble::Disk)?;
        so_far(total);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io, net::TcpListener, thread};

    /// A server for one request. Gives its address, and what it was asked at the end.
    fn serve(answer: Vec<u8>) -> (String, thread::JoinHandle<String>) {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/file", server.local_addr().unwrap());
        let served = thread::spawn(move || {
            let (mut caller, _) = server.accept().unwrap();
            let mut asked = [0; 4096];
            let n = caller.read(&mut asked).unwrap();
            // It may have hung up already, which is what is being tested.
            let _ = caller.write_all(&answer);
            String::from_utf8_lossy(&asked[..n]).into_owned()
        });
        (url, served)
    }

    fn answer(status: &str, length: usize, body: &[u8]) -> Vec<u8> {
        let head = format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\n\r\n");
        [head.as_bytes(), body].concat()
    }

    fn get(answer: Vec<u8>, limit: u64) -> (Result<(), Trouble>, Vec<u8>, String) {
        let (url, served) = serve(answer);
        let mut file = Vec::new();
        let done = fetch(&url, limit, &mut file, &|_| ());
        (done, file, served.join().unwrap())
    }

    #[test]
    fn asks_for_the_file_and_says_nothing_about_us() {
        let (done, file, asked) = get(answer("200 OK", 5, b"hello"), 5);
        assert_eq!((done, file.as_slice()), (Ok(()), &b"hello"[..]));
        let mut lines: Vec<_> = asked.trim().lines().skip(1).collect();
        lines.retain(|l| !l.starts_with("Host: 127.0.0.1"));
        assert_eq!(lines, ["User-Agent: Clippond", "Accept: */*"]);
    }

    #[test]
    fn takes_only_a_whole_file_of_the_right_size() {
        for (what, answer, limit, why) in [
            (
                "missing",
                answer("404 Not Found", 2, b"no"),
                9,
                Trouble::Server,
            ),
            (
                "too many",
                answer("429 Too Many", 0, b""),
                9,
                Trouble::Server,
            ),
            ("cut off", answer("200 OK", 9, b"hello"), 9, Trouble::Server),
            (
                "too much",
                answer("200 OK", 6, b"hello!"),
                5,
                Trouble::NotOurs,
            ),
        ] {
            assert_eq!(get(answer, limit).0, Err(why), "{what}");
        }
        // Nobody listens there any more.
        let (url, _) = {
            let server = TcpListener::bind("127.0.0.1:0").unwrap();
            (format!("http://{}/", server.local_addr().unwrap()), server)
        };
        let nobody = fetch(&url, 9, &mut io::sink(), &|_| ());
        assert_eq!(nobody, Err(Trouble::Offline));
    }

    #[test]
    fn silence_is_no_answer() {
        assert_eq!(outcome(Some(28), false), Err(Trouble::Offline));
        // It heard us, and that counts.
        assert_eq!(outcome(Some(28), true), Err(Trouble::Server));
    }

    /// Or we would ask GitHub every hour where its other server is blocked.
    #[test]
    fn who_leads_us_to_nobody_has_answered() {
        let nobody = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let there = format!("HTTP/1.1 302 Found\r\nLocation: http://{nobody}/\r\n\r\n");
        assert_eq!(get(there.into(), 9).0, Err(Trouble::Server));
    }

    #[test]
    fn a_full_disk_ends_it() {
        struct Full;
        impl Write for Full {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::ErrorKind::StorageFull.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let (url, _served) = serve(answer("200 OK", 5, b"hello"));
        let done = fetch(&url, 5, &mut Full, &|_| ());
        assert_eq!(done, Err(Trouble::Disk));
    }
}
