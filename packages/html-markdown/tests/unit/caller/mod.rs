//! What the caller decides: asked of each element the markup shows whether it is left out and why,
//! through the package's own view and selectors.

use crate::support::markdown_with;
use html_markdown::{Element, KeepAll, LeaveOut, Options, Reason, Selector, SelectorSet};

/// A caller that leaves out what one selector matches, for one reason.
struct LeaveOutMatching {
    selector: Selector,
    reason: Reason,
}

impl LeaveOut for LeaveOutMatching {
    fn leave_out(&mut self, element: Element<'_>) -> Option<Reason> {
        element.matches(&self.selector).then_some(self.reason)
    }
}

fn left_out(html: &str, css: &str, reason: Reason) -> String {
    let mut caller = LeaveOutMatching {
        selector: Selector::parse(css).expect("a selector"),
        reason,
    };
    markdown_with(html.as_bytes(), None, &Options::default(), &mut caller)
}

/// A caller that keeps everything and notes the tags it was asked of.
#[derive(Default)]
struct Asked {
    tags: Vec<String>,
}

impl LeaveOut for Asked {
    fn leave_out(&mut self, element: Element<'_>) -> Option<Reason> {
        self.tags.push(element.tag().to_string());
        None
    }
}

#[test]
fn the_default_caller_keeps_everything() {
    let html = b"<nav>Menu</nav><p>Body</p>";
    assert_eq!(
        markdown_with(html, None, &Options::default(), &mut KeepAll),
        "Menu\n\nBody"
    );
}

#[test]
fn a_notice_left_out_still_parts_what_it_stands_between() {
    let html = "<div>Before<div class=\"ad\">Advert</div>after</div>";
    assert_eq!(left_out(html, ".ad", Reason::Notice), "Before after");
}

#[test]
fn the_page_frame_left_out_still_parts_what_it_stands_between() {
    let html = "<div>Before<nav>Home · About</nav>after</div><p>Body</p>";
    assert_eq!(left_out(html, "nav", Reason::Frame), "Before after\n\nBody");
}

#[test]
fn what_is_drawn_otherwise_is_left_out_with_all_it_holds() {
    let html =
        "<p>Seen <span class=\"rolling\"><span><b>0</b><b>1</b><b>2</b></span></span> times</p>";
    assert_eq!(
        left_out(html, ".rolling", Reason::DrawnOtherwise),
        "Seen times"
    );
}

#[test]
fn the_caller_is_not_asked_of_what_does_not_show_or_is_left_out() {
    struct Recorder(Asked);

    impl LeaveOut for Recorder {
        fn leave_out(&mut self, element: Element<'_>) -> Option<Reason> {
            self.0.leave_out(element);
            (element.attr("class") == Some("ad")).then_some(Reason::Notice)
        }
    }

    let html = "<p>One</p><script>1</script><p hidden><b>hidden</b></p>\
                <input type=\"hidden\"><div class=\"ad\"><span>inside</span></div><p><i>Two</i></p>";
    let mut caller = Recorder(Asked::default());
    let written = markdown_with(html.as_bytes(), None, &Options::default(), &mut caller);
    assert_eq!(written, "One\n\n*Two*");
    assert_eq!(caller.0.tags, ["html", "body", "p", "div", "p", "i"]);
}

#[test]
fn an_element_children_are_all_asked_before_their_own() {
    let html = b"<div><p><b>a</b></p><p><i>b</i></p></div>";
    let mut caller = Asked::default();
    markdown_with(html, None, &Options::default(), &mut caller);
    assert_eq!(caller.tags, ["html", "body", "div", "p", "p", "b", "i"]);
}

