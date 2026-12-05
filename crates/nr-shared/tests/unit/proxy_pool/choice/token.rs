use super::*;

#[test]
fn tokens_are_fresh_per_step_and_stable_per_replay() {
    // Same timestamp head (same millisecond), different random tails.
    let a = Uuid::from_u128(0x0193_0000_0000_7000_8000_0000_0000_0001);
    let b = Uuid::from_u128(0x0193_0000_0000_7000_8000_0000_0000_0002);
    assert_ne!(token(a, 0), token(a, 1));
    assert_ne!(token(a, 0), token(b, 0));
    assert_eq!(token(a, 3), token(a, 3));
    assert!(token(a, 300).chars().all(|c| c.is_ascii_alphanumeric()));
}
