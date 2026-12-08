//! The one pass every scraper makes over a fetched document.
//!
//! The document is tokenized once as its chunks go by; no DOM is built and nothing is kept but the
//! bounded facts. Every element is read once by one handler, so a selector costs an element next to
//! nothing.

mod facts;
mod names;
pub(crate) mod select;
mod text;

use std::borrow::Cow;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use html_encoding::{Decoding, Sniffed};
use lol_html::doc_text;
use lol_html::html_content::{EndTag, TextType};
use lol_html::send::{Element, ElementContentHandlers, HtmlRewriter, Settings};

pub(crate) use self::facts::{Facts, Value};
use self::facts::{Heading, Paragraph, Script};
use self::names::{Named, Remembered};
use self::select::{Carried, ElementSelectors};
use crate::judge::compile::{Compiled, Found, Lists, Streamed};
use crate::judge::facts::WINDOW_BYTES;
use crate::judge::outcome::Unjudged;
use crate::judge::seed::DocumentKind;

#[derive(Default)]
struct State {
    facts: Facts,
    /// The attributes of the element met that the selectors read, and the marks of the selectors
    /// that find it.
    carried: Carried,
    found: Vec<usize>,
    /// The names the rules' patterns were asked of.
    named: Named,
    /// Which attribute names carry a widget's key, as the list said of those met.
    keys: Remembered,
}

/// The window and the inspection's bound count this much of a tag.
const TAG_BYTES_COUNTED: usize = 1 << 10;

/// The least of a document fed at once after a piece that held bytes the bound does not count:
/// near the bound, a long script would otherwise be fed a few bytes at a time.
const LEAST_PIECE: usize = 64 << 10;

/// The selector of every element.
static EVERY_ELEMENT: LazyLock<lol_html::Selector> =
    LazyLock::new(|| "*".parse().expect("`*` is a selector"));

type Sink = fn(&[u8]);
type Shared = Arc<Mutex<State>>;

fn lock(state: &Shared) -> MutexGuard<'_, State> {
    state.lock().expect("state lock")
}

/// The one pass over a fetched document.
pub struct Inspector {
    /// The document read as UTF-8, by the charset its reply named.
    decoding: Decoding,
    /// `None` once the document ended, its markup reached the bound or the markup could not be
    /// tokenized further.
    rewriter: Option<HtmlRewriter<'static, Sink>>,
    /// The tokenizer's error, once it could not read the markup on.
    unread: Option<String>,
    state: Shared,
    document: Option<DocumentKind>,
    /// Bytes of the document offered.
    seen: usize,
    /// Of those, the bytes given to be tokenized before the inspection stopped.
    inspected: usize,
    /// The most of the document's markup inspected: the content of its scripts and style sheets
    /// and what a tag carries beyond its first KiB are not counted, as the texts window counts.
    max_bytes: usize,
    /// The last piece fed held bytes the bound does not count: the next is at least
    /// [`LEAST_PIECE`].
    uncounted: bool,
    /// Told the document has no more bytes.
    whole: bool,
}

impl std::fmt::Debug for Inspector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Inspector")
            .field("decoding", &self.decoding)
            .field("rewriter", &self.rewriter)
            .field("unread", &self.unread)
            .field("document", &self.document)
            .field("seen", &self.seen)
            .field("inspected", &self.inspected)
            .field("max_bytes", &self.max_bytes)
            .field("uncounted", &self.uncounted)
            .field("whole", &self.whole)
            .finish_non_exhaustive()
    }
}

/// The attributes the pass keeps by name ([`Attrs`]); the one other it keeps is an svg `use`'s
/// address.
const KEPT: [&str; 10] = [
    "class",
    "id",
    "name",
    "type",
    "src",
    "action",
    "itemtype",
    "http-equiv",
    "content",
    "data-size",
];
/// How many of them one element lends the selectors at most (more are copied).
const LENT: usize = 4;

/// The attributes the pass reads, read in one go.
#[derive(Default)]
struct Attrs {
    class: Option<String>,
    id: Option<String>,
    name: Option<String>,
    kind: Option<String>,
    src: Option<String>,
    action: Option<String>,
    itemtype: Option<String>,
    http_equiv: Option<String>,
    content: Option<String>,
    data_size: Option<String>,
    /// The address of the symbol an svg `use` draws.
    symbol: Option<String>,
    /// The attributes above the selectors read too: each is lent to them while they are asked, not
    /// copied.
    lent: [(usize, u8); LENT],
    lends: usize,
    /// The names of the attributes it carries a widget's key in.
    keys: Vec<String>,
    /// Its `data-` attributes whose values read as opaque ids ([`opaque_id`]).
    data_keys: u64,
}

