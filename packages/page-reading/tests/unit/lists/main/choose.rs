use super::*;

fn cand(weight: f64, ranges: Vec<(usize, usize)>, table: bool) -> Candidate<usize> {
    let source = if table {
        Source::Table(ranges[0].0)
    } else {
        Source::Items(ItemList {
            container: 0,
            items: Vec::new(),
            parents: Vec::new(),
        })
    };
    Candidate {
        source,
        weight,
        count: 3,
        ranges,
    }
}

#[test]
fn weights_by_count_and_median() {
    assert_eq!(weight(vec![10, 100, 20]), 60.0);
    assert_eq!(weight(vec![0, 0, 0]), 3.0);
}

#[test]
fn keeps_heavy_lists_and_tables_without_overlap() {
    let chosen = choose(vec![
        cand(100.0, vec![(10, 20), (20, 30)], false),
        cand(40.0, vec![(40, 50)], false),           // too light
        cand(60.0, vec![(12, 14), (22, 24)], false), // nested in the main list
        cand(55.0, vec![(60, 70)], false),
        cand(5.0, vec![(80, 90)], true), // tables are kept
    ]);
    let weights: Vec<f64> = chosen.iter().map(|c| c.weight).collect();
    assert_eq!(weights, [100.0, 55.0, 5.0]);
}
