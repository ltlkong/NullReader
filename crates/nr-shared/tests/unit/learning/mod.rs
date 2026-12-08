use super::*;
use crate::model::SiteKeys;
use crate::model::made_up_kinds::light_a;
use crate::time::day_of;

const TODAY: u64 = 20_000;

fn kind_row() -> Row {
    Row::Kind {
        scraper: light_a(),
        state: State::New,
    }
}

fn exit_row() -> Row {
    Row::Exit {
        scraper: light_a(),
        kept: false,
        seed: "isp".into(),
    }
}

fn passed() -> Counts {
    let mut c = Counts::default();
    c.add(Counter::Passed, 1.0);
    c
}

fn site(template: Option<&str>) -> SiteKeys {
    SiteKeys {
        origin: "https://a.example".into(),
        template: template.map(str::to_string),
    }
}

#[test]
fn a_kinds_row_is_counted_on_every_level_an_exits_on_the_sites_and_a_doors_on_the_site_alone() {
    let door = Row::Door { seed: "isp".into() };
    let counted = Counted {
        country: Some(Country::from_static("DE")),
        site: site(Some("tpl_1")),
        vendor: Some("vendor-a".into()),
        rows: vec![
            (kind_row(), passed()),
            (exit_row(), passed()),
            (door, passed()),
        ],
    };
    let counted_at: Vec<(Of, usize)> = levels(&counted)
        .into_iter()
        .map(|(of, rows)| (of, rows.len()))
        .collect();
    let at = |key: &str| Of::Site {
        country: "de".into(),
        key: key.into(),
    };
    assert_eq!(
        counted_at,
        [
            (at("tpl_1"), 1),
            (at("https://a.example"), 3),
            (
                Of::Everywhere {
                    country: "de".into()
                },
                1
            ),
        ]
    );
    let at_its_vendor: Vec<&Row> = at_vendor(&counted)
        .into_iter()
        .map(|(row, _)| row)
        .collect();
    assert_eq!(
        at_its_vendor,
        [&kind_row(), &exit_row()],
        "a kind's and an exit's rows are counted at the site's vendor, a door's not"
    );
    let plain = Counted {
        country: None,
        site: site(None),
        vendor: None,
        rows: vec![(exit_row(), passed())],
    };
    let counted_at: Vec<Of> = levels(&plain).into_iter().map(|(of, _)| of).collect();
    assert_eq!(
        counted_at,
        [Of::Site {
            country: String::new(),
            key: "https://a.example".into()
        }],
        "an exit's row alone is counted at the site alone"
    );
}

/// A step whose page names no vendor (one let in, as a vendor lets a visitor in) is counted at the
/// vendor last named on its origin; on an origin none was named on, at no vendor.
#[tokio::test]
async fn a_step_is_counted_at_its_sites_last_named_vendor_when_its_page_names_none() {
    let store = MemoryLearningStore::default();
    let now_ms = crate::time::day_start_ms(TODAY);
    let refused = {
        let mut c = Counts::default();
        c.add(Counter::Refused, 1.0);
        c
    };
    let step = |origin: &str, vendor: Option<&str>, counts: &Counts| Counted {
        country: None,
        site: SiteKeys {
            origin: origin.into(),
            template: None,
        },
        vendor: vendor.map(str::to_string),
        rows: vec![(kind_row(), *counts)],
    };
    store.count(
        &step("https://a.example", Some("vendor-a"), &refused),
        now_ms,
    );
    store.count(&step("https://a.example", None, &passed()), now_ms);
    store.count(&step("https://b.example", None, &passed()), now_ms);
    let levels = store
        .read(&[
            Of::Vendor("vendor-a".into()),
            Of::VendorOf("https://a.example".into()),
            Of::VendorOf("https://b.example".into()),
        ])
        .await
        .unwrap();
    let at_vendor = levels[0].weighed(TODAY);
    assert_eq!(
        (
            at_vendor[&kind_row()].passed,
            at_vendor[&kind_row()].refused
        ),
        (1.0, 1.0),
        "the refusal its page named the vendor on, and the pass on the same site that named none"
    );
    assert_eq!(levels[1].vendor.as_deref(), Some("vendor-a"));
    assert_eq!(
        levels[2].vendor, None,
        "a site no page named a vendor on has none, and its step counted at none"
    );
}

