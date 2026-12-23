use super::*;
use std::cell::RefCell;

#[cfg(unix)]
fn file_limit() -> libc::rlim_t {
    let mut l = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `l` is valid.
    assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut l) }, 0);
    l.rlim_cur
}

/// Started by the next test, as launchd would start it.
#[cfg(unix)]
#[test]
#[ignore = "one half of another test"]
fn with_few_files() {
    assert_eq!(file_limit(), 256);
    allow_many_connections();
    assert_eq!(file_limit(), 8192);
}

#[cfg(unix)]
#[test]
fn a_program_from_launchd_gets_enough_files() {
    let me = std::env::current_exe().unwrap();
    let out = std::process::Command::new("/bin/sh")
        .args([
            "-c",
            "ulimit -Sn 256; exec \"$0\" --ignored --exact net::tests::with_few_files",
        ])
        .arg(me)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && said.contains("1 passed"), "{said}");
}

thread_local! {
    /// What the next watchers do, last one first. Each starts, or not, and
    /// then has this to say.
    static PLAN: RefCell<Vec<Option<Vec<bool>>>> = const { RefCell::new(Vec::new()) };
}

struct Fake {
    listed: bool,
    says: Vec<bool>,
}

impl Watcher for Fake {
    fn start() -> io::Result<Self> {
        let plan = PLAN
            .with_borrow_mut(Vec::pop)
            .expect("no more watchers than planned");
        let says = plan.ok_or_else(|| io::Error::other("it does not start"))?;
        Ok(Self {
            listed: false,
            says,
        })
    }
    fn poll(&mut self, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        if !std::mem::replace(&mut self.listed, true) {
            return Poll::Pending;
        }
        match self.says.pop() {
            Some(true) => Poll::Ready(Ok(())),
            Some(false) => Poll::Ready(Err(io::Error::other("it broke"))),
            None => Poll::Pending,
        }
    }
}

/// One that never worked again would leave us on a network that has gone.
#[tokio::test(start_paused = true)]
async fn a_watcher_that_fails_is_replaced() {
    let one = |says: &[bool]| Some(says.iter().rev().copied().collect());
    PLAN.set(vec![
        one(&[]),
        one(&[true, false]),
        None,
        None,
        one(&[true, false]),
    ]);
    let mut slot = None::<Fake>;
    let mut took = async || {
        let start = tokio::time::Instant::now();
        next_change(&mut slot).await;
        start.elapsed().as_secs()
    };
    assert_eq!(took().await, 0);
    // It breaks, two more don't start, and what changed meanwhile was
    // missed.
    assert_eq!(took().await, 15);
    assert_eq!(took().await, 0);
    assert_eq!(took().await, 5);
    // The last one has nothing to say.
    assert!(
        tokio::time::timeout(Duration::from_secs(3600), took())
            .await
            .is_err()
    );
}

#[test]
fn addresses_are_sorted_into_kinds() {
    let c = |name, ip: &str| classify(name, ip.parse().unwrap());
    assert_eq!(c("lo0", "127.0.0.1"), None);
    assert_eq!(c("lo0", "::1"), None);
    assert_eq!(c("en0", "169.254.3.4"), None);
    assert_eq!(c("en0", "fe80::1"), None);
    assert_eq!(c("en0", "192.168.1.4"), Some(PathClass::Lan));
    assert_eq!(c("en0", "2001:db8::4"), Some(PathClass::Lan));
    assert_eq!(c("en0", "100.63.0.1"), Some(PathClass::Lan));
    assert_eq!(c("en0", "100.64.0.1"), Some(PathClass::Vpn));
    assert_eq!(c("eth9", "fd7a:115c:a1e0::5"), Some(PathClass::Vpn));
    assert_eq!(c("utun4", "10.8.0.2"), Some(PathClass::Vpn));
}

#[test]
fn special_addresses_belong_to_nobody_else() {
    for ip in [
        "127.0.0.1",
        "127.9.9.9",
        "0.0.0.0",
        "0.0.0.1",
        "169.254.1.1",
        "224.0.0.251",
        "255.255.255.255",
        "::",
        "::1",
        "fe80::1",
        "ff02::fb",
        "::ffff:127.0.0.1",
        "::ffff:169.254.1.1",
    ] {
        assert!(!is_elsewhere(ip.parse().unwrap()), "{ip}");
    }
    for ip in [
        "10.0.0.1",
        "192.168.1.4",
        "100.64.0.1",
        "fd00::1",
        "2001:db8::4",
    ] {
        assert!(is_elsewhere(ip.parse().unwrap()), "{ip}");
    }
}

#[test]
fn addresses_survive_being_written_down() {
    for s in [
        "192.168.1.4:48653",
        "vpn:100.64.1.2:48653",
        "vpn:[fd7a:115c:a1e0::5]:1",
    ] {
        assert_eq!(s.parse::<PathAddr>().unwrap().to_string(), s);
    }
    assert!("nonsense".parse::<PathAddr>().is_err());
}

#[tokio::test]
async fn dialling_and_accepting() {
    let net = TcpNet::default();
    // Loopback only, so nothing outside this machine can connect.
    let mut l = net.listen("127.0.0.1:0".parse().unwrap()).await.unwrap();
    let to = (Ipv4Addr::LOCALHOST, l.port()).into();
    let (dialled, accepted) = tokio::join!(net.dial(to), l.accept());
    assert!(dialled.is_ok());
    assert_eq!(accepted.unwrap().1.ip(), IpAddr::V4(Ipv4Addr::LOCALHOST));
}
