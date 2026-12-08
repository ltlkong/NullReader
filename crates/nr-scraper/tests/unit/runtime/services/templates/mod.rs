//! A delivered page filed among its site's templates, its own template made of its document, of
//! what it shows.

use nr_shared::templates::TemplateStore;
use nr_testing::templates::MemoryTemplateStore;

use super::*;

const ORIGIN: &str = "https://forum.example";

/// A thread's page: its comments, and a dialog it does not show.
fn thread(title: &str, comments: usize, hidden: &str) -> Bytes {
    let comments = "<article><p>a comment</p><a href=/u/x>x</a></article>".repeat(comments);
    Bytes::from(format!(
        "<html><head><title>{title}</title></head><body><header><nav><a href=/>home</a></nav></header>\
         <main><h1>{title}</h1><section>{comments}</section></main>\
         <div hidden>{hidden}</div><footer><p>footer</p></footer></body></html>"
    ))
}

/// Filing one page at a time, the pages waiting or being filed weighing `bytes` at most.
fn filer_within(store: Arc<MemoryTemplateStore>, bytes: u64) -> Arc<TemplateFiler> {
    TemplateFiler::new(
        store,
        Clock::simulated(1_700_000_000_000),
        crate::runtime::config::machine::Filings {
            at_once: nr_testing::machine::places(1),
            bytes,
        },
    )
}

fn filer(store: Arc<MemoryTemplateStore>) -> Arc<TemplateFiler> {
    filer_within(store, 1 << 20)
}

#[tokio::test]
async fn threads_of_two_boards_merge_into_the_threads_template() {
    let store = Arc::new(MemoryTemplateStore::default());
    let filer = filer(store.clone());
    let first = filer
        .filed(
            ORIGIN,
            &format!("{ORIGIN}/r/rust/comments/1a/one/"),
            thread("one", 3, ""),
            None,
        )
        .await
        .unwrap();
    assert_eq!(
        first.template.text(),
        "/r/rust/comments/1a/one/",
        "a page by itself"
    );
    let second = filer
        .filed(
            ORIGIN,
            &format!("{ORIGIN}/r/tokio/comments/2b/two/"),
            thread("two", 5, ""),
            None,
        )
        .await
        .unwrap();
    assert_eq!(second.id, first.id, "merged into it");
    let held = store.read(ORIGIN).await.unwrap();
    assert_eq!(
        held.templates
            .iter()
            .map(|t| t.template.text())
            .collect::<Vec<_>>(),
        ["/r/{a}/comments/{b}/{c}/"]
    );
    assert_eq!(held.templates[0].template.pages, 2);
}

#[test]
fn what_the_page_does_not_show_is_no_part_of_its_template() {
    let url = Url::parse(&format!("{ORIGIN}/r/rust/comments/1a/one/")).unwrap();
    let plain = page_template(&thread("one", 3, ""), None, &url);
    let with_dialog = page_template(
        &thread(
            "one",
            3,
            "<form><fieldset><input><button>go</button></fieldset></form>",
        ),
        None,
        &url,
    );
    assert!(!plain.fingerprint.is_empty());
    assert_eq!(plain, with_dialog);
    assert!(
        plain.fingerprint.windows(2).all(|pair| pair[0] < pair[1]),
        "sorted, each once"
    );
}

/// A filing of `page` at `url` on [`ORIGIN`], and what it weighs while it waits or is filed: the
/// very values filed, as they are held (a string by what it allocated).
type Filing = ((String, String), (Bytes, Option<String>));

fn filing(url: String, page: Bytes) -> (Filing, u32) {
    let filing = ((ORIGIN.to_string(), url), (page, None));
    let weighs = weight(&filing.0, &filing.1);
    (filing, weighs)
}

/// `filing` filed by `filer`.
fn file(filer: &Arc<TemplateFiler>, ((origin, url), (page, charset)): Filing) {
    filer.file(origin, url, page, charset);
}

/// The pages waiting to be filed hold no more than their room: one that does not fit is not filed,
/// and what a filed page held is given back once it is filed.
#[tokio::test]
async fn pages_waiting_to_be_filed_are_held_within_their_bytes() {
    let store = Arc::new(MemoryTemplateStore::default());
    let (one, first) = filing(
        format!("{ORIGIN}/r/rust/comments/1a/one/"),
        thread("one", 3, ""),
    );
    let (two, second) = filing(format!("{ORIGIN}/c/two"), thread("two", 3, ""));
    let room = first + second / 2;
    let filer = filer_within(store.clone(), u64::from(room));
    // The one filing at a time is taken: the pages wait.
    let turn = filer.room.place().await;
    file(&filer, one);
    assert_eq!(
        filer.held.available_permits(),
        (room - first) as usize,
        "the first waits, held"
    );
    file(&filer, two);
    assert_eq!(
        filer.held.available_permits(),
        (room - first) as usize,
        "the second did not fit and is not held"
    );
    drop(turn);
    // Once every filing gave back what it held, the first alone was filed.
    drop(filer.held.acquire_many(room).await.unwrap());
    let held = store.read(ORIGIN).await.unwrap();
    assert_eq!(
        held.templates
            .iter()
            .map(|t| t.template.text())
            .collect::<Vec<_>>(),
        ["/r/rust/comments/1a/one/"]
    );
}
