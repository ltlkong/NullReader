use nr_shared::model::Country;
use std::collections::BTreeMap;
use std::path::Path;

use nr_shared::model::CountryChoice;
use nr_shared::seed::files::read_dir;
use nr_shared::seed::{NamedSet, SeedKind};
use uuid::Uuid;

use super::*;

fn sites(yaml: &str) -> Result<Sites, String> {
    PlannerSeed::compile(PlannerSeed::merge(&[named("base", yaml)])?)
}

fn named(name: &str, yaml: &str) -> NamedSet {
    NamedSet {
        name: name.into(),
        files: [(PlannerSeed::DOCUMENTS[0].to_string(), yaml.to_string())].into(),
    }
}

fn task(url: &str, actions: Vec<Action>) -> TaskSpec {
    TaskSpec {
        id: Uuid::nil(),
        url: Some(url.into()),
        original_url: Some(url.into()),
        origin: Some("https://video.example".into()),
        formats: Vec::new(),
        country: Country::from_static("US"),
        country_chosen: CountryChoice::Default,
        actions,
        selectors: BTreeMap::new(),
        deadline_at_ms: 0,
        created_at_ms: 0,
        reply_to: None,
        type_spec: nr_shared::model::TaskTypeSpec::Scrape,
        parent: None,
        traffic_limit_bytes: nr_shared::tasks::TRAFFIC_LIMIT_BYTES,
        max_age_ms: 0,
    }
}

const TWO: &str = "
- id: watch
  site: '^https://([^/]+\\.)?video\\.example/watch([?#]|$)'
  steps: [{ type: scroll, screens: 2 }]
- id: any-page
  site: '^https://([^/]+\\.)?video\\.example/'
  steps: [{ type: click, selector: '#more', optional: true }]
";

#[test]
fn the_first_whose_site_the_address_matches_is_the_tasks() {
    let set = sites(TWO).unwrap();
    let id = |url| set.find(url).map(|s| s.id.as_str());
    assert_eq!(id("https://www.video.example/watch?v=1"), Some("watch"));
    assert_eq!(id("https://video.example/watchlater"), Some("any-page"));
    assert_eq!(id("https://video.example.org/watch"), None);
    assert_eq!(
        set.find("https://video.example/").unwrap().steps,
        [Action::Click {
            selector: "#more".into(),
            optional: true,
        }]
    );
}

#[test]
fn a_task_is_given_them_when_its_request_sent_none_and_keeps_them() {
    let set = sites(TWO).unwrap();
    let url = "https://video.example/watch?v=1";
    let given = set.for_task(&task(url, vec![]), None).unwrap();
    assert_eq!(given.id, "watch");
    // Its own actions, those alone.
    let own = task(url, vec![Action::Scroll { screens: None }]);
    assert_eq!(set.for_task(&own, None), None);
    // None stored for its address.
    assert_eq!(
        set.for_task(&task("https://elsewhere.example/", vec![]), None),
        None
    );
    // Once planned, those its plan gave, whatever is stored now.
    let plan = |site_actions| Plan {
        site: nr_shared::model::SiteKeys {
            origin: "https://video.example".into(),
            template: None,
        },
        steps: Vec::new(),
        heard: Vec::new(),
        late: None,
        planned_at_ms: 0,
        notes: Vec::new(),
        site_actions,
    };
    let empty = Sites::default();
    let kept = empty.for_task(&task(url, vec![]), Some(&plan(Some(given.clone()))));
    assert_eq!(kept, Some(given));
    assert_eq!(set.for_task(&task(url, vec![]), Some(&plan(None))), None);
}

