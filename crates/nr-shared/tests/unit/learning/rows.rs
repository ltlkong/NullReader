use super::*;
use crate::model::GroupKey;
use crate::model::made_up_kinds::{heavy_a, light_a};

#[test]
fn a_row_is_read_back_as_stored() {
    let rows = [
        Row::Kind {
            scraper: light_a(),
            state: State::Session,
        },
        Row::Exit {
            scraper: heavy_a(),
            kept: true,
            seed: "isp-de-1".into(),
        },
        Row::Exit {
            scraper: light_a(),
            kept: false,
            seed: "local".into(),
        },
        Row::Group {
            scraper: heavy_a(),
            group: GroupKey::of("isp-de-1", Some("dc:fra 2")),
        },
        Row::Door {
            seed: "isp-de-1".into(),
        },
        Row::GroupDoor {
            group: GroupKey::of("isp-de-1", Some("dc:fra 2")),
        },
    ];
    for row in rows {
        assert_eq!(
            Row::parse(&row.stored()),
            Some(row.clone()),
            "{}",
            row.stored()
        );
    }
    assert_eq!(Row::parse("kind:light-a:sleepy"), None);
    assert_eq!(Row::parse("exit:light-a:held:isp"), None);
    assert_eq!(Row::parse("door:light-a:x"), None);
}

#[test]
fn a_new_visitors_passes_speak_for_every_state_and_every_refusal_for_it() {
    use State::*;
    assert!(Session.passes_of(New) && Warm.passes_of(New) && New.passes_of(New));
    assert!(!Session.passes_of(Warm) && !Warm.passes_of(Session));
    assert!(New.refusals_of(Session) && New.refusals_of(Warm));
    assert!(!Session.refusals_of(New) && !Session.refusals_of(Warm));
    assert!(Session.refusals_of(Session));
}

#[test]
fn counts_add_up_and_say_what_was_judged() {
    let mut c = Counts::default();
    assert!(!c.judged());
    c.add(Counter::WholeMs, 1_200.0);
    assert!(!c.judged(), "a time alone judges nothing");
    c.add(Counter::Stopped, 1.0);
    assert!(c.judged());
    let mut sum = Counts::default();
    sum.add_all(&c, 0.5);
    assert_eq!(sum.whole_ms, 600.0);
    let counted: Vec<_> = sum.counted().collect();
    assert_eq!(
        counted,
        [(Counter::WholeMs, 600.0), (Counter::Stopped, 0.5)]
    );
    for &counter in Counter::VARIANTS {
        assert_eq!(counter.as_str().parse::<Counter>().ok(), Some(counter));
    }
}
