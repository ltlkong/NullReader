//! One tokenizer pass (`lol_html`) over the whole document that feeds the `text` and `html` outputs
//! together.

use std::cell::RefCell;
use std::rc::Rc;

use crate::{DocumentPage, OutputSink, ParseError, Stop};
use lol_html::html_content::TextType;
use lol_html::{HtmlRewriter, Settings, comments, element, end_tag, text};

use crate::parsers::markdown::outputs::html;
use crate::parsers::markdown::outputs::text::{self, TextWriter};

pub(crate) struct Sinks {
    pub text: Option<OutputSink>,
    pub html: Option<OutputSink>,
}

impl Sinks {
    pub(crate) fn any(&self) -> bool {
        self.text.is_some() || self.html.is_some()
    }
}

#[derive(Default)]
struct TextState {
    writer: TextWriter,
    /// Depth inside elements whose content is not page text.
    skip: usize,
}

/// The page's `text` and `html`, written to `sinks` as they are made, on the page's thread.
pub(crate) async fn run(page: &DocumentPage, sinks: Sinks) -> Result<(), ParseError> {
    page.read("markdown", move |page| {
        let stop = page.stop().clone();
        stop.check()?;
        rewrite(page.text().as_bytes(), &stop, sinks)
    })
    .await
}

/// `body`: the document as UTF-8.
fn rewrite(body: &[u8], stop: &Stop, sinks: Sinks) -> Result<(), ParseError> {
    let want_text = sinks.text.is_some();
    let want_html = sinks.html.is_some();
    let text_state = Rc::new(RefCell::new(TextState::default()));
    let cleaned = Rc::new(RefCell::new(Vec::<u8>::new()));

    let ts = text_state.clone();
    let on_element = element!("*", move |el| {
        let tag = el.tag_name();
        if want_html {
            let drop_link = tag == "link"
                && el
                    .get_attribute("rel")
                    .is_some_and(|rel| html::is_removed_link_rel(&rel));
            if html::is_removed(&tag) || drop_link {
                el.remove();
                return Ok(());
            }
            let noisy: Vec<String> = el
                .attributes()
                .iter()
                .map(lol_html::html_content::Attribute::name)
                .filter(|n| html::is_stripped_attribute(n))
                .collect();
            for name in noisy {
                el.remove_attribute(&name);
            }
            if tag == "meta" {
                if el.has_attribute("charset") {
                    el.set_attribute("charset", html::CHARSET)?;
                }
                if el
                    .get_attribute("http-equiv")
                    .is_some_and(|name| html::is_content_type(&name))
                {
                    el.set_attribute("content", html::CONTENT_TYPE)?;
                }
            }
        }

        if want_text {
            // Only elements with an end tag can enclose text.
            let has_end = el.end_tag_handlers().is_some();
            if text::is_skipped(&tag) {
                if has_end {
                    ts.borrow_mut().skip += 1;
                    let ts = ts.clone();
                    el.on_end_tag(end_tag!(move |_| {
                        let mut state = ts.borrow_mut();
                        state.skip = state.skip.saturating_sub(1);
                        Ok(())
                    }))?;
                }
            } else if let Some(kind) = text::block_kind(&tag) {
                ts.borrow_mut().writer.block(kind);
                if has_end {
                    let ts = ts.clone();
                    el.on_end_tag(end_tag!(move |_| {
                        ts.borrow_mut().writer.block(kind);
                        Ok(())
                    }))?;
                }
            } else if tag == "br" {
                ts.borrow_mut().writer.block(text::Block::Line);
            } else if tag == "td" || tag == "th" {
                ts.borrow_mut().writer.cell();
            }
        }
        Ok(())
    });

    let ts = text_state.clone();
    let on_text = text!("*", move |chunk| {
        // `Data` is ordinary text; script, style, title and other raw text types are never page
        // content.
        if want_text && chunk.text_type() == TextType::Data {
            let mut state = ts.borrow_mut();
            if state.skip == 0 {
                state.writer.text(chunk.as_str(), chunk.last_in_text_node());
            }
        }
        Ok(())
    });

    let on_comment = comments!("*", move |comment| {
        if want_html {
            comment.remove();
        }
        Ok(())
    });

    let settings = Settings::new()
        .append_element_content_handler(on_element)
        .append_element_content_handler(on_text)
        .append_element_content_handler(on_comment);
    let out = cleaned.clone();
    let mut rewriter = HtmlRewriter::new(settings, move |chunk: &[u8]| {
        if want_html {
            out.borrow_mut().extend_from_slice(chunk);
        }
    });

    rewriter
        .write(body)
        .map_err(|err| ParseError::Convert(err.to_string()))?;
    rewriter
        .end()
        .map_err(|err| ParseError::Convert(err.to_string()))?;
    stop.check()?;
    if let Some(sink) = &sinks.text {
        sink.blocking_write(text_state.borrow_mut().writer.finish())?;
    }
    if let Some(sink) = &sinks.html {
        sink.blocking_write(std::mem::take(&mut *cleaned.borrow_mut()))?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../../../../tests/unit/parsers/markdown/services/rewrite/mod.rs"]
mod tests;
