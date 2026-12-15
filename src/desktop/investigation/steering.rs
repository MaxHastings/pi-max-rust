//! One checkpoint per completed action. The worker waits without holding
//! the desktop session lock. A pause never extends a grant or its deadline.
use super::{displayable, ID};
use serde_json::{json, Value};
use std::sync::{atomic::Ordering, mpsc, Arc, Mutex};
use std::time::Instant;

const EXPIRED: &str = "This task is no longer waiting for input.";
const NOTES: usize = 3000;

#[derive(Clone)]
pub(in crate::desktop) struct Steering {
    scope: String,
    state: Arc<Mutex<State>>,
    updates: Arc<Mutex<Updates>>,
}

#[derive(Default)]
struct Updates {
    // Remaining starts exclude the request currently in flight.
    budget: Option<(Instant, usize)>,
    testing: Option<(Instant, &'static str)>,
    drafts: Option<String>,
    searches: Vec<String>,
    activity: String,
}

enum State {
    Running,
    Requested,
    Waiting {
        id: String,
        details: Value,
        question: bool,
        deadline: Instant,
        remaining: usize,
        answer: mpsc::Sender<Decision>,
    },
    Stopped,
}

#[derive(Debug, PartialEq)]
pub(super) enum Decision {
    Proceed(String),
    Review,
    Expired,
}

impl Steering {
    pub(super) fn request(&self, deadline: Instant, remaining: usize) {
        if let Ok(mut updates) = self.updates.lock() {
            updates.budget = Some((deadline, remaining));
        }
    }

    pub(in crate::desktop) fn new(scope: &str) -> Self {
        Self {
            scope: scope.to_owned(),
            state: Arc::new(Mutex::new(State::Running)),
            updates: Default::default(),
        }
    }

    pub(in crate::desktop) fn stop(&self) {
        if let Ok(mut state) = self.state.lock() {
            *state = State::Stopped; // Drop the sender to release a waiting worker.
        }
    }

    // Checks can block the next provider request for a long time.
    // Keep validated events in order across both kinds of work.
    pub(in crate::desktop) fn activity(&self, text: &str) {
        if let Ok(mut updates) = self.updates.lock() {
            updates.activity.push_str(text);
        }
    }

    pub(in crate::desktop) fn take_activity(&self) -> String {
        self.updates
            .lock()
            .map(|mut updates| std::mem::take(&mut updates.activity))
            .unwrap_or_default()
    }

