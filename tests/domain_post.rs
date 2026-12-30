use app::domain::post::{PostError, is_owner_order, validate};

#[test]
fn reserved_names_blocked_without_owner_proof() {
    for name in ["brainGAS", "owner", "you", " You "] {
        assert_eq!(validate(name, "hi", false), Err(PostError::ReservedName));
    }
}

#[test]
fn owner_order_detection() {
    assert!(is_owner_order("@brainGAS kaj koro"));
    assert!(!is_owner_order("normal message"));
}