#[test]
fn the_caller_sees_an_element_through_the_package_view() {
    struct Viewer {
        seen: Vec<String>,
        heading: Selector,
    }
    impl LeaveOut for Viewer {
        fn leave_out(&mut self, element: Element<'_>) -> Option<Reason> {
            if element.tag() == "section" {
                let mut attrs: Vec<String> = element
                    .attrs()
                    .map(|(name, value)| format!("{name}={value}"))
                    .collect();
                attrs.sort();
                let children: Vec<&str> = element.children().map(|child| child.tag()).collect();
                let text: String = element.text().collect();
                let parent = element.parent().map(|parent| parent.tag());
                let heading = element.children().any(|child| child.matches(&self.heading));
                self.seen.push(format!(
                    "{} {:?} {:?} {:?} {text:?} {heading}",
                    attrs.join(" "),
                    element.attr("id"),
                    children,
                    parent
                ));
            }
            None
        }
    }
    let html = b"<body><section id=\"main\" class=\"wide\"><h2>Title</h2><script>no</script><p>Body <b>text</b></p></section>";
    let mut caller = Viewer {
        seen: Vec::new(),
        heading: "h1, h2".parse().expect("a selector"),
    };
    markdown_with(html, None, &Options::default(), &mut caller);
    assert_eq!(
        caller.seen,
        [
            "class=wide id=main Some(\"main\") [\"h2\", \"script\", \"p\"] Some(\"body\") \"TitleBody text\" true"
        ]
    );
}

#[test]
fn the_view_tells_an_element_and_its_own_texts() {
    /// Notes each element's own texts and whether it shows text, and whether its parent is the
    /// element asked before it of that tag.
    #[derive(Default)]
    struct Viewer {
        seen: Vec<String>,
        sections: Vec<html_markdown::ElementId>,
    }
    impl LeaveOut for Viewer {
        fn leave_out(&mut self, element: Element<'_>) -> Option<Reason> {
            if element.tag() == "section" {
                self.sections.push(element.id());
            }
            let in_section = element
                .parent()
                .is_some_and(|parent| self.sections.contains(&parent.id()));
            let own: Vec<&str> = element.own_texts().collect();
            self.seen.push(format!(
                "{} {own:?} {} {in_section}",
                element.tag(),
                element.shows_text()
            ));
            None
        }
    }
    let html = b"<body><section>One <b>two</b> three<iframe>fallback</iframe></section>";
    let mut caller = Viewer::default();
    markdown_with(html, None, &Options::default(), &mut caller);
    assert_eq!(
        caller.seen[2..],
        [
            "section [\"One \", \" three\"] true false",
            "b [\"two\"] true true",
        ]
    );
}

#[test]
fn a_selector_that_is_not_css_is_an_error() {
    assert!(Selector::parse("div > > p").is_err());
    assert!("p:no-such-class".parse::<Selector>().is_err());
    assert!(Selector::parse("ul > li:first-child, a[href^=\"https\"]").is_ok());
}

#[test]
fn the_option_leaves_out_what_its_selectors_match() {
    let html = b"<div id=\"cookie\">We use cookies</div><aside>Side</aside>\
                 <div class=\"box AD-wrap\">Advert</div><div data-kind=\"promo\"><p>Promo</p></div>\
                 <P>Body</P>";
    let selectors = [
        "#cookie",
        "ASIDE",
        ".AD-wrap",
        "div[data-kind=\"promo\"] > p",
        "p:has(",
        "",
    ];
    let set = SelectorSet::new(&selectors);
    let chosen = set.all();
    let options = Options {
        leave_out: Some(&chosen),
        ..Options::default()
    };
    assert_eq!(markdown_with(html, None, &options, &mut KeepAll), "Body");
}

#[test]
fn the_option_matches_class_and_id_as_written() {
    let html = b"<!doctype html><div class=\"Ad\">Kept</div><div id=\"Top\">Kept too</div>";
    let selectors = [".ad", "#top"];
    let set = SelectorSet::new(&selectors);
    let chosen = set.all();
    let options = Options {
        leave_out: Some(&chosen),
        ..Options::default()
    };
    assert_eq!(
        markdown_with(html, None, &options, &mut KeepAll),
        "Kept\n\nKept too"
    );
}

