// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! sizing.rs: the grids a window gets, and who holds a window when tmux refuses (AC-13).

use super::*;

/// AC-13: a phone narrower than an iPhone in portrait, a split, or a huge display get the bounds.
#[test]
fn a_grid_stays_within_its_bounds() {
    assert_eq!(bounded(80, 24), (80, 24));
    assert_eq!(bounded(20, 5), MIN);
    assert_eq!(bounded(400, 120), MAX);
    assert_eq!(bounded(30, 90), (45, 70));
}

/// AC-13: a request that names no grid, or half of one, gives none (the window starts at tmux's own size);
/// a number no terminal has stays within the bounds.
#[test]
fn a_named_grid_is_whole_and_within_its_bounds() {
    assert_eq!(named(97, 33), Some((97, 33)));
    assert_eq!(named(0, 33), None);
    assert_eq!(named(97, 0), None);
    assert_eq!(named(u64::MAX, 5), Some((MAX.0, MIN.1)));
}

/// AC-13: a window of several panes grows on any claim and shrinks only for typing.
#[test]
fn a_split_window_shrinks_only_for_typing() {
    let split = Fields { panes: 2, window_size: (129, 68), ..Fields::default() };
    assert_eq!(target((46, 32), &split, split.window_size, Why::Open), (129, 68), "a phone that only looks takes nothing from the hidden panes");
    assert_eq!(target((46, 32), &split, split.window_size, Why::Active), (129, 68));
    assert_eq!(target((46, 32), &split, split.window_size, Why::Typed), (46, 32));
    assert_eq!(target((180, 50), &split, split.window_size, Why::View), (180, 68), "each direction on its own");
    let ends = |asked| Win { manual: true, asked: Some(asked), ..Win::default() }.ends_at(split.window_size);
    assert_eq!(target((87, 32), &split, ends((140, 60)), Why::Open), (140, 60),
        "a grow to 140×60 still on its way: an opening page's look never shrinks the window back to the fields' 129×68");
    assert_eq!(target((87, 32), &split, ends((46, 32)), Why::Open), (87, 32),
        "a typer's shrink to 46×32 still on its way: an opening page grows the window from there, not from the fields' 129×68");
    let one = Fields { panes: 1, ..split };
    assert_eq!(target((46, 32), &one, one.window_size, Why::Open), (46, 32), "a window of one pane has nothing to squeeze");
}

/// AC-13: a coding agent on the normal screen prints its transcript again on each new size and
/// leaves copies in the history: a page that only looks leaves its window as it is.
#[test]
fn ac13_a_looking_page_leaves_an_agent_s_window_as_it_is() {
    let normal = Fields::default();
    for why in [Why::Open, Why::Active, Why::View] {
        assert!(leaves(why, keeps(&normal, true)), "a page that only looks: {why:?}");
        assert!(!leaves(why, keeps(&normal, false)), "a shell re-wraps with tmux, sized as before: {why:?}");
        assert!(!leaves(why, keeps(&Fields { alt: true, ..Fields::default() }, true)), "the alternate screen has no history to copy into: {why:?}");
    }
    assert!(!leaves(Why::Typed, keeps(&normal, true)), "typing gives the window the page's grid");
}

/// AC-13: the page that sized a window changed its view while the window was left as it is: the
/// window is no longer at the grid that view asks for, so its next key claims it at once.
#[test]
fn ac13_a_window_is_a_page_s_only_at_its_view() {
    let sized = Win { by: Some(1), manual: true, asked: Some((148, 58)), ..Win::default() };
    let view = |cols, most| Some(View { grid: (cols, 58), most });
    assert!(sized.is_of(1, view(148, 148), (148, 58), false), "its view is the window's grid");
    assert!(!sized.is_of(1, view(120, 148), (148, 58), false), "a shell: docked Files took 28 columns of its view");
    assert!(sized.is_of(1, view(120, 148), (148, 58), true), "a coding agent on the normal screen: only docked Files did, its width stays");
    assert!(!sized.is_of(1, view(120, 120), (148, 58), true), "the browser's window got narrower");
    assert!(sized.is_of(1, Some(View { grid: (120, 40), most: 148 }), (148, 58), true), "wider than the view: its rows stay too");
    assert!(!sized.is_of(1, Some(View { grid: (148, 40), most: 148 }), (148, 58), true), "at the view's width its rows follow the view");
    assert!(!sized.is_of(2, view(148, 148), (148, 58), false), "another page's, whatever its view");
    assert!(!Win::default().is_of(1, view(148, 148), (148, 58), false), "nobody's");
}

