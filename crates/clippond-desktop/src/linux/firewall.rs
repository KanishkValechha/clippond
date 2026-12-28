//! Whether ufw keeps other devices out. Omarchy switches it on. Only root may ask ufw
//! itself, but it keeps what it was told in files. Others may read those on Arch, and
//! only some of them elsewhere.

use crate::options::PORT;
use std::{fs, path::Path};

pub(super) const FOLDER: &str = "/etc/ufw";

/// Whether it lets others in to the usual port, or `None` if that can't be read. The
/// profile that the package gives to ufw is about no other port.
pub(super) fn lets_us_in(folder: &Path) -> Option<bool> {
    let settings = fs::read_to_string(folder.join("ufw.conf")).unwrap_or_default();
    if !settings.lines().any(|line| line.trim() == "ENABLED=yes") {
        return Some(true);
    }
    let rules = fs::read_to_string(folder.join("user.rules")).ok()?;
    Some(rules.lines().any(lets_in))
}

/// ufw notes each rule in one line, such as
/// `### tuple ### allow tcp 48653 0.0.0.0/0 any 0.0.0.0/0 clippond - in`. After the
/// ports to and from come the addresses, and then the names of the profiles, if any.
fn lets_in(line: &str) -> bool {
    let words: Vec<_> = line.split(' ').collect();
    let [
        "###",
        "tuple",
        "###",
        action,
        protocol,
        ports,
        _,
        _,
        from,
        rest @ ..,
    ] = &words[..]
    else {
        return false;
    };
    let fits = |ports: &str| {
        let (first, last) = ports.split_once(':').unwrap_or((ports, ports));
        let ends = first.parse::<u16>().ok().zip(last.parse::<u16>().ok());
        ends.is_some_and(|(first, last)| (first..=last).contains(&PORT))
    };
    // A network that may do anything here is most likely the one at home.
    let all = *ports == "any" && from.contains('/') && rest.contains(&"in");
    (action.starts_with("allow") || action.starts_with("limit"))
        && ["tcp", "any"].contains(protocol)
        && rest.iter().any(|word| word.starts_with("in"))
        && (all || ports.split(',').any(fits))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_what_ufw_was_told() {
        let folder = tempfile::tempdir().unwrap();
        let state = || lets_us_in(folder.path());
        let write = |file: &str, text: &str| fs::write(folder.path().join(file), text).unwrap();
        assert_eq!(state(), Some(true), "there is no ufw");
        write("ufw.conf", "# ENABLED=yes\nENABLED=no\n");
        assert_eq!(state(), Some(true));
        write("ufw.conf", "# Comment\nENABLED=yes\nLOGLEVEL=low\n");
        assert_eq!(state(), None);
        write("user.rules", "*filter\nCOMMIT\n");
        assert_eq!(state(), Some(false));
        let any = "0.0.0.0/0";
        for (rule, open) in [
            // What "ufw allow clippond" and "ufw allow 48653/tcp" leave behind.
            (
                format!("allow tcp 48653 {any} any {any} clippond - in"),
                true,
            ),
            (format!("allow tcp 48653 {any} any {any} in"), true),
            (
                format!("limit any 48653 {any} any {any} in comment=61"),
                true,
            ),
            (format!("allow tcp 22,48000:49000 {any} any {any} in"), true),
            (format!("allow any any {any} any 192.168.1.0/24 in"), true),
            // Other ports, one device, another way in, and the opposite.
            (format!("allow tcp 22 {any} any {any} in"), false),
            (format!("allow udp 48653 {any} any {any} in"), false),
            (format!("allow any any {any} any 192.168.1.5 in"), false),
            (
                format!("allow any any {any} any {any} in_tailscale0"),
                false,
            ),
            (format!("allow tcp 48653 {any} any {any} out"), false),
            (format!("deny tcp 48653 {any} any {any} in"), false),
        ] {
            write(
                "user.rules",
                &format!("*filter\n\n### tuple ### {rule}\n-A x\n"),
            );
            assert_eq!(state(), Some(open), "{rule}");
        }
    }
}
