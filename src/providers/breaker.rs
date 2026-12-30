//! Protection against using up quota by accident ("circuit breaker").
//!
//! The usage commands of agy, grok and muse are free. A wrong version could take
//! them as a prompt for the model, though, and then every refresh would cost
//! quota. So every call starts with `Breaker::start` and ends with a report:
//!
//! - `answered`: valid quota data. From now on this program file is trusted.
//! - `failed`: an ordinary error (offline, not signed in). Changes nothing.
//! - `unclear`: e.g. no answer in time. A trusted program gets a few more tries,
//!   otherwise polling pauses for a while and then continues by itself.
//! - `spent`: the model was called. Stop until the program is updated or
//!   ManaTray is restarted.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Result, bail};
use serde_json::Value;

/// A program file together with its modification time: after an update of the
/// tool this no longer matches, and everything starts from the beginning.
#[derive(Debug, Clone, PartialEq)]
pub struct Installed {
    pub path: PathBuf,
    /// `None` = could not be read; such a file is never trusted.
    pub modified: Option<SystemTime>,
}

impl Installed {
    pub fn at(path: &Path) -> Self {
        Installed {
            path: path.to_path_buf(),
            modified: std::fs::metadata(path).and_then(|m| m.modified()).ok(),
        }
    }
}

/// Unclear answers in a row that a trusted program may give before a pause.
const TRIES: u32 = 3;
/// First pause; doubles with every further unclear answer, up to the maximum.
const PAUSE: Duration = Duration::from_secs(30 * 60);
const MAX_PAUSE: Duration = Duration::from_secs(4 * 60 * 60);

#[derive(Default)]
struct State {
    /// The program everything below refers to.
    program: Option<Installed>,
    trusted: bool,
    /// Unclear answers in a row.
    unclear: u32,
    paused_until: Option<Instant>,
    /// Program files that used up quota. Kept even if another installation is
    /// used in between.
    stopped: Vec<Installed>,
    /// Counts sign-ins. A call that was started before a sign-in says nothing
    /// about the time after it.
    sign_ins: u32,
}

#[derive(Default)]
pub struct Breaker {
    state: Mutex<State>,
}

impl Breaker {
    /// The state for this program. If the file has changed, it starts afresh.
    fn state_for(&self, program: &Installed) -> MutexGuard<'_, State> {
        let mut state = self.state.lock().unwrap();
        if state.program.as_ref() != Some(program) {
            state.program = Some(program.clone());
            state.trusted = false;
            state.unclear = 0;
            state.paused_until = None;
        }
        state
    }

    /// Call before running the program: an error means "do not run it now".
    /// If the returned guard is dropped without a report (the fetch was cancelled
    /// by the overall timeout), that counts as `unclear`.
    pub fn start<'a>(&'a self, name: &'static str, program: &'a Installed) -> Result<Run<'a>> {
        self.start_at(name, program, Instant::now())
    }

    /// The time is a parameter so that tests do not have to wait.
    fn start_at<'a>(
        &'a self,
        name: &'static str,
        program: &'a Installed,
        now: Instant,
    ) -> Result<Run<'a>> {
        let state = self.state_for(program);
        if state.stopped.contains(program) {
            bail!(tr!(
                "Abfragen gestoppt: {name} hat die Abfrage als Prompt behandelt. \
                 {name} aktualisieren oder ManaTray neu starten",
                "Polling stopped: {name} treated the query as a prompt. \
                 Update {name} or restart ManaTray"
            ));
        }
        if let Some(left) = state
            .paused_until
            .and_then(|until| until.checked_duration_since(now))
        {
            let minutes = left.as_secs().div_ceil(60);
            bail!(tr!(
                "{name} hat mehrmals nicht klar geantwortet – Pause, nächster Versuch frühestens in {minutes} Min",
                "{name} gave no clear answer several times – pausing, next try in {minutes} min at the earliest"
            ));
        }
        Ok(Run {
            breaker: self,
            program,
            sign_ins: state.sign_ins,
            reported: false,
        })
    }

    /// After a successful sign-in: try again right away – but not if the program
    /// has used up quota, because signing in does not change that.
    pub fn signed_in(&self) {
        let mut state = self.state.lock().unwrap();
        state.sign_ins += 1;
        state.unclear = 0;
        state.paused_until = None;
    }
}

