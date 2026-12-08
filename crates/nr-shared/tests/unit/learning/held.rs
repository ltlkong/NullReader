use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;

use super::*;
use crate::learning::{Counter, Row, State, VENDOR_FIELD};
use crate::model::made_up_kinds::light_a;
use crate::stores::{Hear, Heard};

const TODAY: u64 = 20_000;

fn kind_row() -> Row {
    Row::Kind {
        scraper: light_a(),
        state: State::New,
    }
}

fn site(template: Option<&str>) -> SiteKeys {
    SiteKeys {
        origin: "https://a.example".into(),
        template: template.map(str::to_string),
    }
}

/// A store of levels in memory, counting its reads.
#[derive(Default)]
struct Stub {
    levels: Mutex<HashMap<Of, HashMap<String, String>>>,
    reads: Mutex<Vec<Vec<Of>>>,
}

#[async_trait]
impl LearningStore for Stub {
    async fn read(&self, of: &[Of]) -> Result<Vec<Level>, BusError> {
        self.reads.lock().unwrap().push(of.to_vec());
        let levels = self.levels.lock().unwrap();
        of.iter()
            .map(|o| {
                Level::read(levels.get(o).cloned().unwrap_or_default()).map_err(|what| {
                    BusError::Decode {
                        key: format!("{o:?}"),
                        what,
                        source: None,
                    }
                })
            })
            .collect()
    }

    fn follow(&self, _: CancellationToken, mut hear: Hear<Changed>) {
        hear(Heard::Subscribed);
    }
}

#[tokio::test(start_paused = true)]
async fn what_is_learned_is_read_once_and_kept_by_what_counts_say() {
    let store = Arc::new(Stub::default());
    let today = |counter: Counter| format!("{} {TODAY} {}", kind_row().stored(), counter.as_str());
    let origin = Of::Site {
        country: "de".into(),
        key: "https://a.example".into(),
    };
    store.levels.lock().unwrap().extend([
        (
            origin.clone(),
            HashMap::from([(today(Counter::Passed), "2".to_string())]),
        ),
        (
            Of::VendorOf("https://a.example".into()),
            HashMap::from([(VENDOR_FIELD.to_string(), "vendor-a".to_string())]),
        ),
        (
            Of::Vendor("vendor-a".into()),
            HashMap::from([(today(Counter::Refused), "3".to_string())]),
        ),
    ]);
    let view = HeldLearning::new(
        store.clone(),
        Clock::simulated(crate::time::day_start_ms(TODAY)),
        1 << 20,
    );
    Follow::read(&view).await.unwrap();
    let learned = view
        .learned(Some(Country::from_static("DE")), &site(Some("tpl_1")))
        .await
        .unwrap();
    assert_eq!(learned.site[&kind_row()].passed, 2.0);
    assert_eq!(learned.vendor[&kind_row()].refused, 3.0);
    assert!(learned.template.is_empty() && learned.everywhere.is_empty());
    assert_eq!(
        store.reads.lock().unwrap().len(),
        2,
        "the site's levels, then its vendor's"
    );

    // A count's change carries its field's total, so hearing it twice changes nothing.
    for _ in 0..2 {
        view.apply(Changed {
            of: origin.clone(),
            field: today(Counter::Passed),
            value: "3".into(),
        });
    }
    let learned = view
        .learned(Some(Country::from_static("DE")), &site(Some("tpl_1")))
        .await
        .unwrap();
    assert_eq!(
        learned.site[&kind_row()].passed,
        3.0,
        "kept by the count heard, once whatever it is heard"
    );
    assert_eq!(store.reads.lock().unwrap().len(), 2, "held");

    // A change that does not decode drops the level it names.
    view.apply(Changed {
        of: origin.clone(),
        field: today(Counter::Passed),
        value: "many".into(),
    });
    store
        .levels
        .lock()
        .unwrap()
        .get_mut(&origin)
        .unwrap()
        .insert("not a day field".into(), "1".into());
    let err = view
        .learned(Some(Country::from_static("DE")), &site(Some("tpl_1")))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("`not a day field`"), "{err}");
    assert_eq!(store.reads.lock().unwrap().len(), 3, "read again");
}
