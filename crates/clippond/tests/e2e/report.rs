//! What the scenarios found out, judged and written down.

use crate::lab::{self, about};

/// What one scenario found out.
pub struct Report {
    scenario: &'static str,
    pub rows: Vec<Row>,
}

pub struct Row {
    scenario: &'static str,
    what: String,
    /// None for something that is simply right or wrong.
    value: Option<(f64, &'static str)>,
    limits: Option<Limits>,
    pub verdict: Verdict,
}

#[derive(Clone, Copy)]
pub struct Limits {
    pub target: f64,
    pub fail_above: f64,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Verdict {
    Ok,
    /// Between the target and the limit.
    Slow,
    Fail,
    /// Measured and not judged.
    Info,
}

/// Over `target` is a pity, and over `fail_above` is a failure.
pub const fn limits(target: f64, fail_above: f64) -> Limits {
    Limits { target, fail_above }
}

impl Report {
    pub fn new(scenario: &'static str) -> Self {
        Self {
            scenario,
            rows: Vec::new(),
        }
    }
    /// Something that would have panicked if it had gone wrong.
    pub fn passed(&mut self, what: impl Into<String>) {
        self.push(what.into(), None, None, Verdict::Ok);
    }
    pub fn skipped(&mut self, why: &str) {
        self.push(format!("skipped: {why}"), None, None, Verdict::Info);
    }
    pub fn info(&mut self, what: impl Into<String>, value: f64, unit: &'static str) {
        self.push(what.into(), Some((value, unit)), None, Verdict::Info);
    }
    pub fn judge(&mut self, what: impl Into<String>, value: f64, unit: &'static str, l: Limits) {
        let verdict = match value {
            v if v <= l.target => Verdict::Ok,
            v if v <= l.fail_above => Verdict::Slow,
            _ => Verdict::Fail,
        };
        self.push(what.into(), Some((value, unit)), Some(l), verdict);
    }
    /// How fast the code is says little unless it was built to be fast.
    pub fn speed(&mut self, what: impl Into<String>, value: f64, unit: &'static str, l: Limits) {
        if about().debug_build {
            self.info(what, value, unit);
        } else {
            self.judge(what, value, unit, l);
        }
    }
    /// The slowest of several rounds is the one that counts.
    pub fn worst(&mut self, what: &str, rounds: &[f64], l: Limits) {
        let worst = rounds.iter().copied().fold(0.0, f64::max);
        self.judge(format!("{what}, worst of {}", rounds.len()), worst, "ms", l);
    }
    pub fn failed(&mut self, what: impl Into<String>) {
        self.push(what.into(), None, None, Verdict::Fail);
    }
    fn push(
        &mut self,
        what: String,
        value: Option<(f64, &'static str)>,
        limits: Option<Limits>,
        verdict: Verdict,
    ) {
        self.rows.push(Row {
            scenario: self.scenario,
            what,
            value,
            limits,
            verdict,
        });
    }
}

pub fn load_average() -> [f64; 3] {
    let mut l = [0.0; 3];
    // SAFETY: there is room for the three numbers asked for.
    unsafe { libc::getloadavg(l.as_mut_ptr(), 3) };
    l
}

pub fn show_load(l: [f64; 3]) -> String {
    l.map(|n| format!("{n:.1}")).join(" ")
}

fn number(v: f64) -> String {
    if v < 10.0 {
        format!("{v:.2}")
    } else {
        format!("{v:.0}")
    }
}

pub fn print_table(rows: &[Row], loads: [[f64; 3]; 2]) {
    let wide = |f: fn(&Row) -> usize| rows.iter().map(f).max().unwrap_or(0);
    let (a, b) = (wide(|r| r.scenario.len()), wide(|r| r.what.len()));
    println!();
    println!(
        "{:a$}  {:b$}  {:>12}  {:>8}  {:>8}",
        "", "", "measured", "target", "limit"
    );
    for r in rows {
        let value = r
            .value
            .map(|(v, unit)| format!("{} {unit}", number(v)))
            .unwrap_or_default();
        let (target, limit) = match r.limits {
            Some(l) => (number(l.target), number(l.fail_above)),
            None => Default::default(),
        };
        let verdict = match r.verdict {
            Verdict::Ok => "ok",
            Verdict::Slow => "SLOW",
            Verdict::Fail => "FAIL",
            Verdict::Info => "",
        };
        let line = format!(
            "{:a$}  {:b$}  {value:>12}  {target:>8}  {limit:>8}  {verdict}",
            r.scenario, r.what
        );
        println!("{}", line.trim_end());
    }
    println!();
    println!(
        "Load average {} before and {} after",
        show_load(loads[0]),
        show_load(loads[1])
    );
    if about().debug_build {
        println!("This is a debug build, so speed is not judged. Use scripts/e2e.sh for that.");
    }
}

pub fn as_json(rows: &[Row], loads: [[f64; 3]; 2]) -> String {
    use serde_json::json;
    let unix_s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let rows: Vec<_> = rows
        .iter()
        .map(|r| {
            json!({
                "scenario": r.scenario,
                "what": r.what,
                "value": r.value.map(|(v, _)| v),
                "unit": r.value.map(|(_, u)| u),
                "target": r.limits.map(|l| l.target),
                "fail_above": r.limits.map(|l| l.fail_above),
                "verdict": format!("{:?}", r.verdict).to_lowercase(),
            })
        })
        .collect();
    let all = json!({
        "finished_unix_s": unix_s.map_or(0, |d| d.as_secs()),
        "program": lab::binary(),
        "daemon": lab::daemon_name(),
        "version": about().version,
        "release_build": !about().debug_build,
        "load_before": loads[0],
        "load_after": loads[1],
        "results": rows,
    });
    format!("{all:#}\n")
}