#[test]
fn site_actions_that_could_never_run_or_match_are_refused() {
    let e = sites("- id: a\n  site: '('\n  steps: [{ type: scroll }]\n").unwrap_err();
    assert!(
        e.starts_with("site actions \"a\": its `site` is no pattern"),
        "{e}"
    );
    let e = sites("- id: a\n  site: x\n  steps: []\n").unwrap_err();
    assert!(e.contains("at least one step"), "{e}");
    let e = sites("- id: a\n  site: x\n  steps: [{ type: wait, ms: 500 }]\n").unwrap_err();
    assert!(e.contains("does not wait a fixed time"), "{e}");
    let e = sites("- id: a\n  site: x\n  steps: [{ type: capture, name: page1 }]\n").unwrap_err();
    assert!(e.contains("takes no snapshot"), "{e}");
    let e = sites("- id: a\n  site: x\n  steps: [{ type: click, selector: ' ' }]\n").unwrap_err();
    assert_eq!(e, "site actions \"a\": step 0: selector is empty");
    // A loop's actions are held to the same.
    let looped = |step: &str| {
        format!("- id: a\n  site: x\n  steps: [{{ type: loop, times: 3, actions: [{step}] }}]\n")
    };
    let e = sites(&looped("{ type: wait, ms: 500 }")).unwrap_err();
    assert!(e.contains("step 0: a seeded step does not wait"), "{e}");
    let e = sites(&looped("{ type: capture, name: page1 }")).unwrap_err();
    assert!(e.contains("takes no snapshot"), "{e}");
    let e = sites(&looped("{ type: click, selector: ' ' }")).unwrap_err();
    assert_eq!(
        e,
        "site actions \"a\": step 0: action 0 of the loop: selector is empty"
    );
    assert!(sites(&looped("{ type: click, selector: a.next }")).is_ok());
    // A judge waits for what a click loaded, in a loop or out of one.
    assert!(
        sites(&looped(
            "{ type: click, selector: a.next }, { type: judge }"
        ))
        .is_ok()
    );
    assert!(
        sites("- id: a\n  site: x\n  steps: [{ type: click, selector: a }, { type: judge }]\n")
            .is_ok()
    );
    let e = sites("- id: a\n  site: x\n  on: {}\n  steps: [{ type: scroll }]\n").unwrap_err();
    assert!(
        e.starts_with("base/sites.yaml: "),
        "a field it does not have: {e}"
    );
    // An id written twice, in one set or in two.
    let once = "- id: a\n  site: x\n  steps: [{ type: scroll }]\n";
    let merged = PlannerSeed::merge(&[named("base", once), named("more", once)]).unwrap();
    let e = PlannerSeed::compile(merged).unwrap_err();
    assert_eq!(e, "site actions \"a\" are written twice");
    // A set may hold none.
    let none = NamedSet {
        name: "none".into(),
        files: BTreeMap::default(),
    };
    assert!(PlannerSeed::merge(&[none]).unwrap().is_empty());
}

#[test]
fn the_base_opens_a_youtube_videos_transcript() {
    use nr_shared::model::Verb;

    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../seed/planner");
    let set = NamedSet {
        name: "base".into(),
        files: read_dir(&base).unwrap(),
    };
    let set = PlannerSeed::compile(PlannerSeed::merge(&[set]).unwrap()).unwrap();
    for url in [
        "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
        "https://youtube.com/watch?v=dQw4w9WgXcQ&t=42",
        "https://m.youtube.com/watch?v=dQw4w9WgXcQ",
    ] {
        let stored = set.find(url).expect(url);
        assert_eq!(stored.id, "youtube-watch");
        // A walk down for the comments, then the description opened and the transcript asked for,
        // each a page may lack.
        assert_eq!(
            Verb::of(&stored.steps),
            [Verb::WaitFor, Verb::Click, Verb::Scroll]
        );
        assert!(matches!(
            stored.steps[0],
            Action::Scroll { screens: Some(_) }
        ));
        assert!(stored.steps[1..].iter().all(Action::optional));
    }
    for url in [
        "https://www.youtube.com/",
        "https://www.youtube.com/results?search_query=watch",
        "https://www.youtube.com/watchlater",
        "https://www.youtube.com/@channel/watch",
        "https://notyoutube.com/watch?v=1",
        "https://www.youtube.com.example/watch?v=1",
        "http://www.youtube.com/watch?v=1",
    ] {
        assert!(set.find(url).is_none(), "{url}");
    }
}
