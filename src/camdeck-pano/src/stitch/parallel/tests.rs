use super::*;

#[test]
fn results_come_back_in_input_order() {
    let items: Vec<u32> = (0..50).collect();
    let out = map(&items, |i, v| (i as u32, v * 2));
    assert_eq!(out.len(), 50);
    for (k, (i, doubled)) in out.iter().enumerate() {
        assert_eq!((*i as usize, *doubled), (k, k as u32 * 2));
    }
    assert!(map::<u32, u32>(&[], |_, v| *v).is_empty());
}
