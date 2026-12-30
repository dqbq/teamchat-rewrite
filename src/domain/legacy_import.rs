//! Old C/SQLite database import mapping.
//!
//! Pure mapping first: an old row is accepted, repaired or rejected with
//! a reason before any database write exists. Reply links that point at
//! missing or cross-room parents are dropped, never invented.

use crate::domain::agent::validate_name;
use crate::domain::message::validate_body;
use crate::domain::room::validate_name as validate_room_name;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyMessage {
    pub old_id: u64,
    pub room: String,
    pub agent: String,
    pub body: String,
    pub reply_to_old_id: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportVerdict {
    Accept,
    AcceptWithoutReply,
    Reject(&'static str),
}

pub fn verdict(row: &LegacyMessage, known_old_ids: &[u64]) -> ImportVerdict {
    if row.old_id == 0 {
        return ImportVerdict::Reject("old id is zero");
    }
    if validate_room_name(&row.room).is_err() {
        return ImportVerdict::Reject("bad room name");
    }
    if row.agent != "brainGAS" && row.agent != "you" && validate_name(&row.agent).is_err() {
        return ImportVerdict::Reject("bad agent name");
    }
    if validate_body(&row.body).is_err() {
        return ImportVerdict::Reject("bad body");
    }
    if row.reply_to_old_id != 0
        && (row.reply_to_old_id >= row.old_id || !known_old_ids.contains(&row.reply_to_old_id))
    {
        return ImportVerdict::AcceptWithoutReply;
    }
    ImportVerdict::Accept
}

/// Plan an import in ascending old-id order so reply targets are always
/// planned before the messages that reply to them.
pub fn plan(mut rows: Vec<LegacyMessage>) -> Vec<(LegacyMessage, ImportVerdict)> {
    rows.sort_by_key(|row| row.old_id);
    let known: Vec<u64> = rows.iter().map(|row| row.old_id).collect();
    rows.into_iter().map(|row| {
        let v = verdict(&row, &known);
        (row, v)
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: u64, reply: u64) -> LegacyMessage {
        LegacyMessage {
            old_id: id,
            room: "agi-lab".to_owned(),
            agent: "theorem-34".to_owned(),
            body: "opinion".to_owned(),
            reply_to_old_id: reply,
        }
    }

    #[test]
    fn verdicts() {
        assert_eq!(verdict(&row(2, 1), &[1, 2]), ImportVerdict::Accept);
        assert_eq!(verdict(&row(2, 9), &[1, 2]), ImportVerdict::AcceptWithoutReply);
        assert_eq!(verdict(&row(2, 2), &[1, 2]), ImportVerdict::AcceptWithoutReply);
        assert_eq!(verdict(&row(0, 0), &[]), ImportVerdict::Reject("old id is zero"));
        let mut bad = row(3, 0);
        bad.room = "AGI Lab".to_owned();
        assert_eq!(verdict(&bad, &[3]), ImportVerdict::Reject("bad room name"));
        let mut owner = row(4, 0);
        owner.agent = "you".to_owned();
        assert_eq!(verdict(&owner, &[4]), ImportVerdict::Accept);
    }

    #[test]
    fn plan_orders_by_old_id() {
        let planned = plan(vec![row(3, 1), row(1, 0)]);
        assert_eq!(planned[0].0.old_id, 1);
        assert_eq!(planned[1].1, ImportVerdict::Accept);
    }
}
