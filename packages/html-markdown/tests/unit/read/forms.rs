//! What the markup shows of a form's controls as the page was parsed.

use crate::support::markdown;

#[test]
fn a_closed_drop_down_shows_the_option_marked_selected() {
    let html = "<p>Sort by <select><option>Newest</option><option selected>Price</option>\
                <option>Rating</option></select> now</p>";
    assert_eq!(markdown(html), "Sort by Price now");
}

#[test]
fn of_several_marked_selected_the_last_is_shown() {
    let html = "<p>Size <select><option selected>S</option><option selected>M</option>\
                <option>L</option></select></p>";
    assert_eq!(markdown(html), "Size M");
}

#[test]
fn with_none_marked_the_first_option_not_disabled_is_shown() {
    let html = "<p>Pick <select><option disabled>Choose</option>\
                <optgroup label=\"Off\" disabled><option>Gone</option></optgroup>\
                <optgroup label=\"Fruit\"><option>Apple</option><option>Pear</option></optgroup>\
                </select></p>";
    assert_eq!(markdown(html), "Pick Apple");
}

#[test]
fn a_drop_down_beside_its_label_reads_as_its_value() {
    let html = "<form><label for=\"q\">Quantity:</label> <select id=\"q\"><option>1</option>\
                <option>2</option><option>3</option></select></form>";
    assert_eq!(markdown(html), "Quantity: 1");
}

#[test]
fn a_list_box_shows_every_option() {
    let multiple = "<select multiple><option>Red</option><option selected>Green</option></select>";
    assert_eq!(markdown(multiple), "Red\n\nGreen");
    let sized = "<select size=\"3\"><option>Red</option><option>Green</option></select>";
    assert_eq!(markdown(sized), "Red\n\nGreen");
}

#[test]
fn a_size_of_one_is_a_closed_drop_down() {
    let html = "<select size=\" 1\"><option>Red</option><option>Green</option></select>";
    assert_eq!(markdown(html), "Red");
}

#[test]
fn an_option_outside_a_select_is_shown() {
    let html = "<datalist><option>One</option><option>Two</option></datalist>";
    assert_eq!(markdown(html), "One\n\nTwo");
}