impl Attrs {
    /// The attributes of `el`, an element of `tag`.
    fn of(
        el: &Element<'_, '_>,
        tag: &str,
        lists: &Lists,
        own: &ElementSelectors,
        carried: &mut Carried,
        mut keys: Option<&mut Remembered>,
    ) -> Self {
        let mut a = Self::default();
        let draws_symbol = tag == "use";
        own.ready(carried);
        for attr in el.attributes() {
            let name = attr.name();
            if name.starts_with("data-") && opaque_id(&attr.value()) {
                a.data_keys += 1;
            }
            if keys.as_mut().is_some_and(|keys| {
                keys.of(&name, || {
                    u32::from(lists.widget_key_attributes.is_match(&name))
                }) == 1
            }) {
                a.keys.push(name.clone());
            }
            let watched = own.watched(&name);
            let slot = match name.as_str() {
                "class" => &mut a.class,
                "id" => &mut a.id,
                "name" => &mut a.name,
                "type" => &mut a.kind,
                "src" => &mut a.src,
                "action" => &mut a.action,
                "itemtype" => &mut a.itemtype,
                "http-equiv" => &mut a.http_equiv,
                "content" => &mut a.content,
                "data-size" => &mut a.data_size,
                "href" | "xlink:href" if draws_symbol => &mut a.symbol,
                _ => {
                    if let Some(at) = watched {
                        carried.carry(at, || attr.value());
                    }
                    continue;
                }
            };
            // The first of a name counts, as a browser reads it.
            if slot.is_none() {
                let value = attr.value();
                match watched {
                    Some(at) if a.lends < LENT => {
                        let kept = KEPT.iter().position(|kept| *kept == name);
                        a.lent[a.lends] = (at, kept.unwrap_or(KEPT.len()) as u8);
                        a.lends += 1;
                        carried.carry(at, || value);
                        continue;
                    }
                    Some(at) => carried.carry(at, || value.clone()),
                    None => {}
                }
                *slot = Some(value);
            }
        }
        a
    }

    /// What was lent to the selectors, taken back.
    fn take_back(&mut self, carried: &mut Carried) {
        for (at, kept) in self.lent.into_iter().take(self.lends) {
            let slot = match KEPT.get(kept as usize).copied() {
                Some("class") => &mut self.class,
                Some("id") => &mut self.id,
                Some("name") => &mut self.name,
                Some("type") => &mut self.kind,
                Some("src") => &mut self.src,
                Some("action") => &mut self.action,
                Some("itemtype") => &mut self.itemtype,
                Some("http-equiv") => &mut self.http_equiv,
                Some("content") => &mut self.content,
                Some("data-size") => &mut self.data_size,
                _ => &mut self.symbol,
            };
            if slot.is_none() {
                *slot = carried.take_back(at);
            }
        }
        self.lends = 0;
    }
}

/// Whether `value` reads as an opaque id.
fn opaque_id(value: &str) -> bool {
    value.len() >= 16
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        && value.bytes().any(|b| b.is_ascii_alphabetic())
        && value.bytes().any(|b| b.is_ascii_digit())
}

/// Of a type a browser runs: none, empty, `module` or a JavaScript one.
fn runs(script_type: Option<&str>) -> bool {
    let Some(t) = script_type.map(str::trim) else {
        return true;
    };
    let t = t.to_ascii_lowercase();
    t.is_empty()
        || t == "module"
        || matches!(
            t.as_str(),
            "text/javascript"
                | "application/javascript"
                | "text/ecmascript"
                | "application/ecmascript"
                | "text/x-javascript"
                | "application/x-javascript"
                | "text/x-ecmascript"
                | "application/x-ecmascript"
        )
}

/// Whether `value` is there and `list` finds itself in it.
fn says(list: &regex::Regex, value: Option<&str>) -> bool {
    value.is_some_and(|v| list.is_match(v))
}

/// What to undo or finish when an element's end tag is met.
#[derive(Default, Clone, Copy)]
struct Ends {
    script: bool,
    title: bool,
    svg: bool,
    heading: bool,
    paragraph: bool,
    noscript: bool,
    head: bool,
    error: bool,
    badge: bool,
    hidden: bool,
    main: bool,
    frame: bool,
    parked: bool,
    /// How many elements those empty ones are to hold had been seen when it began.
    held: u64,
    /// The rules' `empty` counts it adds to when it showed nothing (one bit each), and what the
    /// page had shown (a drawing's text aside) and drawn when it began.
    empty: u32,
    shown: u64,
    drawn: u64,
}

