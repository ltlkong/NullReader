use super::*;
use crate::model::made_up_formats::{DOC, PAGE, PICTURE, SHEET, TEXT_A, TEXT_B};
use crate::model::{EngineClass, Feature, FormatSpec};

fn f(spec: &FormatSpec) -> Format {
    spec.format.clone()
}

/// May output a page or a sheet.
fn light() -> Declaration {
    Declaration::scraper(
        EngineClass::Light,
        vec![Feature::Proxy],
        vec![PAGE, SHEET],
        vec![DOC],
    )
}

/// May output a page alone, and makes a picture of it.
fn browser() -> Declaration {
    Declaration::scraper(
        EngineClass::Heavy,
        vec![Feature::Render],
        vec![PAGE],
        vec![DOC, PICTURE],
    )
}

/// Makes both text formats of a page.
fn parser_a() -> Declaration {
    Declaration::parser([(PAGE, vec![TEXT_A, TEXT_B])])
}

/// Makes one more of a page.
fn parser_b() -> Declaration {
    Declaration::parser([(
        PAGE,
        vec![FormatSpec::new("table-a", "json", "application/json", true)],
    )])
}

/// Makes the first text format of a sheet.
fn sheets() -> Declaration {
    Declaration::parser([(SHEET, vec![TEXT_A])])
}

#[test]
fn a_scraper_output_needs_no_parser() {
    assert!(serves(&light(), [], &f(&DOC)));
    assert!(!serves(&light(), [], &f(&TEXT_A)));
    assert!(serves(&light(), [&parser_a()], &f(&TEXT_A)));
    assert!(!serves(&light(), [&parser_a()], &f(&PICTURE)));
    assert!(serves(&browser(), [], &f(&PICTURE)));
    let work = assign(&[f(&DOC)], &light(), &[("parser-a", &parser_a())]).unwrap();
    assert_eq!(work.own, vec![f(&DOC)]);
    assert!(work.conversions.is_empty());
    let work = assign(&[f(&PICTURE), f(&DOC)], &browser(), &[]).unwrap();
    assert_eq!(work.own, vec![f(&PICTURE), f(&DOC)]);
    assert!(work.conversions.is_empty());
}

/// A format is served when a parser makes it of a kind the scraper may output, and of no other.
#[test]
fn a_format_is_served_by_the_kinds_the_scraper_may_output() {
    let only_sheets = sheets();
    assert!(serves(&light(), [&only_sheets], &f(&TEXT_A)));
    assert!(!serves(&browser(), [&only_sheets], &f(&TEXT_A)));
    assert!(!serves(&light(), [&only_sheets], &f(&TEXT_B)));
    assert_eq!(
        assign(&[f(&TEXT_B)], &browser(), &[("sheets", &only_sheets)]),
        Err(f(&TEXT_B))
    );
}

#[test]
fn conversions_are_grouped_by_parser() {
    let (pa, pb) = (parser_a(), parser_b());
    let parsers = [("parser-a", &pa), ("parser-b", &pb)];
    let table = Format::from_static("table-a");
    let work = assign(
        &[
            f(&TEXT_A),
            f(&DOC),
            table.clone(),
            f(&PICTURE),
            f(&TEXT_B),
            f(&TEXT_A),
        ],
        &browser(),
        &parsers,
    )
    .unwrap();
    assert_eq!(work.own, vec![f(&DOC), f(&PICTURE)]);
    assert_eq!(
        work.conversions,
        vec![
            Conversion {
                parser: "parser-a".into(),
                content: PAGE,
                formats: vec![f(&TEXT_A), f(&TEXT_B)],
            },
            Conversion {
                parser: "parser-b".into(),
                content: PAGE,
                formats: vec![table.clone()],
            },
        ]
    );
    assert_eq!(
        work.formats(),
        vec![f(&DOC), f(&PICTURE), f(&TEXT_A), f(&TEXT_B), table]
    );
    assert_eq!(assign(&[f(&PICTURE)], &light(), &parsers), Err(f(&PICTURE)));
}

/// Each kind the scraper may output has its own shares.
#[test]
fn shares_are_divided_by_the_kind_that_comes() {
    let (pa, s) = (parser_a(), sheets());
    let work = assign(
        &[f(&TEXT_A), f(&TEXT_B)],
        &light(),
        &[("parser-a", &pa), ("sheets", &s)],
    )
    .unwrap();
    assert_eq!(
        work.conversions,
        vec![
            Conversion {
                parser: "parser-a".into(),
                content: PAGE,
                formats: vec![f(&TEXT_A), f(&TEXT_B)],
            },
            Conversion {
                parser: "sheets".into(),
                content: SHEET,
                formats: vec![f(&TEXT_A)],
            },
        ]
    );
    let sheet = SHEET;
    let of_sheet: Vec<&Conversion> = work.of_kind(&sheet).collect();
    assert_eq!(of_sheet.len(), 1);
    assert_eq!(of_sheet[0].parser, "sheets");
    assert_eq!(work.of_kind(&PAGE).count(), 1);
    assert_eq!(work.formats(), vec![f(&TEXT_A), f(&TEXT_B)]);
}

#[test]
fn a_format_the_scraper_makes_is_never_given_to_a_parser_too() {
    let both = Declaration::parser([(PAGE, vec![TEXT_A, DOC])]);
    let work = assign(
        &[f(&DOC), f(&TEXT_A), f(&TEXT_A)],
        &light(),
        &[("both", &both)],
    )
    .unwrap();
    assert_eq!(work.own, vec![f(&DOC)]);
    assert_eq!(
        work.of_kind(&PAGE).map(|c| &c.formats).collect::<Vec<_>>(),
        vec![&vec![f(&TEXT_A)]]
    );
}
