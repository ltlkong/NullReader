//! `markdown`: what the page shows, as Markdown (`html_markdown`).

use crate::{DocumentPage, OutputSink, Pages, ParseError};
use html_markdown::{Links, Options, convert};

pub(crate) async fn run(
    page: &DocumentPage,
    pages: Pages,
    sink: OutputSink,
) -> Result<(), ParseError> {
    let markdown = page
        .read("markdown", move |page| {
            let stop = page.stop().clone();
            let parsed = page.parsed()?;
            let leaving = pages.leaving_out(parsed.url());
            let selectors = leaving.selectors();
            let told = || stop.told();
            convert(
                parsed,
                &Options {
                    leave_out: Some(&selectors),
                    links: Links::Reference,
                    glance: true,
                    stop: Some(&told),
                },
                &mut leaving.caller(parsed),
            )
            .map_err(|_stopped| ParseError::Canceled)
        })
        .await?;
    sink.write(markdown).await
}
