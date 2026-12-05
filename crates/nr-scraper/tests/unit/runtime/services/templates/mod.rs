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

fn filer(store: Arc<MemoryTemplateStore>) -> Arc<TemplateFiler> {
    TemplateFiler::new(
        store,
        Clock::simulated(1_700_000_000_000),
        nr_testing::machine::places(1),
    )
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