/// A running call. Each report takes `self` by value, so there can be only one.
pub struct Run<'a> {
    breaker: &'a Breaker,
    program: &'a Installed,
    sign_ins: u32,
    reported: bool,
}

impl Run<'_> {
    /// Valid quota data without using the model.
    pub fn answered(mut self) {
        self.reported = true;
        let mut state = self.breaker.state_for(self.program);
        state.trusted = self.program.modified.is_some();
        state.unclear = 0;
        state.paused_until = None;
    }

    /// An ordinary error, nothing was consumed.
    pub fn failed(mut self) {
        self.reported = true;
    }

    /// We cannot tell what the program did (timeout, odd output).
    pub fn unclear(self) {
        // Dropping an unreported call does exactly that.
    }

    /// The model was called.
    pub fn spent(mut self) {
        self.reported = true;
        let mut state = self.breaker.state_for(self.program);
        state.stopped.push(self.program.clone());
    }

    fn unclear_at(&mut self, now: Instant) {
        self.reported = true;
        let mut state = self.breaker.state_for(self.program);
        if state.sign_ins != self.sign_ins {
            return;
        }
        state.unclear += 1;
        let allowed = if state.trusted { TRIES } else { 1 };
        if state.unclear >= allowed {
            // 0 -> 30 min, 1 -> 1 h, 2 -> 2 h, then 4 h.
            let doublings = (state.unclear - allowed).min(10);
            let pause = (PAUSE * 2u32.pow(doublings)).min(MAX_PAUSE);
            state.paused_until = Some(now + pause);
        }
    }
}

impl Drop for Run<'_> {
    fn drop(&mut self) {
        if !self.reported {
            self.unclear_at(Instant::now());
        }
    }
}

// ---------------------------------------------------------------------------
// Signs of quota use in the JSON output of a tool
// ---------------------------------------------------------------------------

/// What the counters in the output say about quota use.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cost {
    /// Turns or tokens were used: a model was called.
    Spent,
    /// Everything is reported and 0.
    Free,
    /// Counters are missing or not numbers. Missing is not the same as 0.
    Unknown,
}

/// Checks `num_turns` and everything in `usage`, regardless of the names and also
/// in nested objects, so new counters ("reasoning_tokens") count too.
pub fn cost(value: &Value) -> Cost {
    fn collect(value: &Value, into: &mut Vec<Option<f64>>) {
        match value {
            Value::Object(fields) => fields.values().for_each(|v| collect(v, into)),
            other => into.push(other.as_f64()),
        }
    }
    let turns = value.get("num_turns").and_then(Value::as_f64);
    let mut counters = Vec::new();
    if let Some(usage) = value.get("usage").filter(|usage| usage.is_object()) {
        collect(usage, &mut counters);
    }
    // `flatten` skips the `None`s (fields that are not numbers).
    if turns
        .into_iter()
        .chain(counters.iter().copied().flatten())
        .any(|n| n > 0.0)
    {
        Cost::Spent
    } else if turns == Some(0.0) && !counters.is_empty() && counters.iter().all(|n| *n == Some(0.0))
    {
        Cost::Free
    } else {
        Cost::Unknown
    }
}

/// Does the output contain a text answer, as a model would give?
pub fn has_text_answer(value: &Value) -> bool {
    value
        .get("response")
        .and_then(Value::as_str)
        .is_some_and(|text| !text.trim().is_empty())
}