#[test]
fn a_days_count_weighs_half_as_much_for_each_day_of_age() {
    let field =
        |day: u64, counter: Counter| format!("{} {day} {}", kind_row().stored(), counter.as_str());
    let level = Level::read(HashMap::from([
        (field(TODAY, Counter::Passed), "4".to_string()),
        (field(TODAY - 1, Counter::Passed), "4".to_string()),
        (field(TODAY - 2, Counter::Refused), "8".to_string()),
        (field(TODAY - 7, Counter::Passed), "100".to_string()),
    ]))
    .unwrap();
    let rows = level.weighed(TODAY);
    assert_eq!(rows.len(), 1);
    let c = rows[&kind_row()];
    assert_eq!(
        c.passed, 6.0,
        "4 today and half of yesterday's 4; a week ago gone"
    );
    assert_eq!(c.refused, 2.0);
    assert_eq!(level.vendor, None);
    let vendor = Level::read(HashMap::from([(
        VENDOR_FIELD.to_string(),
        "vendor-a".to_string(),
    )]));
    assert_eq!(vendor.unwrap().vendor.as_deref(), Some("vendor-a"));
}

/// The one weighing, which a count kept the same way elsewhere reads too.
#[test]
fn a_day_is_the_epochs_and_weighs_half_for_each_day_of_age() {
    let start = crate::time::day_start_ms(TODAY);
    assert_eq!(day_of(start + crate::time::day_start_ms(1) - 1), TODAY);
    assert_eq!(day_of(crate::time::day_start_ms(TODAY + 1)), TODAY + 1);
    assert_eq!(weight(TODAY, TODAY), Some(1.0));
    assert_eq!(weight(TODAY - 2, TODAY), Some(0.25));
    assert_eq!(
        weight(TODAY + 1, TODAY),
        Some(1.0),
        "never more than today's"
    );
    assert_eq!(weight(TODAY - (KEPT_DAYS - 1), TODAY), Some(1.0 / 64.0));
    assert_eq!(weight(TODAY - KEPT_DAYS, TODAY), None, "a week old: gone");
}

/// A field that does not decode is no counter never added to: the read is an error naming it.
#[test]
fn a_field_that_does_not_decode_is_an_error_naming_it() {
    let field = format!(
        "{} {TODAY} {}",
        kind_row().stored(),
        Counter::Passed.as_str()
    );
    for (field, value) in [
        ("not a day field".to_string(), "1".to_string()),
        (field.replace("passed", "lost"), "1".to_string()),
        (field, "many".to_string()),
    ] {
        let err = Level::read(HashMap::from([(field.clone(), value)])).unwrap_err();
        assert!(err.contains(&format!("`{field}`")), "{err}");
    }
}

/// A level held while followed drops the days no longer kept as newer days are heard, as the store
/// drops them, and keeps no count of such a day.
#[test]
fn a_held_level_drops_the_days_past_those_kept_as_newer_ones_are_heard() {
    let field =
        |row: &Row, day: u64| format!("{} {day} {}", row.stored(), Counter::Passed.as_str());
    let mut level = Level::read(HashMap::from([
        (field(&kind_row(), TODAY), "1".to_string()),
        (field(&exit_row(), TODAY - 1), "1".to_string()),
    ]))
    .unwrap();
    let later = TODAY + KEPT_DAYS;
    level.heard(&field(&kind_row(), later), "2").unwrap();
    assert_eq!(
        level.days,
        HashMap::from([(
            kind_row(),
            vec![(later, {
                let mut c = Counts::default();
                c.add(Counter::Passed, 2.0);
                c
            })]
        )]),
        "today's and yesterday's gone a week on, the row left with none with them"
    );
    level.heard(&field(&exit_row(), TODAY), "5").unwrap();
    assert!(
        !level.days.contains_key(&exit_row()),
        "a count of a day gone is not kept"
    );
}