impl Ends {
    fn any(self) -> bool {
        self.script
            || self.title
            || self.svg
            || self.heading
            || self.paragraph
            || self.noscript
            || self.head
            || self.error
            || self.badge
            || self.hidden
            || self.main
            || self.frame
            || self.parked
            || self.empty != 0
    }

    fn run(self, f: &mut Facts) {
        if self.script {
            f.end_script();
        }
        if self.title {
            f.end_title();
        }
        if self.svg {
            f.svg_depth = f.svg_depth.saturating_sub(1);
        }
        if self.heading {
            f.end_heading();
        }
        if self.paragraph {
            f.paragraph = None;
        }
        if self.noscript {
            f.end_noscript();
        }
        if self.head {
            f.in_head = false;
        }
        if self.error {
            f.error_depth = f.error_depth.saturating_sub(1);
        }
        if self.badge {
            f.badge_depth = f.badge_depth.saturating_sub(1);
        }
        if self.hidden {
            f.hidden_depth = f.hidden_depth.saturating_sub(1);
        }
        if self.main {
            f.main_depth = f.main_depth.saturating_sub(1);
        }
        if self.frame {
            f.frame_depth = f.frame_depth.saturating_sub(1);
        }
        if self.parked {
            f.parked_depth = f.parked_depth.saturating_sub(1);
        }
        if self.empty != 0 && f.shown_text - f.drawing_text == self.shown && f.drawn == self.drawn {
            // Something they are to hold came inside it.
            let holds = f.held(self.empty) > self.held;
            let mut left = self.empty;
            while left != 0 {
                let at = left.trailing_zeros() as usize;
                if holds || f.empty_holding[at].is_none() {
                    f.empty[at] += 1;
                }
                left &= left - 1;
            }
        }
    }
}

fn on_element(
    el: &mut Element<'_, '_>,
    state: &Shared,
    lists: &Lists,
    streamed: &Streamed,
) -> lol_html::HandlerResult {
    let tag = el.tag_name();
    let ends = {
        let mut s = lock(state);
        let State {
            facts,
            carried,
            found,
            named,
            keys,
        } = &mut *s;
        if !facts.html {
            return Ok(());
        }
        // The window closes at the first element past its bound, wherever the chunks were cut.
        let written = el.source_location().bytes();
        if facts.window && written.start.saturating_sub(facts.raw_bytes) >= WINDOW_BYTES {
            facts.close_window();
        }
        // What a tag carries beyond its first bytes is no more the page's markup than a script is.
        facts.raw(written.len().saturating_sub(TAG_BYTES_COUNTED));
        let keys = (facts.window && facts.wants_names()).then_some(keys);
        let mut attrs = Attrs::of(el, &tag, lists, &streamed.own, carried, keys);
        streamed.own.find(&tag, carried, found);
        attrs.take_back(carried);
        let (mut hidden, mut holds_unshown, mut main, mut frame) = (false, false, false, false);
        let mut parked = false;
        let mut empty = 0;
        for what in found.iter().flat_map(|mark| &streamed.found[*mark]) {
            match what {
                Found::Hidden => hidden = true,
                Found::HoldsUnshown => holds_unshown = true,
                Found::Main => main = true,
                Found::Frame => frame = true,
                Found::Parked => parked = true,
                Found::Seen(index, unframed) => {
                    if !unframed || facts.frame_depth == 0 {
                        facts.seen[*index] += 1;
                    }
                }
                Found::Empty(index) => empty |= 1 << index,
            }
        }
        if !streamed.named.is_empty() {
            let symbol = attrs.symbol.as_deref();
            let (class, id) = (attrs.class.as_deref(), attrs.id.as_deref());
            named
                .of(
                    &streamed.named,
                    streamed.any_named.as_ref(),
                    &tag,
                    class,
                    id,
                    symbol,
                )
                .count(&mut facts.named);
        }
        let content = el.can_have_content();
        // Its ancestors hide it, or it is hidden itself.
        let shown = facts.hidden_depth == 0 && !hidden;
        let shown_before = facts.shown_text - facts.drawing_text;
        let drawn_before = facts.drawn;
        let mut ends = collect(content, shown, &tag, &attrs, lists, facts);
        // Inside it, until its end tag: nothing is shown, and the page is in the part it is.
        if content {
            if hidden || holds_unshown {
                facts.hidden_depth += 1;
                ends.hidden = true;
            }
            if main {
                facts.main_depth += 1;
                ends.main = true;
            }
            if frame {
                facts.frame_depth += 1;
                ends.frame = true;
            }
            if parked {
                facts.parked_depth += 1;
                ends.parked = true;
            }
            if empty != 0 {
                (ends.empty, ends.shown, ends.drawn) = (empty, shown_before, drawn_before);
                ends.held = facts.held(empty);
            }
        }
        ends
    };
    if ends.any() {
        let state = state.clone();
        el.on_end_tag(Box::new(move |_: &mut EndTag<'_>| {
            ends.run(&mut lock(&state).facts);
            Ok(())
        }))?;
    }
    Ok(())
}

