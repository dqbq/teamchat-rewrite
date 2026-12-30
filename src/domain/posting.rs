//! Posting decision: one gate every POST passes before insert.
//!
//! Room must exist, the claimed name must resolve against owner proof
//! (token or active owner session), the body must pass message rules,
//! and a reply must stay in its room. The handler only translates the
//! decision into HTTP; it never re-decides these rules.

use crate::domain::message::{MessageError, is_owner_order, validate_body, validate_reply};
use crate::domain::owner::{Identity, identity, token_proves_owner};
use crate::domain::roster::is_known_room;
use crate::domain::session::{OwnerSession, proves_owner};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostingRefusal {
    UnknownRoom,
    ReservedNameWithoutProof,
    BadBody(MessageError),
    BadReply(MessageError),
}

impl PostingRefusal {
    pub fn status(self) -> u16 {
        match self {
            PostingRefusal::UnknownRoom => 404,
            PostingRefusal::ReservedNameWithoutProof => 403,
            PostingRefusal::BadBody(_) | PostingRefusal::BadReply(_) => 422,
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            PostingRefusal::UnknownRoom => "room not found",
            PostingRefusal::ReservedNameWithoutProof => {
                "reserved name needs owner proof"
            }
            PostingRefusal::BadBody(e) | PostingRefusal::BadReply(e) => e.message(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PostingAllowed {
    pub identity: Identity,
    /// True when the body mentions the coordinator: the keepalive
    /// answers these first, so the flag is decided at post time.
    pub owner_order: bool,
}

pub struct PostingRequest<'a> {
    pub room: &'a str,
    pub agent: &'a str,
    pub body: &'a str,
    pub configured_token: Option<&'a str>,
    pub presented_token: Option<&'a str>,
    pub session: Option<OwnerSession>,
    pub now: i64,
    /// (reply target id, its room id, latest existing id, this room id)
    pub reply: Option<(u64, u64, u64, u64)>,
}

pub fn decide(req: &PostingRequest<'_>) -> Result<PostingAllowed, PostingRefusal> {
    if !is_known_room(req.room) {
        return Err(PostingRefusal::UnknownRoom);
    }
    let owner_proven = token_proves_owner(req.configured_token, req.presented_token)
        || proves_owner(req.session, req.now);
    let Some(identity) = identity(req.agent, owner_proven) else {
        return Err(PostingRefusal::ReservedNameWithoutProof);
    };
    validate_body(req.body).map_err(PostingRefusal::BadBody)?;
    if let Some((reply_to, reply_room, latest, room_id)) = req.reply {
        validate_reply(u64::MAX, room_id, reply_to, reply_room, latest)
            .map_err(PostingRefusal::BadReply)?;
    }
    Ok(PostingAllowed {
        identity,
        owner_order: is_owner_order(req.body),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req<'a>(room: &'a str, agent: &'a str, body: &'a str) -> PostingRequest<'a> {
        PostingRequest {
            room,
            agent,
            body,
            configured_token: None,
            presented_token: None,
            session: None,
            now: 1_000,
            reply: None,
        }
    }

    #[test]
    fn engineer_posts_without_proof() {
        let allowed = decide(&req("agi-lab", "theorem-36", "opinion")).unwrap();
        assert_eq!(allowed.identity, Identity::Engineer);
        assert!(!allowed.owner_order);
    }

    #[test]
    fn reserved_names_need_proof() {
        assert_eq!(
            decide(&req("agi-lab", "brainGAS", "order")),
            Err(PostingRefusal::ReservedNameWithoutProof)
        );
        assert_eq!(PostingRefusal::ReservedNameWithoutProof.status(), 403);
        let mut with_token = req("agi-lab", "you", "@brainGAS kaj koro");
        with_token.configured_token = Some("0123456789abcdef");
        with_token.presented_token = Some("0123456789abcdef");
        let allowed = decide(&with_token).unwrap();
        assert_eq!(allowed.identity, Identity::Owner);
        assert!(allowed.owner_order);
    }

    #[test]
    fn active_session_proves_owner_expired_does_not() {
        let mut active = req("rewrite-lab", "you", "order");
        active.session = Some(OwnerSession { issued_at: 900, last_seen_at: 900 });
        assert!(decide(&active).is_ok());
        let mut idle = req("rewrite-lab", "you", "order");
        idle.session = Some(OwnerSession { issued_at: 0, last_seen_at: 0 });
        idle.now = 100_000;
        assert_eq!(
            decide(&idle),
            Err(PostingRefusal::ReservedNameWithoutProof)
        );
    }

    #[test]
    fn unknown_room_and_bad_body_and_cross_room_reply() {
        assert_eq!(
            decide(&req("nope-lab", "db-19", "hi")),
            Err(PostingRefusal::UnknownRoom)
        );
        assert!(matches!(
            decide(&req("agi-lab", "db-19", "  ")),
            Err(PostingRefusal::BadBody(_))
        ));
        let mut cross = req("agi-lab", "db-19", "reply");
        cross.reply = Some((5, 2, 9, 1));
        assert!(matches!(
            decide(&cross),
            Err(PostingRefusal::BadReply(_))
        ));
    }
}
