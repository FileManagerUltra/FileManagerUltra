//! Job commands: cancel, resolve a parked conflict, answer a parked question, dismiss a
//! finished job, retry a failed one.

use fm_ops::{Choice, Decision};
use fm_vfs::FmError;

use crate::file_cmds::object;
use crate::jobs::JobId;
use crate::registry::{CommandSpec, Params};
use crate::session::Session;

fn job_id(params: &Params) -> Result<JobId, FmError> {
    object(params)?
        .and_then(|m| m.get("job"))
        .and_then(Params::as_u64)
        .ok_or_else(|| FmError::InvalidParams("job: integer is required".to_string()))
}

fn parse_choice(params: &Params) -> Result<Decision, FmError> {
    let map = object(params)?;
    let choice = match map.and_then(|m| m.get("choice")).and_then(Params::as_str) {
        Some("overwrite") => Choice::Overwrite,
        Some("keep_both") => Choice::KeepBoth,
        Some("skip") => Choice::Skip,
        Some("cancel") => Choice::Cancel,
        _ => {
            return Err(FmError::InvalidParams(
                "choice must be overwrite, keep_both, skip or cancel".to_string(),
            ));
        }
    };
    let apply_to_all = match map.and_then(|m| m.get("apply_to_all")) {
        None => false,
        Some(value) => value
            .as_bool()
            .ok_or_else(|| FmError::InvalidParams("apply_to_all must be a boolean".to_string()))?,
    };
    Ok(Decision {
        choice,
        apply_to_all,
    })
}

/// `job.cancel` — cooperative cancel of a running file job; one that waits for answers ends
/// and leaves those files alone.
pub fn cancel() -> CommandSpec {
    CommandSpec {
        id: "job.cancel",
        label: "Cancel Job",
        menu: &["Activity", "Cancel"],
        shortcut: None,
        params: "job: integer",
        enabled: |s| s.fileops.jobs().iter().any(|j| !j.state.is_finished()),
        run: |s, params| {
            let id = job_id(params)?;
            s.cancel_op(id)
        },
    }
}

/// `job.resolve_conflict` — answer the conflict a job waits on. For files set aside until the
/// end, `cancel` leaves this one and the ones after it alone.
pub fn resolve_conflict() -> CommandSpec {
    CommandSpec {
        id: "job.resolve_conflict",
        label: "Resolve Conflict",
        menu: &["Activity", "Resolve Conflict"],
        shortcut: None,
        params: "job: integer, choice: overwrite|keep_both|skip|cancel, apply_to_all?: bool",
        enabled: |s| s.fileops.pending_conflict().is_some(),
        run: |s, params| {
            let id = job_id(params)?;
            let decision = parse_choice(params)?;
            s.resolve_conflict(id, decision)
        },
    }
}

/// `job.answer` — answer the yes/no question a parked job waits on.
pub fn answer() -> CommandSpec {
    CommandSpec {
        id: "job.answer",
        label: "Answer Job Question",
        menu: &["Activity", "Answer"],
        shortcut: None,
        params: "job: integer, go: bool — true continues, false cancels the job",
        enabled: |s| s.fileops.pending_question().is_some(),
        run: |s, params| {
            let id = job_id(params)?;
            let go = object(params)?
                .and_then(|m| m.get("go"))
                .and_then(Params::as_bool)
                .ok_or_else(|| FmError::InvalidParams("go: boolean is required".to_string()))?;
            s.answer_question(id, go)
        },
    }
}

/// `job.question.later` — close the question about set-aside files without answering it; it
/// stays away until `job.question.show`.
pub fn question_later() -> CommandSpec {
    CommandSpec {
        id: "job.question.later",
        label: "Answer Later",
        menu: &["Activity", "Answer Later"],
        shortcut: None,
        params: "job: integer",
        enabled: |s| {
            let mut jobs = s.fileops.jobs().iter();
            jobs.any(|j| j.question_position().is_some())
        },
        run: |s, params| {
            let id = job_id(params)?;
            s.put_off_question(id)
        },
    }
}

/// `job.question.show` — show the question a job waits on now, over any open dialog; also one
/// that was put off.
pub fn show_question() -> CommandSpec {
    CommandSpec {
        id: "job.question.show",
        label: "Answer Waiting Question",
        menu: &["Activity", "Answer Waiting Question"],
        shortcut: None,
        params: "job?: integer (default: the first job that waits)",
        enabled: Session::question_waiting,
        run: |s, params| {
            let id = if params.is_null() {
                None
            } else {
                Some(job_id(params)?)
            };
            s.show_question(id)
        },
    }
}

/// `job.dismiss` — remove a finished job (and its report) from the panel.
pub fn dismiss() -> CommandSpec {
    CommandSpec {
        id: "job.dismiss",
        label: "Dismiss Job",
        menu: &["Activity", "Dismiss"],
        shortcut: None,
        params: "job: integer",
        enabled: |s| s.fileops.jobs().iter().any(|j| j.state.is_finished()),
        run: |s, params| {
            let id = job_id(params)?;
            if s.fileops.dismiss(id) {
                Ok(())
            } else {
                Err(FmError::NotFound(format!("finished job {id}")))
            }
        },
    }
}

/// `job.retry` — run a failed copy, move or delete again for the items that failed.
pub fn retry() -> CommandSpec {
    CommandSpec {
        id: "job.retry",
        label: "Retry Job",
        menu: &["Activity", "Retry"],
        shortcut: None,
        params: "job: integer",
        enabled: |s| s.fileops.jobs().iter().any(|j| j.can_retry()),
        run: |s, params| {
            let id = job_id(params)?;
            s.retry_op(id).map(|_| ())
        },
    }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cancel(),
        resolve_conflict(),
        answer(),
        question_later(),
        show_question(),
        dismiss(),
        retry(),
    ]
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    #[test]
    fn showing_a_question_needs_one_that_waits() {
        let mut s = Session::new().expect("session");
        assert!(!s.command_enabled("job.question.show"));
        assert!(s.dispatch("job.question.show", &Value::Null).is_err());
        assert!(s.dispatch("job.question.show", &json!({"x": 1})).is_err());
        assert!(!s.question_wanted);
    }
}
