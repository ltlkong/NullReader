use super::*;

#[test]
fn order_matters() {
    assert_ne!(mix(mix(SEED, 1), 2), mix(mix(SEED, 2), 1));
    assert_eq!(mix(mix(SEED, 1), 2), mix(mix(SEED, 1), 2));
}