/// The facts an element gives, and what its end tag is to close.
fn collect(content: bool, shown: bool, tag: &str, a: &Attrs, lists: &Lists, f: &mut Facts) -> Ends {
    let mut ends = Ends::default();
    // The keys a slot is configured by.
    if content && tag != "script" {
        f.most_data_keys = f.most_data_keys.max(a.data_keys);
    }
    if says(&lists.product_types, a.itemtype.as_deref()) {
        f.declares_product = true;
    }
    match tag {
        "script" => {
            let runs = runs(a.kind.as_deref());
            if let Some(src) = &a.src {
                if runs {
                    f.scripts += 1;
                }
                f.script_src(src);
            }
            if content {
                let ld = a
                    .kind
                    .as_deref()
                    .is_some_and(|t| t.trim().eq_ignore_ascii_case("application/ld+json"));
                // JSON data: a type that names JSON, JSON-LD aside, inline.
                let data = !ld
                    && a.src.is_none()
                    && a.kind.as_deref().is_some_and(|t| {
                        let t = t.to_ascii_lowercase();
                        t.contains("json") && !t.contains("ld+json")
                    });
                f.script = Some(Script {
                    runs,
                    counted: a.src.is_some(),
                    keep: (a.src.is_none() && runs && f.wants_inline_script()).then(String::new),
                    ld: ld.then(String::new),
                    data: (data && f.wants_data()).then(String::new),
                });
                ends.script = true;
            }
        }
        "meta" => {
            if a.http_equiv
                .as_deref()
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("refresh"))
            {
                f.meta_refresh(a.content.as_deref().unwrap_or_default());
            }
        }
        "title" if content && f.svg_depth == 0 && f.title.is_none() && f.title_open.is_none() => {
            f.title_open = Some(String::new());
            ends.title = true;
        }
        "svg" if content => {
            f.svg_depth += 1;
            ends.svg = true;
        }
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            let level = tag.as_bytes()[1] - b'0';
            if level == 1 {
                f.has_h1 = true;
            }
            if content && f.window && f.heading.is_none() && shown {
                f.heading = Some(Heading {
                    level,
                    text: String::new(),
                });
                ends.heading = true;
            }
        }
        "p" if content => {
            f.paragraph = Some(Paragraph::default());
            ends.paragraph = true;
        }
        "form" => {
            f.forms += 1;
            if let Some(action) = &a.action {
                f.form_action(action);
            }
        }
        "iframe" | "frame" => {
            if tag == "iframe" && shown {
                f.drawn += 1;
                if f.main_depth > 0 {
                    f.main_drawn += 1;
                }
            }
            if let Some(src) = &a.src {
                f.frame_src(src);
            }
        }
        "input" => {
            let input_type = a
                .kind
                .as_deref()
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            if input_type != "hidden" && shown {
                f.drawn += 1;
            }
            let names = &lists.captcha_field_names;
            let captcha = says(names, a.name.as_deref()) || says(names, a.id.as_deref());
            if input_type == "password"
                || !captcha
                    && !matches!(
                        input_type.as_str(),
                        "hidden" | "submit" | "button" | "checkbox" | "image"
                    )
            {
                f.fields += 1;
            }
        }
        "textarea" => {
            if shown {
                f.drawn += 1;
            }
            let name = a.name.as_deref();
            let names = &lists.captcha_field_names;
            let response = says(&lists.captcha_answer_field_names, name);
            if !response && !says(names, name) && !says(names, a.id.as_deref()) {
                f.fields += 1;
            }
        }
        "img" | "picture" | "video" | "audio" | "canvas" | "object" | "embed" | "select" => {
            if shown {
                f.drawn += 1;
                if tag != "select" && f.main_depth > 0 {
                    f.main_drawn += 1;
                }
            }
        }
        "noscript" if content && f.wants_noscript() => {
            f.noscript = Some(String::new());
            ends.noscript = true;
        }
        "head" if content => {
            f.in_head = true;
            ends.head = true;
        }
        "body" => f.in_head = false,
        _ => {}
    }
    if !f.window {
        return ends;
    }
    if let Some(id) = &a.id {
        f.id(id);
    }
    let badge = says(&lists.unshown_widgets, a.class.as_deref());
    let hidden_input = tag == "input"
        && a.kind
            .as_deref()
            .is_some_and(|t| t.trim().eq_ignore_ascii_case("hidden"));
    if f.wants_names()
        && !f.in_head
        && f.badge_depth == 0
        && !badge
        && !matches!(
            tag,
            "script" | "style" | "link" | "meta" | "noscript" | "template"
        )
        && !hidden_input
        && !says(&lists.invisible_widget_sizes, a.data_size.as_deref())
        && shown
    {
        for token in a.class.as_deref().unwrap_or("").split_ascii_whitespace() {
            f.shown_name(token);
        }
        if let Some(id) = &a.id {
            f.shown_name(id.trim());
        }
        if let Some(name) = &a.name {
            f.shown_name(name.trim());
        }
        for key in &a.keys {
            f.shown_name(key);
        }
    }
    if content {
        let names = &lists.error_names;
        if says(names, a.class.as_deref()) || says(names, a.id.as_deref()) {
            f.error_depth += 1;
            ends.error = true;
        }
        if badge {
            f.badge_depth += 1;
            ends.badge = true;
        }
    }
    ends
}

