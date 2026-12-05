//! What the streaming pass looks for in each element, for one seed set.

use regex::Regex;

use super::{Lists, RuleSet};
use crate::judge::facts::Fact;
use crate::judge::inspect::select::ElementSelectors;

/// What an element a selector finds is, or does to the facts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Found {
    /// The markup hides it and all it holds.
    Hidden,
    /// What it holds is not shown, though it is.
    HoldsUnshown,
    /// The page's main content.
    Main,
    /// A part of the page's frame.
    Frame,
    /// Content kept for later (`parked-content`).
    Parked,
    /// Counted for the rules: which of their `seen` counts, and whether only outside the page's
    /// frame.
    Seen(usize, bool),
    /// Counted for the rules when it shows nothing: which of their `empty` counts.
    Empty(usize),
}

#[derive(Debug)]
pub(crate) struct Streamed {
    /// The selectors the pass matches itself.
    pub own: ElementSelectors,
    /// What each of them finds, by its mark.
    pub found: Vec<Vec<Found>>,
    /// The rules' `seen` selectors the tokenizer matches, each with the count it adds to.
    pub others: Vec<(lol_html::Selector, usize)>,
    /// How many `seen` counts there are.
    pub seen: usize,
    /// For each `empty` count, the `seen` count of what such an element is to hold, when it is to
    /// hold something.
    pub empty: Vec<Option<usize>>,
    /// The rules' `named` patterns: each counts the elements it names.
    pub named: Vec<Regex>,
    /// What the pass keeps or looks for only when a rule reads it.
    pub reads_listed: bool,
    pub reads_id_lists: bool,
    /// One pattern of them all (when there are several).
    pub any_named: Option<Regex>,
}

impl Streamed {
    /// A part of the page is looked for only when a rule reads the text counted in it.
    pub(crate) fn compile(lists: &Lists, rules: &RuleSet) -> Result<Self, String> {
        let mut own = ElementSelectors::default();
        let mut found: Vec<Vec<Found>> = Vec::new();
        let mut finds = |own: &mut ElementSelectors, written: &str, what: Found| {
            let mark = own.add(written)?;
            if let Some(mark) = mark {
                if found.len() <= mark {
                    found.resize_with(mark + 1, Vec::new);
                }
                found[mark].push(what);
            }
            Ok::<_, String>(mark.is_some())
        };
        let mut parts = vec![
            (&lists.hiding_markup_css, Found::Hidden),
            (&lists.unshown_content_css, Found::HoldsUnshown),
        ];
        if [Fact::MainShownText, Fact::MainHiddenText, Fact::MainDrawn]
            .into_iter()
            .any(|fact| rules.reads(fact))
        {
            parts.push((&lists.main_content_css, Found::Main));
        }
        if rules.reads(Fact::UnframedShownText)
            || rules.seen().iter().any(|(_, unframed)| *unframed)
        {
            parts.push((&lists.page_frame_css, Found::Frame));
        }
        if rules.reads(Fact::ParkedText) {
            parts.push((&lists.parked_content_css, Found::Parked));
        }
        for (written, what) in parts {
            // Checked when the lists were.
            finds(&mut own, written, what)?;
        }
        let mut others = Vec::new();
        for (index, (written, unframed)) in rules.seen().iter().enumerate() {
            if !finds(&mut own, written, Found::Seen(index, *unframed))? {
                let selector = written
                    .parse::<lol_html::Selector>()
                    .map_err(|e| format!("seen {written:?}: {e}"))?;
                others.push((selector, index));
            }
        }
        for (index, (written, _)) in rules.empty().iter().enumerate() {
            // Checked with its rule.
            finds(&mut own, written, Found::Empty(index))?;
        }
        let named = rules.named();
        let any_named = (named.len() > 1)
            .then(|| {
                let all: Vec<String> = named.iter().map(|p| format!("(?:{p})")).collect();
                Regex::new(&all.join("|")).map_err(|e| format!("the `named` patterns: {e}"))
            })
            .transpose()?;
        Ok(Self {
            own,
            any_named,
            reads_listed: rules.reads(Fact::ListedUnshown) || rules.reads(Fact::ListedShown),
            reads_id_lists: rules.reads(Fact::DataListsIds),
            found,
            others,
            seen: rules.seen().len(),
            empty: rules.empty().iter().map(|(_, holding)| *holding).collect(),
            named: rules.named().to_vec(),
        })
    }
}
