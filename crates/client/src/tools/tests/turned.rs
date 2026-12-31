//! Turned titles (XTT-71): the shape doesn't grow, and its title is edited in an upright box.

use super::*;
use xtt_doc::geom::LabelAlign;

#[test]
fn a_long_title_leaves_the_size_and_is_edited_upright_over_the_band() {
    let mut h = H::new();
    let id = h.added("test.turned");
    let before = h.t_of(id);
    h.cmd(Command::EditSelected);
    let edit = h.tools.editing.clone().expect("the title");
    assert_eq!((edit.rotation, edit.one_line, edit.align), (0.0, true, (LabelAlign::Middle, LabelAlign::Middle)));
    // As long as the band (less the padding), centred on it.
    assert_eq!(edit.size, pt(before.h - 18.0, 44.0));
    let centre = pt(edit.origin.x + edit.size.x / 2.0, edit.origin.y + edit.size.y / 2.0);
    assert_eq!(centre, pt(before.x + 22.0, before.y + before.h / 2.0));
    h.commit("a title much longer than the band it is written along, by far", Some(pt(900.0, 400.0)));
    assert_eq!(h.t_of(id), before);
}
