//! Makes the keys for updates and signs a release. `scripts/release.sh` runs it on
//! the computer that has the key.

use clippond_update::{Build, Release, SYSTEMS, Signed, Source, Version};
use data_encoding::BASE64;
use ring::{
    digest,
    rand::SystemRandom,
    signature::{Ed25519KeyPair, KeyPair},
};
use std::{
    fs, io::Write, os::unix::fs::OpenOptionsExt, path::Path, process::ExitCode, str::FromStr,
};

const HELP: &str = "\
clippond-sign new-key <file>
    Makes a key. Prints the public half. The file is as good as a signature.
clippond-sign public <key>
    Prints the public half of a key.
clippond-sign release <key> <address> <version> <notes> <system>=<file>[=<oldest>] ...
    Prints update.json. The files are fetched from below the address, and <oldest>
    is the oldest version of the system that a file runs on.
clippond-sign check <update.json> <address> <public key> <version> <folder>
    Checks it as the app would, and that the folder has the very files it names.
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args[..] {
        ["new-key", file] => new_key(Path::new(file)),
        ["public", key] => read_key(key).map(|k| public(&k)),
        ["release", key, home, version, notes, ref files @ ..] => {
            release(key, home, version, notes, files)
        }
        ["check", file, home, key, version, folder] => check(file, home, key, version, folder),
        _ => Err(HELP.into()),
    };
    match done {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

fn new_key(file: &Path) -> Result<String, String> {
    let made = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).map_err(|e| e.to_string())?;
    let mut options = fs::OpenOptions::new();
    // Never over an old one.
    let mut f = options
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(file)
        .map_err(|e| e.to_string())?;
    let written = f.write_all(BASE64.encode(made.as_ref()).as_bytes());
    written
        .and_then(|()| f.sync_all())
        .map_err(|e| e.to_string())?;
    read_key(&file.to_string_lossy()).map(|k| public(&k))
}

fn read_key(file: &str) -> Result<Ed25519KeyPair, String> {
    let text = fs::read(file).map_err(|e| format!("The key can't be read: {e}."))?;
    let bytes = BASE64.decode(text.trim_ascii());
    let key = bytes.ok().and_then(|b| Ed25519KeyPair::from_pkcs8(&b).ok());
    key.ok_or_else(|| "That file holds no key.".into())
}

fn public(key: &Ed25519KeyPair) -> String {
    BASE64.encode(key.public_key().as_ref())
}

fn release(
    key: &str,
    home: &str,
    version: &str,
    notes: &str,
    files: &[&str],
) -> Result<String, String> {
    let key = read_key(key)?;
    let version = Version::from_str(version)?;
    let mut release = Release::new(version, notes.into());
    for file in files {
        let mut parts = file.split('=');
        let (Some(system), Some(path)) = (parts.next(), parts.next()) else {
            return Err(HELP.into());
        };
        let build = Build {
            url: format!("{home}download/v{version}/{}", name(path)?),
            size: fs::metadata(path)
                .map_err(|e| format!("{path}: {e}"))?
                .len(),
            sha256: sha256(Path::new(path))?,
            needs: parts.next().map(Version::from_str).transpose()?,
        };
        release.builds.insert(system.into(), build);
    }
    complete(&release)?;
    let source = Source::new(home, &[&public(&key)]).ok_or("The key is unusable.")?;
    release
        .check(&source)
        .map_err(|e| format!("No app would take this: {e:?}."))?;
    let text = serde_json::to_string(&release).map_err(|e| e.to_string())?;
    let signatures = vec![BASE64.encode(key.sign(text.as_bytes()).as_ref())];
    let signed = Signed {
        release: text,
        signatures,
    };
    serde_json::to_string_pretty(&signed).map_err(|e| e.to_string())
}

/// If one is missing, its users would hear that they have the newest version.
fn complete(release: &Release) -> Result<(), String> {
    match SYSTEMS.iter().find(|s| !release.builds.contains_key(**s)) {
        Some(missing) => Err(format!("There is no file for {missing}.")),
        None => Ok(()),
    }
}

fn check(file: &str, home: &str, key: &str, version: &str, folder: &str) -> Result<String, String> {
    let source = Source::new(home, &[key]).ok_or("That is no public key.")?;
    let bytes = fs::read(file).map_err(|e| e.to_string())?;
    let release = Release::verify(&bytes, &source).map_err(|e| format!("Refused: {e:?}."))?;
    if release.version != Version::from_str(version)? {
        return Err(format!("It is for {}.", release.version));
    }
    complete(&release)?;
    for build in release.builds.values() {
        let path = Path::new(folder).join(name(&build.url)?);
        let size = fs::metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if size.len() != build.size || sha256(&path)? != build.sha256 {
            return Err(format!(
                "{} is not the file that was signed.",
                path.display()
            ));
        }
    }
    Ok(format!(
        "update.json is good, and so are its {} files.",
        release.builds.len()
    ))
}

fn name(path: &str) -> Result<&str, String> {
    let name = path.rsplit('/').next().filter(|n| !n.is_empty());
    name.ok_or_else(|| format!("{path} is no file."))
}

fn sha256(file: &Path) -> Result<String, String> {
    let bytes = fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let hash = digest::digest(&digest::SHA256, &bytes);
    Ok(data_encoding::HEXLOWER.encode(hash.as_ref()))
}