    pub(super) fn testing(&self, started: Option<(Instant, &'static str)>) -> bool {
        let Ok(state) = self.state.lock() else {
            return false;
        };
        let Ok(mut updates) = self.updates.lock() else {
            return false;
        };
        updates.testing = started;
        !matches!(*state, State::Stopped)
    }

    // Replace the whole display snapshot so that an undo can remove
    // a file even if several edits arrive between desktop polls.
    pub(super) fn drafts(&self, rows: Vec<Value>) {
        let encoded = Value::Array(rows).to_string();
        if let Ok(mut updates) = self.updates.lock() {
            updates.drafts = Some(encoded);
        }
    }

    // Search literals may quote source. Stream them separately from the
    // activity text used for saves, plans and follow-up conversations.
    pub(super) fn searches(&self, actions: &[Vec<Value>]) {
        if let Ok(mut updates) = self.updates.lock() {
            for action in actions {
                if let Some(super::Query::Find(term, _) | super::Query::Paths(term, _)) =
                    super::query(action)
                {
                    updates.searches.push(if displayable(term) {
                        term.into()
                    } else {
                        String::new()
                    });
                }
            }
        }
    }

    pub(in crate::desktop) fn progress(&self, output: &mut Value) {
        let Ok(state) = self.state.lock() else { return };
        if matches!(*state, State::Stopped) {
            return;
        }
        output["taskScope"] = json!(self.scope);
        if let Ok(mut updates) = self.updates.lock() {
            if let Some((deadline, remaining)) = updates.budget {
                let left = deadline.saturating_duration_since(Instant::now());
                output["turnsLeft"] = json!(remaining.to_string());
                output["secondsLeft"] =
                    json!((left.as_secs() + u64::from(left.subsec_nanos() > 0)).to_string());
            }
            if let Some((start, tool)) = updates.testing {
                output["checking"] = json!("yes");
                output["phase"] = json!(format!(
                    "Checking draft copy · {tool} · {}s",
                    start.elapsed().as_secs()
                ));
            }
            if let Some(drafts) = updates.drafts.take() {
                output["liveDrafts"] = Value::String(drafts);
            }
            if !updates.searches.is_empty() {
                output["liveSearches"] =
                    json!(json!(std::mem::take(&mut updates.searches)).to_string());
            }
        }
        match &*state {
            State::Requested => output["pausing"] = json!("yes"),
            State::Waiting {
                id,
                details,
                question,
                deadline,
                ..
            } => {
                output["checkpoint"] = json!(id);
                output["decision"] = details.clone();
                output["secondsLeft"] = json!(deadline
                    .saturating_duration_since(Instant::now())
                    .as_secs()
                    .to_string());
                if *question {
                    output["questionPending"] = json!("yes");
                }
            }
            _ => {}
        }
    }

    pub(in crate::desktop) fn command(&self, input: &Value) -> Result<Value, String> {
        if input["scope"] != self.scope {
            return Err(EXPIRED.into());
        }
        let mut state = self.state.lock().map_err(|_| EXPIRED)?;
        if input["op"] == "pause_task" && matches!(*state, State::Running) {
            *state = State::Requested;
            return Ok(json!({}));
        }
        let State::Waiting {
            id,
            answer,
            remaining,
            deadline,
            question,
            ..
        } = &*state
        else {
            return Err(EXPIRED.into());
        };
        if Instant::now() >= *deadline || input["checkpoint"].as_str() != Some(id) {
            return Err(EXPIRED.into());
        }
        let mut response = json!({});
        let decision = match input["op"].as_str() {
            Some("review_task") => Decision::Review,
            Some("resume_task") => {
                let note = input["guidance"].as_str().ok_or(EXPIRED)?.trim();
                if *question && note.is_empty() {
                    return Err("Give guidance or end the task.".into());
                }
                let label = "\nEngineer guidance · ";
                let space = remaining.saturating_sub(label.len() + 1).min(1200);
                if !displayable(note) || note.len() > space {
                    return Err(format!(
                        "Shorten the guidance to {} bytes of plain text.",
                        space
                    ));
                }
                if note.is_empty() {
                    Decision::Proceed(String::new())
                } else {
                    let entry = format!("{label}{note}\n");
                    response["acceptedGuidance"] = json!(entry);
                    Decision::Proceed(entry)
                }
            }
            _ => return Err(EXPIRED.into()),
        };
        answer.send(decision).map_err(|_| EXPIRED)?;
        *state = State::Running;
        Ok(response)
    }

    pub(super) fn between(
        &self,
        question: bool,
        used: usize,
        deadline: Instant,
        details: impl FnOnce() -> Value,
    ) -> Result<Decision, String> {
        let receiver = {
            let mut state = self.state.lock().map_err(|_| EXPIRED)?;
            match *state {
                State::Running if !question => return Ok(Decision::Proceed(String::new())),
                State::Running | State::Requested => {}
                _ => return Err(EXPIRED.into()),
            }
            let (answer, receiver) = mpsc::channel();
            *state = State::Waiting {
                id: ID.fetch_add(1, Ordering::Relaxed).to_string(),
                details: details(),
                question,
                deadline,
                remaining: NOTES.saturating_sub(used),
                answer,
            };
            receiver
        };
        match receiver.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(choice) => Ok(choice),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.stop();
                Ok(Decision::Expired)
            }
            Err(_) => Err("Stopped.".into()),
        }
    }
}