#[test]
fn the_option_matches_attributes_by_name_as_html_writes_them() {
    let html =
        b"<!doctype html><div data-testid=\"cookie-bar\">Bar</div><div DATA-Consent>Consent</div>\
                 <div class=\"cookieBox-1\">Box</div><div data-testid=\"other\">Kept</div>\
                 <div data-consent-later>Kept too</div>";
    let selectors = [
        "[data-testid=\"cookie-bar\"]",
        "[Data-Consent]",
        "[class^=\"cookieBox-\"]",
    ];
    let set = SelectorSet::new(&selectors);
    let chosen = set.all();
    let options = Options {
        leave_out: Some(&chosen),
        ..Options::default()
    };
    assert_eq!(
        markdown_with(html, None, &options, &mut KeepAll),
        "Kept\n\nKept too"
    );
}

#[test]
fn the_option_holds_thousands_of_selectors() {
    let mut selectors: Vec<String> = Vec::new();
    for at in 0..3_000 {
        selectors.push(format!(".ad-{at}"));
        selectors.push(format!("#banner-{at}"));
        selectors.push(format!("div[data-ad-slot=\"{at}\"]"));
    }
    selectors.push("a[href*=\"tracker\"]".to_string());
    let selectors: Vec<&str> = selectors.iter().map(String::as_str).collect();
    let mut html = String::new();
    for at in 0..1_000 {
        html.push_str(&format!(
            "<div class=\"ad-{at}\">Advert</div><div id=\"banner-{}\">Banner</div><p class=\"text\">Word {at}</p>\
             <div data-ad-slot=\"{at}\">Slot</div><a href=\"/tracker\">Track</a>",
            at + 2_000
        ));
    }
    let set = SelectorSet::new(&selectors);
    let chosen = set.all();
    let options = Options {
        leave_out: Some(&chosen),
        ..Options::default()
    };
    let written = markdown_with(html.as_bytes(), None, &options, &mut KeepAll);
    let expected: Vec<String> = (0..1_000).map(|at| format!("Word {at}")).collect();
    assert_eq!(written, expected.join("\n\n"));
}

#[test]
fn the_option_and_the_caller_both_leave_out() {
    let html = b"<div class=\"a\">A</div><div class=\"b\">B</div><div>C</div>";
    let selectors = [".a"];
    let mut caller = LeaveOutMatching {
        selector: Selector::parse(".b").expect("a selector"),
        reason: Reason::Frame,
    };
    let set = SelectorSet::new(&selectors);
    let chosen = set.all();
    let options = Options {
        leave_out: Some(&chosen),
        ..Options::default()
    };
    assert_eq!(markdown_with(html, None, &options, &mut caller), "C");
}

#[test]
fn the_option_is_given_the_selectors_chosen_of_the_set() {
    let html = b"<div class=\"a\">A</div><div class=\"b\">B</div><div id=\"c\">C</div><p>D</p>";
    let set = SelectorSet::new(&[".a", "p:has(", "#c", ".b"]);
    assert_eq!(set.len(), 4);
    assert!(set.compiled(0) && !set.compiled(1) && set.compiled(2) && !set.compiled(4));
    // A place outside the set, and one that did not compile, choose nothing.
    let chosen = set.choose([0, 1, 3, 9]);
    assert_eq!(chosen.len(), 2);
    let options = Options {
        leave_out: Some(&chosen),
        ..Options::default()
    };
    assert_eq!(markdown_with(html, None, &options, &mut KeepAll), "C\n\nD");
    // Each page its own choice of the one set.
    let chosen = set.choose([2]);
    let options = Options {
        leave_out: Some(&chosen),
        ..Options::default()
    };
    assert_eq!(
        markdown_with(html, None, &options, &mut KeepAll),
        "A\n\nB\n\nD"
    );
    assert!(set.choose([]).is_empty());
}
