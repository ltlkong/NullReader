//! The page's frame by the site's own markup (`parts.yaml` `frame`), never guessed from position.

use super::{
    ARTICLE_OR_MAIN, BANNER, FOOTER, FOOTER_ANYWHERE, FramePart, HEADINGS, LINKS, NAVIGATION,
    Paging, PartsReading, SECTIONS, SIDEBAR, Viewed,
};
use doc_markdown::address::link_address;
use page_reading::collapsed_len;

/// What an element is to the frame.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Framing {
    /// The frame's, with all it holds: the part the nearest marking around it names, and where it
    /// stands.
    Frame(FramePart, Place),
    /// Kept: where what it holds stands.
    Kept(Place),
}

/// Where an element stands.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) struct Place {
    /// In a section: no footer nor banner there is the page's.
    in_section: bool,
    /// In an article or the main content: no sidebar there is the page's.
    in_article_or_main: bool,
    /// In a navigation that keeps only the articles and main content it shows, none of them reached
    /// yet.
    in_kept_navigation: bool,
}

impl PartsReading<'_> {
    /// What an element is to the frame, the elements above it read first.
    pub(super) fn framing_of(&mut self, element: Viewed<'_>) -> Framing {
        let mut unknown: Vec<Viewed<'_>> = Vec::new();
        let mut framing = Framing::Kept(Place::default());
        let mut at = Some(element);
        while let Some(here) = at {
            if let Some(&known) = self.framing.get(&here.key()) {
                framing = known;
                break;
            }
            unknown.push(here);
            at = here.parent();
        }
        for here in unknown.into_iter().rev() {
            framing = self.framing_in(here, framing);
            self.framing.insert(here.key(), framing);
        }
        framing
    }

    /// What an element is to the frame, what the element it stands in is being `around`.
    fn framing_in(&mut self, element: Viewed<'_>, around: Framing) -> Framing {
        let place = match around {
            // In the frame, an element that makes the frame by its own marking names the part.
            Framing::Frame(part, place) => {
                return match self.marked(element, place) {
                    Framing::Kept(place) => Framing::Frame(
                        part,
                        Place {
                            in_kept_navigation: false,
                            ..place
                        },
                    ),
                    frame @ Framing::Frame(..) => frame,
                };
            }
            Framing::Kept(place) => place,
        };
        if !place.in_kept_navigation {
            return self.marked(element, place);
        }
        if element.matches(ARTICLE_OR_MAIN) {
            return self.marked(
                element,
                Place {
                    in_kept_navigation: false,
                    ..place
                },
            );
        }
        if self.holds_article_or_main(element) {
            Framing::Kept(place)
        } else {
            Framing::Frame(FramePart::Navigation, place)
        }
    }

    /// What an element is by its own marking, standing at `place`.
    fn marked(&mut self, element: Viewed<'_>, place: Place) -> Framing {
        if element.matches(NAVIGATION) {
            if self.holds_article_or_main(element) {
                return Framing::Kept(Place {
                    in_kept_navigation: true,
                    ..place
                });
            }
            // A navigation that titles its own sections and leads to other sites is content.
            if self.shows_heading(element, true) && self.leads_off_site(element) {
                return Framing::Kept(place);
            }
            return Framing::Frame(FramePart::Navigation, place);
        }
        if element.matches(FOOTER_ANYWHERE) {
            return Framing::Frame(FramePart::Footer, place);
        }
        if element.matches(SIDEBAR) && !place.in_article_or_main && self.holds_mostly_links(element)
        {
            return Framing::Frame(FramePart::Sidebar, place);
        }
        if !place.in_section {
            if element.matches(FOOTER) {
                return Framing::Frame(FramePart::Footer, place);
            }
            if element.matches(BANNER) && !self.shows_heading(element, false) {
                return Framing::Frame(FramePart::Banner, place);
            }
        }
        Framing::Kept(Place {
            in_section: place.in_section || element.matches(SECTIONS),
            in_article_or_main: place.in_article_or_main || element.matches(ARTICLE_OR_MAIN),
            in_kept_navigation: false,
        })
    }

    /// Directional pagination is content navigation, even without numbered links.
    pub(crate) fn is_directional_pager(&mut self, element: Viewed<'_>) -> bool {
        if !element.matches(NAVIGATION) {
            return false;
        }
        let mut left: Vec<_> = element.children().collect();
        let mut found = false;
        while let Some(at) = left.pop() {
            if !self.shown(at) {
                continue;
            }
            if at.matches(LINKS) {
                if at
                    .attr("rel")
                    .and_then(|rel| Paging::of_rel(rel.split_ascii_whitespace()))
                    .is_none()
                {
                    return false;
                }
                found = true;
            } else {
                left.extend(at.children());
            }
        }
        found
    }

    /// Whether an element holds an article or the main content, shown and no notice, through what
    /// is shown and no notice.
    fn holds_article_or_main(&mut self, element: Viewed<'_>) -> bool {
        let mut left: Vec<Viewed<'_>> = element.children().collect();
        while let Some(at) = left.pop() {
            if !self.shown(at) || self.is_notice(at) {
                continue;
            }
            if at.matches(ARTICLE_OR_MAIN) {
                return true;
            }
            left.extend(at.children());
        }
        false
    }

    /// Whether an element shows a heading at any depth, through what is shown and outside a
    /// navigation in it.
    fn shows_heading(&mut self, element: Viewed<'_>, but_notices: bool) -> bool {
        let mut left: Vec<Viewed<'_>> = element.children().collect();
        while let Some(at) = left.pop() {
            if !self.shown(at) || (but_notices && self.is_notice(at)) || at.matches(NAVIGATION) {
                continue;
            }
            if at.matches(HEADINGS) {
                return true;
            }
            left.extend(at.children());
        }
        false
    }

    /// Whether most of the text an element shows stands in its links, white space collapsed.
    fn holds_mostly_links(&mut self, element: Viewed<'_>) -> bool {
        let total = collapsed_len(element.texts());
        if total == 0 {
            return false;
        }
        let mut in_links = 0;
        let mut left: Vec<Viewed<'_>> = element.children().collect();
        while let Some(at) = left.pop() {
            if at.matches(LINKS) {
                if self.shown(at) {
                    in_links += collapsed_len(at.texts());
                }
                continue;
            }
            left.extend(at.children());
        }
        in_links as f64 > total as f64 * self.parts.sidebar_link_share
    }

    /// Whether most of the links a navigation shows lead to another host than the page's.
    fn leads_off_site(&mut self, element: Viewed<'_>) -> bool {
        let base = self.page.base();
        let own = base.map(|base| (base.host_str(), base.port()));
        let mut links = 0usize;
        let mut off_site = 0usize;
        let mut left: Vec<Viewed<'_>> = element.children().collect();
        while let Some(at) = left.pop() {
            left.extend(at.children());
            if !at.matches(LINKS) || !self.shown(at) {
                continue;
            }
            links += 1;
            let address = at.attr("href").and_then(|href| link_address(href, base));
            if let Some(address) = address
                && Some((address.host_str(), address.port())) != own
            {
                off_site += 1;
            }
        }
        links > 0 && off_site as f64 > links as f64 * self.parts.off_site_share
    }

    /// Whether an element is the lone holder of a dialog over the page.
    fn is_notice(&self, element: Viewed<'_>) -> bool {
        self.held
            .as_ref()
            .is_some_and(|held| held.notices.contains(&element.key()))
    }
}

/// Whether an element is the site's banner by its own marking (`banner`), whether or not it shows a
/// heading: outside every section, and no navigation nor footer, which the frame reads first.
pub(crate) fn is_banner(element: Viewed<'_>) -> bool {
    element.matches(BANNER)
        && ![NAVIGATION, FOOTER_ANYWHERE, FOOTER]
            .into_iter()
            .any(|marking| element.matches(marking))
        && std::iter::successors(element.parent(), Viewed::parent).all(|up| !up.matches(SECTIONS))
}