/// The first JSON object in the output. Lines before it (warnings, possibly with
/// braces of their own) and after it are ignored.
pub fn find_json(stdout: &str) -> Option<Value> {
    stdout.match_indices('{').find_map(|(start, _)| {
        serde_json::Deserializer::from_str(&stdout[start..])
            .into_iter::<Value>()
            .next()?
            .ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(version: u64) -> Installed {
        Installed {
            path: PathBuf::from(crate::platform::exe_name("tool")),
            modified: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(version)),
        }
    }

    const MINUTE: Duration = Duration::from_secs(60);

    /// Is a call allowed at this time? (Without counting it as a call.)
    fn open(breaker: &Breaker, program: &Installed, now: Instant) -> bool {
        breaker
            .start_at("tool", program, now)
            .map(Run::failed)
            .is_ok()
    }

    /// Reports an unclear answer, regardless of a current pause.
    fn unclear(breaker: &Breaker, program: &Installed, now: Instant) {
        let sign_ins = breaker.state.lock().unwrap().sign_ins;
        let mut run = Run {
            breaker,
            program,
            sign_ins,
            reported: false,
        };
        run.unclear_at(now);
    }

    fn answered(breaker: &Breaker, program: &Installed) {
        breaker.start("tool", program).unwrap().answered();
    }

    #[test]
    fn unknown_program_pauses_and_recovers_by_itself() {
        let (b, p, now) = (Breaker::default(), program(1), Instant::now());
        assert!(open(&b, &p, now));
        unclear(&b, &p, now);
        assert!(!open(&b, &p, now + 29 * MINUTE));
        assert!(open(&b, &p, now + 31 * MINUTE));
        // Again unclear: twice as long, at most 4 hours.
        unclear(&b, &p, now);
        assert!(!open(&b, &p, now + 59 * MINUTE));
        assert!(open(&b, &p, now + 61 * MINUTE));
        for _ in 0..50 {
            unclear(&b, &p, now);
        }
        assert!(!open(&b, &p, now + 239 * MINUTE));
        assert!(open(&b, &p, now + 241 * MINUTE));
    }

    #[test]
    fn trusted_program_gets_more_tries() {
        let (b, p, now) = (Breaker::default(), program(1), Instant::now());
        for _ in 0..2 {
            // A good answer in between starts the count again.
            answered(&b, &p);
            unclear(&b, &p, now);
            unclear(&b, &p, now);
            assert!(open(&b, &p, now));
        }
        unclear(&b, &p, now);
        assert!(!open(&b, &p, now));
        // Signing in ends the pause.
        b.signed_in();
        assert!(open(&b, &p, now));
    }

    #[test]
    fn ordinary_errors_never_stop_anything() {
        let (b, p) = (Breaker::default(), program(1));
        for _ in 0..100 {
            b.start("tool", &p).unwrap().failed();
        }
    }

    #[test]
    fn used_quota_stops_until_the_program_changes() {
        let (b, p) = (Breaker::default(), program(1));
        b.start("tool", &p).unwrap().spent();
        b.signed_in();
        assert!(b.start("tool", &p).is_err());
        // Another version may run; the old one stays blocked afterward.
        answered(&b, &program(2));
        assert!(b.start("tool", &p).is_err());
    }

    #[test]
    fn file_without_time_is_never_trusted() {
        let (b, now) = (Breaker::default(), Instant::now());
        let p = Installed {
            path: PathBuf::from(crate::platform::exe_name("tool")),
            modified: None,
        };
        answered(&b, &p);
        unclear(&b, &p, now);
        assert!(!open(&b, &p, now));
    }

    #[test]
    fn cancelled_run_counts_as_unclear_unless_signed_in_meanwhile() {
        let (b, p) = (Breaker::default(), program(1));
        let old = b.start("tool", &p).unwrap();
        b.signed_in();
        drop(old);
        assert!(open(&b, &p, Instant::now()));

        drop(b.start("tool", &p).unwrap());
        assert!(!open(&b, &p, Instant::now()));
    }

    #[test]
    fn json_and_counters() {
        let parsed = find_json("Warnung {config}\n{\"num_turns\":1}\nfertig").unwrap();
        assert_eq!(cost(&parsed), Cost::Spent);
        assert_eq!(find_json("{ kaputt"), None);

        let check = |json: &str| cost(&serde_json::from_str(json).unwrap());
        assert_eq!(
            check(r#"{"num_turns":0,"usage":{"a":0,"b":{"c":0}}}"#),
            Cost::Free
        );
        assert_eq!(
            check(r#"{"num_turns":0,"usage":{"a":0,"b":{"c":3}}}"#),
            Cost::Spent
        );
        assert_eq!(check(r#"{"usage":{"a":0}}"#), Cost::Unknown);
        assert_eq!(check(r#"{"usage":"viel"}"#), Cost::Unknown);
    }
}
