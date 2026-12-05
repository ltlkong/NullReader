//! `branding`: what the site calls itself and what it looks like, read off the page alone, each
//! value with where it was read, none chosen.

mod declared;
mod head;
mod logos;
mod shape;
mod site_nodes;
mod style;

use html_markdown::StyledPage;

use self::head::Head;
pub(crate) use self::shape::BrandingPart;

/// The branding of `styled`.
pub(crate) fn of_page(styled: &StyledPage<'_>) -> BrandingPart {
    let html = styled.html();
    let page = styled.page().url();
    let head = Head::read(styled.page());
    let blocks = site_nodes::blocks_of(html);
    let site_nodes = site_nodes::site_nodes(&blocks);
    let names = declared::names(&head, &site_nodes);
    let site_names = declared::site_names(&names);
    BrandingPart {
        taglines: declared::taglines(&head, &site_nodes),
        logos: logos::of_page(html, page, &head, &site_nodes, &site_names),
        declared_colors: declared::colors(&head),
        names,
        style: style::of_page(styled),
    }
}
