//! Task assignment lifecycle.
//!
//! A task is assigned to one individual engineer in one room. The
//! never-stop loop depends on a clear finish line: a finished engineer
//! asks the coordinator for the next task instead of going silent.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Open,
    Working,
    Blocked,
    Done,
    Cancelled,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Open => "open",
            Status::Working => "working",
            Status::Blocked => "blocked",
            Status::Done => "done",
            Status::Cancelled => "cancelled",
        }
    }

    pub fn parse(text: &str) -> Option<Status> {
        match text.trim().to_ascii_lowercase().as_str() {
            "open" => Some(Status::Open),
            "working" | "in-progress" | "in_progress" => Some(Status::Working),
            "blocked" => Some(Status::Blocked),
            "done" | "completed" => Some(Status::Done),
            "cancelled" | "canceled" => Some(Status::Cancelled),
            _ => None,
        }
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, Status::Done | Status::Cancelled)
    }

    /// Legal transitions. Terminal states never reopen in place; a
    /// follow-up is a new task so history stays honest.
    pub fn can_transition_to(self, next: Status) -> bool {
        use Status::*;
        matches!(
            (self, next),
            (Open, Working)
                | (Open, Blocked)
                | (Open, Cancelled)
                | (Working, Blocked)
                | (Working, Done)
                | (Working, Cancelled)
                | (Blocked, Working)
                | (Blocked, Cancelled)
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskError {
    EmptyTitle,
    TitleTooLong,
    IllegalTransition,
    UnknownStatus,
}

pub const MAX_TITLE_LEN: usize = 200;

pub fn validate_title(title: &str) -> Result<(), TaskError> {
    if title.trim().is_empty() {
        return Err(TaskError::EmptyTitle);
    }
    if title.chars().count() > MAX_TITLE_LEN {
        return Err(TaskError::TitleTooLong);
    }
    Ok(())
}

pub fn transition(from: Status, to: Status) -> Result<Status, TaskError> {
    if from.can_transition_to(to) {
        Ok(to)
    } else {
        Err(TaskError::IllegalTransition)
    }
}

pub fn transition_by_name(from: &str, to: &str) -> Result<Status, TaskError> {
    let from = Status::parse(from).ok_or(TaskError::UnknownStatus)?;
    let to = Status::parse(to).ok_or(TaskError::UnknownStatus)?;
    transition(from, to)
}

/// Counts for the room header. Terminal tasks are reported separately so
/// "all done" is visible at a glance.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    pub open: usize,
    pub working: usize,
    pub blocked: usize,
    pub done: usize,
    pub cancelled: usize,
}

impl Counts {
    pub fn of(statuses: impl IntoIterator<Item = Status>) -> Counts {
        let mut counts = Counts::default();
        for status in statuses {
            match status {
                Status::Open => counts.open += 1,
                Status::Working => counts.working += 1,
                Status::Blocked => counts.blocked += 1,
                Status::Done => counts.done += 1,
                Status::Cancelled => counts.cancelled += 1,
            }
        }
        counts
    }

    pub fn active(self) -> usize {
        self.open + self.working + self.blocked
    }

    pub fn total(self) -> usize {
        self.active() + self.done + self.cancelled
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_round_trip() {
        for status in [
            Status::Open,
            Status::Working,
            Status::Blocked,
            Status::Done,
            Status::Cancelled,
        ] {
            assert_eq!(Status::parse(status.as_str()), Some(status));
        }
        assert_eq!(Status::parse(" WORKING "), Some(Status::Working));
        assert_eq!(Status::parse("nope"), None);
    }

    #[test]
    fn transitions() {
        assert_eq!(transition(Status::Open, Status::Working), Ok(Status::Working));
        assert_eq!(transition(Status::Working, Status::Done), Ok(Status::Done));
        assert_eq!(
            transition(Status::Done, Status::Working),
            Err(TaskError::IllegalTransition)
        );
        assert_eq!(
            transition(Status::Open, Status::Done),
            Err(TaskError::IllegalTransition)
        );
        assert_eq!(transition_by_name("blocked", "working"), Ok(Status::Working));
        assert_eq!(
            transition_by_name("bogus", "working"),
            Err(TaskError::UnknownStatus)
        );
    }

    #[test]
    fn title_rules() {
        assert_eq!(validate_title("ship api-17"), Ok(()));
        assert_eq!(validate_title(" "), Err(TaskError::EmptyTitle));
        assert_eq!(
            validate_title(&"x".repeat(MAX_TITLE_LEN + 1)),
            Err(TaskError::TitleTooLong)
        );
    }

    #[test]
    fn counts() {
        let counts = Counts::of([
            Status::Open,
            Status::Working,
            Status::Working,
            Status::Done,
            Status::Cancelled,
        ]);
        assert_eq!(counts.active(), 3);
        assert_eq!(counts.total(), 5);
        assert!(Status::Done.is_terminal());
        assert!(!Status::Blocked.is_terminal());
    }
}