impl Inspector {
    /// An inspection of a document of `document`'s kind, by `set`.
    pub(crate) fn new(
        set: &Compiled,
        document: Option<DocumentKind>,
        charset: Option<&str>,
        max_bytes: usize,
    ) -> Self {
        let (lists, streamed) = (set.lists.clone(), set.streamed.clone());
        let mut facts = Facts::new(
            document.is_some(),
            lists.product_json_ld.clone(),
            lists.item_list_json_ld.clone(),
            (streamed.seen, &streamed.empty, streamed.named.len()),
        );
        if streamed.reads_listed {
            facts.keep_listed();
        }
        if streamed.reads_id_lists {
            facts.look_for_id_lists(lists.id_list_json.clone());
        }
        let state: Shared = Arc::new(Mutex::new(State {
            facts,
            ..State::default()
        }));
        let (elements, texts) = (state.clone(), state.clone());
        let settings = Settings::new_send()
            .append_element_content_handler((
                Cow::Borrowed(&*EVERY_ELEMENT),
                ElementContentHandlers::default().element(move |el: &mut Element<'_, '_>| {
                    on_element(el, &elements, &lists, &streamed)
                }),
            ))
            .append_document_content_handler(doc_text!(move |t| {
                let mut s = lock(&texts);
                let f = &mut s.facts;
                if !f.html {
                    return Ok(());
                }
                let text = t.as_str();
                let last = t.last_in_text_node();
                match t.text_type() {
                    TextType::Data => {
                        f.paragraph_text(text);
                        if f.hidden_depth == 0 {
                            f.shown(text, last);
                        } else {
                            f.hidden(text, last);
                        }
                    }
                    TextType::RCData => f.title_text(text),
                    TextType::ScriptData => {
                        f.raw(text.len());
                        f.script_text(text);
                    }
                    TextType::RawText => {
                        f.raw(text.len());
                        f.noscript_text(text);
                    }
                    _ => {}
                }
                Ok(())
            }));
        // What the rules ask to have seen of more than an element by itself.
        let settings = set
            .streamed
            .others
            .iter()
            .fold(settings, |settings, (selector, index)| {
                let (state, index) = (state.clone(), *index);
                settings.append_element_content_handler((
                    Cow::Borrowed(selector),
                    ElementContentHandlers::default().element(move |_: &mut Element<'_, '_>| {
                        let mut s = lock(&state);
                        if s.facts.html {
                            s.facts.seen[index] += 1;
                        }
                        Ok(())
                    }),
                ))
            });
        let sink: Sink = |_| {};
        Self {
            decoding: Decoding::new(charset),
            rewriter: Some(HtmlRewriter::new(settings, sink)),
            unread: None,
            state,
            document,
            seen: 0,
            inspected: 0,
            max_bytes,
            uncounted: false,
            whole: false,
        }
    }

