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
        country: Some("de".into()),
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
            (Of::Vendor("vendor-a".into()), 2),
            (
                Of::Everywhere {
                    country: "de".into()
                },
                1
            ),
        ]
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
