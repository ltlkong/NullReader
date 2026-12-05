use super::*;

#[test]
fn a_string_weighs_what_it_allocated() {
    let mut s = String::with_capacity(100);
    s.push('a');
    assert_eq!(s.heap(), 100 + ALLOCATION);
    assert_eq!(Some(s).heap(), 100 + ALLOCATION);
    assert_eq!(None::<String>.heap(), 0);
    assert_eq!(String::new().heap(), 0, "nothing allocated");
}

#[test]
fn collections_weigh_their_slots_and_what_is_in_them() {
    let v = vec!["ab".to_string(); 3];
    let strings = 3 * (2 + ALLOCATION);
    assert_eq!(v.heap(), 3 * size_of::<String>() + ALLOCATION + strings);
    let empty: HashMap<String, u64> = HashMap::new();
    assert_eq!(empty.heap(), 0);
    let map: HashMap<String, u64> = (0..10).map(|i| (format!("k{i}"), i)).collect();
    let at_least = 16 * size_of::<(String, u64)>() + 10 * 2;
    assert!(map.heap() >= at_least, "{}", map.heap());
}

#[test]
fn an_entry_weighs_its_key_value_and_record() {
    let w = weight(&"site".to_string(), &Arc::new(7u64));
    let key = size_of::<String>() + 4 + ALLOCATION;
    let value = size_of::<Arc<u64>>() + 16 + 8 + ALLOCATION;
    assert_eq!(w as usize, ENTRY + key + value);
}