    /// The kind of document inspected; `None` for one that is no HTML.
    pub fn document(&self) -> Option<DocumentKind> {
        self.document
    }

    /// Bytes of the document offered so far (whether or not they were inspected).
    pub fn seen(&self) -> usize {
        self.seen
    }

    /// Bytes of the document inspected: those given to be tokenized before the inspection stopped.
    pub(crate) fn inspected(&self) -> usize {
        self.inspected
    }

    /// Whether nothing more is inspected: the document ended, its markup reached the bound or the
    /// markup could not be tokenized further.
    pub fn ended(&self) -> bool {
        self.rewriter.is_none()
    }

    /// How the document is read, once its first bytes told ([`html_encoding::Decoding`]).
    pub(crate) fn sniffed(&self) -> Option<Sniffed> {
        self.decoding.sniffed()
    }

    /// The next chunk of the document, fed in pieces no longer than the markup the bound has room
    /// for, so its markup is read to the bound and no further.
    pub fn feed(&mut self, chunk: &[u8]) {
        self.seen += chunk.len();
        let mut rest = chunk;
        while self.rewriter.is_some() {
            // The bytes given, less those read as scripts, style sheets and tags' tails (as UTF-8,
            // the same bytes in a UTF-8 document).
            let raw = lock(&self.state).facts.all_raw_bytes;
            let markup = self.inspected.saturating_sub(raw);
            if markup >= self.max_bytes {
                self.stop();
                return;
            }
            if rest.is_empty() {
                return;
            }
            let room = self.max_bytes - markup;
            let most = if self.uncounted {
                room.max(LEAST_PIECE)
            } else {
                room
            };
            let (piece, after) = rest.split_at(rest.len().min(most));
            rest = after;
            self.inspected += piece.len();
            let Self {
                decoding,
                rewriter,
                unread,
                state,
                ..
            } = self;
            decoding.feed(piece, &mut |read| write(rewriter, unread, state, read));
            self.uncounted = lock(&self.state).facts.all_raw_bytes > raw;
        }
    }

    /// The document has no more bytes.
    pub fn end(&mut self) {
        self.whole = true;
        self.stop();
    }

    /// Whether it was told the document has no more bytes: what it has seen is the whole document.
    pub fn whole(&self) -> bool {
        self.whole
    }

    fn stop(&mut self) {
        let Self {
            decoding,
            rewriter,
            unread,
            state,
            ..
        } = self;
        if rewriter.is_some() {
            decoding.end(&mut |read| write(rewriter, unread, state, read));
        }
        if let Some(rewriter) = self.rewriter.take() {
            match rewriter.end() {
                Ok(()) => lock(&self.state).facts.end(),
                Err(err) => self.unread = Some(err.to_string()),
            }
        }
    }

    /// Whether the tokenizer read all of the document it was given.
    pub(crate) fn tokenized(&self) -> Result<(), Unjudged> {
        match &self.unread {
            None => Ok(()),
            Some(err) => Err(Unjudged::Tokenizer(err.clone())),
        }
    }

    /// What the pass collects, for a reader on another thread.
    pub(crate) fn collected(&self) -> Collected {
        Collected(self.state.clone())
    }

    /// The facts collected so far, held while read.
    pub(crate) fn facts(&self) -> FactsGuard<'_> {
        FactsGuard(lock(&self.state))
    }
}

/// What the decoding made readable of the document, as UTF-8: its source, and its markup tokenized.
fn write(
    rewriter: &mut Option<HtmlRewriter<'static, Sink>>,
    unread: &mut Option<String>,
    state: &Shared,
    read: &[u8],
) {
    let Some(tokenizer) = rewriter.as_mut() else {
        return;
    };
    lock(state).facts.source(read);
    if let Err(err) = tokenizer.write(read) {
        *rewriter = None;
        *unread = Some(err.to_string());
    }
}

/// What an inspection collects, shared with it.
pub(crate) struct Collected(Shared);

impl Collected {
    pub(crate) fn facts(&self) -> FactsGuard<'_> {
        FactsGuard(lock(&self.0))
    }
}

pub(crate) struct FactsGuard<'a>(MutexGuard<'a, State>);

impl std::ops::Deref for FactsGuard<'_> {
    type Target = Facts;

    fn deref(&self) -> &Facts {
        &self.0.facts
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/inspect/mod.rs"]
mod tests;
