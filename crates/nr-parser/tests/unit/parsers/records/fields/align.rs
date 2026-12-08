use super::*;

#[test]
fn optional_slots_get_their_own_column() {
    let got = align(&[vec![1, 2, 3], vec![1, 3], vec![1, 4, 3]], 200);
    assert_eq!(got.columns, 4);
    assert_eq!(
        got.rows,
        [
            vec![Some(0), Some(2), Some(3)],
            vec![Some(0), Some(3)],
            vec![Some(0), Some(1), Some(3)]
        ]
    );
}

#[test]
fn repeated_keys_align_in_order() {
    let got = align(&[vec![7], vec![7, 7, 9]], 200);
    assert_eq!(got.columns, 3);
    assert_eq!(got.rows[0], [Some(0)]);
    assert_eq!(got.rows[1], [Some(0), Some(1), Some(2)]);
}

#[test]
fn empty_input() {
    assert_eq!(align(&[], 200).columns, 0);
    assert_eq!(align(&[vec![], vec![]], 200).columns, 0);
}