/// AC-13: where a coding agent draws on the normal screen a new size leaves copies in its history
/// or loses lines: its window stays as it is while only the panels beside the terminal make the
/// view narrower than it, and under a touch screen's narrower view.
#[test]
fn ac13_an_agent_s_window_stays_while_a_narrower_view_re_flows_it() {
    let docked = View { grid: (68, 50), most: 107 };
    assert_eq!(docked.wanted((107, 62), true), (107, 62), "Files docked beside a window sized without it: as it is");
    assert_eq!(docked.wanted((68, 62), true), (68, 50), "sized while docked: its width, the view's rows");
    assert_eq!(docked.wanted((90, 62), true), (90, 62), "any width between the two");
    let phone = View::within(46, 32, 240);
    assert_eq!(phone.wanted((131, 50), true), (131, 50), "a touch screen types after a computer: the window as it is");
    assert_eq!(phone.wanted((46, 41), true), (46, 32), "a window of its own width: its rows");
    assert_eq!(phone.wanted((131, 50), false), (46, 32), "a shell, a full-screen program there: the phone's grid");
    assert_eq!(View { grid: (90, 58), most: 160 }.wanted((103, 21), true), (103, 58), "a window a phone held sideways left 21 rows: the view's rows, its width");
    assert_eq!(View { grid: (90, 58), most: 160 }.wanted((103, 58), true), (103, 58), "and it stays so");
    assert_eq!(View::within(46, 41, 240).wanted((103, 21), true), (103, 41), "the phone upright again: its rows");
    assert_eq!(View::within(46, 20, 240).wanted((103, 21), true), (103, 21), "a view shorter still: as it is");
    assert_eq!(docked.wanted((118, 62), true), (68, 50), "wider than the view could ever hold: the view's");
    assert_eq!(docked.wanted((46, 32), true), (68, 50), "a phone's width: the view's");
    assert_eq!(View { grid: (107, 50), most: 107 }.wanted((68, 62), true), (107, 50), "the panel closed: it grows to the view once");
    assert_eq!(docked.wanted((107, 62), false), (68, 50), "a shell, a full-screen program, an agent on the alternate screen: the view's grid");
    assert_eq!(View::within(68, 50, 0), View { grid: (68, 50), most: 68 }, "a page that names no panel: its view");
    assert_eq!(View::within(68, 50, 40).most, 68, "never fewer than its view");
    assert_eq!(View::within(68, 50, 900).most, MAX.0 as usize, "within the largest grid");
    assert_eq!(View::within(1, 1, 0), View { grid: (MIN.0 as usize, MIN.1 as usize), most: MIN.0 as usize }, "within the smallest");
}

/// AC-13 failure: tmux refusing a resize undoes the claim (the window is not that page's), a
/// `window-size manual` it did apply stays known, and a later claim of another page is kept.
#[test]
fn ac13_a_refused_resize_gives_the_window_back_to_who_had_it() {
    let sizes = Sizes::default();
    let key = ("local:terminum".to_string(), "@1".to_string());
    let mut g = sizes.0.lock();
    let (_, first) = Sizes::record(&mut g, &key, Win { by: Some(1), manual: true, ..Win::default() });
    let (before, second) = Sizes::record(&mut g, &key, Win { by: Some(2), manual: true, ..Win::default() });
    drop(g);
    assert_eq!(before.as_ref().map(|w| (w.by, w.claim)), Some((Some(1), first)));
    sizes.undo(&key, second, before, false);
    assert_eq!(sizes.0.lock()[&key].by, Some(1), "refused: page 1 still sizes it");

    let (before, third) = Sizes::record(&mut sizes.0.lock(), &key, Win { by: Some(3), ..Win::default() });
    let (_, fourth) = Sizes::record(&mut sizes.0.lock(), &key, Win { by: Some(4), manual: true, ..Win::default() });
    sizes.undo(&key, third, before, false);
    assert_eq!(sizes.0.lock()[&key].claim, fourth, "a later claim meanwhile is not undone");

    let fresh = ("local:terminum".to_string(), "@2".to_string());
    let (before, claim) = Sizes::record(&mut sizes.0.lock(), &fresh, Win { by: Some(5), manual: true, ..Win::default() });
    sizes.undo(&fresh, claim, before, true);
    assert_eq!(sizes.0.lock()[&fresh], Win { manual: true, claim: 0, ..Win::default() }, "nobody's, but its manual size is given back later");
    let (before, claim) = Sizes::record(&mut sizes.0.lock(), &fresh, Win { by: Some(5), manual: true, ..Win::default() });
    sizes.0.lock().remove(&fresh);
    Sizes::record(&mut sizes.0.lock(), &fresh, Win { by: Some(6), ..Win::default() });
    sizes.undo(&fresh, claim, before, false);
    assert_eq!(sizes.0.lock()[&fresh].by, Some(6));
}

/// AC-13: a window is at a page's grid only when tmux's last-read size and the grid terminumd last
/// asked for agree (the quick shell closed while the resize to its narrower view was on its way).
#[test]
fn ac13_a_resize_on_its_way_is_not_the_window_s_size() {
    let sized = Win { manual: true, asked: Some((87, 30)), ..Win::default() };
    assert!(sized.holds((87, 30), (87, 30)), "settled at the page's grid: nothing to send");
    let on_its_way = Win { asked: Some((56, 30)), ..sized.clone() };
    assert!(!on_its_way.holds((87, 30), (87, 30)), "the fields say 87, but 56 is on its way: 87 goes again");
    assert!(!sized.holds((56, 30), (87, 30)), "tmux reads another size: sized again");
    assert!(!Win::default().holds((87, 30), (87, 30)), "never sized by terminumd");
}
